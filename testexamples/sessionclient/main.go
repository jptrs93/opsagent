package main

import (
	"bytes"
	"context"
	"crypto/rand"
	"crypto/sha256"
	"crypto/tls"
	"crypto/x509"
	"encoding/base64"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"net/url"
	"os"
	"os/signal"
	"strconv"
	"strings"
	"syscall"
	"time"

	"github.com/jptrs93/goutil/logu"
)

const (
	sessionPath = "/v1/instance-session"
	writePath   = "/v1/write"
	protobuf    = "application/x-protobuf"

	entitySpace        = 8
	mutationCreate     = 1
	groupEntityWrites  = 1
	writeRetry         = 3 * time.Second
	sessionRetry       = 5 * time.Second
	requestTimeout     = 30 * time.Second
	maxReply           = 1 << 20
	replySession       = 1
	replyError         = 2
	errorTemporary     = 1
	errorRefused       = 2
	errorMessage       = 3
	writeReplyReceipt  = 1
	writeReplyRefused  = 2
	operationRejection = 1
)

var rejectionClass = map[int]string{1: "malformed", 2: "group", 3: "access", 4: "stale", 5: "laws"}

type session struct {
	token  string
	origin string
	caPEM  string
	renew  time.Duration
}

func main() {
	slog.SetDefault(logu.NewJSONLogger(os.Stdout, slog.LevelInfo))
	sock := os.Getenv("OPENDEPLOY_SESSION_SOCK_PATH")
	space := env("SESSION_SPACE_NAME", "sessionclient")
	logf("sessionclient starting sock=%q space=%s dial=%q", sock, space, os.Getenv("SESSION_API_ADDR"))
	if sock == "" {
		fatalf("sessionclient no session socket: the deployment runs as no service account")
	}

	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt, syscall.SIGTERM)
	defer stop()

	var held *session
	var renewAt time.Time
	n, settled, last := 0, false, ""
	for ctx.Err() == nil {
		if held == nil || !time.Now().Before(renewAt) {
			s, wait, err := askSession(ctx, sock)
			if err != nil {
				logOnce(&last, fmt.Sprintf("sessionclient session result=failed err=%v", err))
				sleep(ctx, wait)
				continue
			}
			n++
			held, renewAt, settled, last = s, time.Now().Add(renewAfter(s)), false, ""
			logf("sessionclient session result=granted n=%d origin=%s ca_stated=%t", n, s.origin, s.caPEM != "")
			if os.Getenv("SESSION_PRINT_TOKEN") == "true" {
				logf("sessionclient session token=%s n=%d", s.token, n)
			}
		}
		if settled {
			sleep(ctx, time.Until(renewAt))
			continue
		}
		result, err := createSpace(ctx, held, space)
		switch {
		case err != nil:
			logOnce(&last, fmt.Sprintf("sessionclient write result=failed err=%v n=%d", err, n))
		case result == "unauthorized":
			logOnce(&last, fmt.Sprintf("sessionclient write result=unauthorized n=%d", n))
			held = nil
		default:
			logOnce(&last, fmt.Sprintf("sessionclient write result=%s space=%s n=%d", result, space, n))
			settled = result == "made" || result == "refused class=laws"
		}
		sleep(ctx, min(writeRetry, time.Until(renewAt)))
	}
	logf("sessionclient stopping")
}

func renewAfter(s *session) time.Duration {
	if seconds, err := strconv.Atoi(os.Getenv("SESSION_RENEW_SECONDS")); err == nil && seconds > 0 {
		return time.Duration(seconds) * time.Second
	}
	return s.renew
}

func askSession(ctx context.Context, sock string) (*session, time.Duration, error) {
	raw := make([]byte, 32)
	if _, err := rand.Read(raw); err != nil {
		return nil, sessionRetry, err
	}
	secret := hex.EncodeToString(raw)
	hash := sha256.Sum256([]byte(secret))
	client := &http.Client{Timeout: requestTimeout, Transport: &http.Transport{
		DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
			return (&net.Dialer{}).DialContext(ctx, "unix", sock)
		},
	}}
	defer client.CloseIdleConnections()
	status, body, err := post(ctx, client, "http://session"+sessionPath, "", putBytes(nil, 1, hash[:]))
	if err != nil {
		return nil, sessionRetry, err
	}
	if status != http.StatusOK {
		return nil, sessionRetry, fmt.Errorf("status %d", status)
	}
	var granted, failed []byte
	if err := fields(body, func(field int, _ uint64, p []byte) {
		switch field {
		case replySession:
			granted = p
		case replyError:
			failed = p
		}
	}); err != nil {
		return nil, sessionRetry, err
	}
	if failed != nil {
		wait, kind, message := sessionRetry, "unknown", ""
		_ = fields(failed, func(field int, _ uint64, p []byte) {
			switch field {
			case errorTemporary:
				kind = "temporary"
				_ = fields(p, func(field int, v uint64, _ []byte) {
					if field == 1 && v > 0 {
						wait = time.Duration(v) * time.Second
					}
				})
			case errorRefused:
				kind = "refused"
			case errorMessage:
				message = string(p)
			}
		})
		return nil, wait, fmt.Errorf("%s: %s", kind, message)
	}
	if granted == nil {
		return nil, sessionRetry, errors.New("reply states neither a session nor an error")
	}
	s := &session{}
	var id uint64
	if err := fields(granted, func(field int, v uint64, p []byte) {
		switch field {
		case 1:
			id = v
		case 2:
			s.renew = time.Duration(v) * time.Second
		case 3:
			s.origin = string(p)
		case 4:
			s.caPEM = string(p)
		}
	}); err != nil {
		return nil, sessionRetry, err
	}
	if id == 0 || s.origin == "" || s.renew <= 0 {
		return nil, sessionRetry, errors.New("session states no id, no origin or no time to ask again")
	}
	s.token = "s_" + strconv.FormatUint(id, 10) + "." + secret
	return s, 0, nil
}

func createSpace(ctx context.Context, s *session, name string) (string, error) {
	client, err := apiClient(s)
	if err != nil {
		return "", err
	}
	defer client.CloseIdleConnections()
	header := putVarint(putVarint(putVarint(nil, 1, entitySpace), 2, mutationCreate), 4, 1)
	entity := putBytes(nil, entitySpace, putBytes(nil, 2, []byte(name)))
	mutation := putBytes(putBytes(nil, 1, header), 2, putBytes(nil, 1, entity))
	request := putVarint(putBytes(nil, 1, mutation), 2, groupEntityWrites)
	status, body, err := post(ctx, client, s.origin+writePath, s.token, request)
	if err != nil {
		return "", err
	}
	if status == http.StatusUnauthorized {
		return "unauthorized", nil
	}
	if status != http.StatusOK {
		return "", fmt.Errorf("status %d", status)
	}
	result := ""
	err = fields(body, func(field int, _ uint64, p []byte) {
		switch field {
		case writeReplyReceipt:
			result = "made"
		case writeReplyRefused:
			result = "refused class=unknown"
			_ = fields(p, func(field int, _ uint64, rejection []byte) {
				if field != operationRejection {
					return
				}
				_ = fields(rejection, func(field int, _ uint64, _ []byte) {
					if class, ok := rejectionClass[field]; ok {
						result = "refused class=" + class
					}
				})
			})
		}
	})
	if err != nil {
		return "", err
	}
	if result == "" {
		return "", errors.New("reply states neither a receipt nor a refusal")
	}
	return result, nil
}

func apiClient(s *session) (*http.Client, error) {
	origin, err := url.Parse(s.origin)
	if err != nil {
		return nil, err
	}
	transport := &http.Transport{}
	if origin.Scheme == "https" {
		ca := s.caPEM
		if ca == "" {
			if encoded := os.Getenv("SESSION_API_CA_B64"); encoded != "" {
				decoded, err := base64.StdEncoding.DecodeString(encoded)
				if err != nil {
					return nil, fmt.Errorf("SESSION_API_CA_B64: %w", err)
				}
				ca = string(decoded)
			}
		}
		config := &tls.Config{ServerName: origin.Hostname()}
		if ca != "" {
			pool := x509.NewCertPool()
			if !pool.AppendCertsFromPEM([]byte(ca)) {
				return nil, errors.New("the CA is no PEM certificate")
			}
			config.RootCAs = pool
		}
		transport.TLSClientConfig = config
	}
	if addr := os.Getenv("SESSION_API_ADDR"); addr != "" {
		transport.DialContext = func(ctx context.Context, network, _ string) (net.Conn, error) {
			return (&net.Dialer{}).DialContext(ctx, network, addr)
		}
	}
	return &http.Client{Timeout: requestTimeout, Transport: transport}, nil
}

func post(ctx context.Context, client *http.Client, target, token string, body []byte) (int, []byte, error) {
	req, err := http.NewRequestWithContext(ctx, http.MethodPost, target, bytes.NewReader(body))
	if err != nil {
		return 0, nil, err
	}
	req.Header.Set("Content-Type", protobuf)
	req.Header.Set("Accept", protobuf)
	if token != "" {
		req.Header.Set("Authorization", "Bearer "+token)
	}
	res, err := client.Do(req)
	if err != nil {
		return 0, nil, err
	}
	defer res.Body.Close()
	reply, err := io.ReadAll(io.LimitReader(res.Body, maxReply))
	return res.StatusCode, reply, err
}

func putTag(b []byte, field, wire int) []byte {
	return putUvarint(b, uint64(field)<<3|uint64(wire))
}

func putUvarint(b []byte, v uint64) []byte {
	for v >= 0x80 {
		b = append(b, byte(v)|0x80)
		v >>= 7
	}
	return append(b, byte(v))
}

func putVarint(b []byte, field int, v uint64) []byte {
	return putUvarint(putTag(b, field, 0), v)
}

func putBytes(b []byte, field int, p []byte) []byte {
	return append(putUvarint(putTag(b, field, 2), uint64(len(p))), p...)
}

func uvarint(b []byte) (uint64, []byte, error) {
	var v uint64
	for i := 0; i < len(b) && i < 10; i++ {
		v |= uint64(b[i]&0x7f) << (7 * i)
		if b[i] < 0x80 {
			return v, b[i+1:], nil
		}
	}
	return 0, nil, errors.New("malformed varint")
}

func fields(b []byte, each func(field int, v uint64, p []byte)) error {
	for len(b) > 0 {
		tag, rest, err := uvarint(b)
		if err != nil {
			return err
		}
		b = rest
		field := int(tag >> 3)
		switch tag & 7 {
		case 0:
			v, rest, err := uvarint(b)
			if err != nil {
				return err
			}
			b = rest
			each(field, v, nil)
		case 1:
			if len(b) < 8 {
				return errors.New("malformed fixed64")
			}
			b = b[8:]
		case 2:
			n, rest, err := uvarint(b)
			if err != nil || n > uint64(len(rest)) {
				return errors.New("malformed length")
			}
			each(field, 0, rest[:n])
			b = rest[n:]
		case 5:
			if len(b) < 4 {
				return errors.New("malformed fixed32")
			}
			b = b[4:]
		default:
			return fmt.Errorf("wire type %d", tag&7)
		}
	}
	return nil
}

func sleep(ctx context.Context, d time.Duration) {
	if d <= 0 {
		return
	}
	select {
	case <-time.After(d):
	case <-ctx.Done():
	}
}

func env(key, fallback string) string {
	if value := strings.TrimSpace(os.Getenv(key)); value != "" {
		return value
	}
	return fallback
}

func logOnce(last *string, line string) {
	if *last == line {
		return
	}
	*last = line
	logf("%s", line)
}

func logf(format string, args ...any) {
	slog.Info(fmt.Sprintf(format, args...))
}

func fatalf(format string, args ...any) {
	slog.Error(fmt.Sprintf(format, args...))
	os.Exit(1)
}
