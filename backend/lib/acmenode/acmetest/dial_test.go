package acmetest

import (
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/tls"
	"net"
	"net/http"
	"net/http/httptest"
	"strconv"
	"strings"
	"testing"

	"golang.org/x/crypto/acme"
)

func portOf(t *testing.T, address string) int {
	t.Helper()
	_, value, err := net.SplitHostPort(address)
	if err != nil {
		t.Fatal(err)
	}
	n, _ := strconv.Atoi(value)
	return n
}

func TestDialValidatesBothMethodsAtEveryAddress(t *testing.T) {
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	client := &acme.Client{Key: key}
	const token = "token"
	keyAuthorization, err := client.HTTP01ChallengeResponse(token)
	if err != nil {
		t.Fatal(err)
	}
	asked := Challenge{Hostname: "app.test", Token: token, KeyAuthorization: keyAuthorization}

	web := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if r.Host != "app.test" || r.URL.Path != "/.well-known/acme-challenge/"+token {
			http.NotFound(w, r)
			return
		}
		_, _ = w.Write([]byte(keyAuthorization))
	}))
	defer web.Close()

	cert, err := client.TLSALPN01ChallengeCert(token, "app.test")
	if err != nil {
		t.Fatal(err)
	}
	listener, err := tls.Listen("tcp", "127.0.0.1:0", &tls.Config{Certificates: []tls.Certificate{cert}, NextProtos: []string{"acme-tls/1"}})
	if err != nil {
		t.Fatal(err)
	}
	defer listener.Close()
	go func() {
		for {
			conn, err := listener.Accept()
			if err != nil {
				return
			}
			go func() {
				_ = conn.(*tls.Conn).Handshake()
				_ = conn.Close()
			}()
		}
	}()

	dial := Dial{
		Resolve:  func(string) ([]string, error) { return []string{"127.0.0.1"}, nil },
		HTTPPort: portOf(t, strings.TrimPrefix(web.URL, "http://")),
		TLSPort:  portOf(t, listener.Addr().String()),
	}
	for _, kind := range []string{"http-01", "tls-alpn-01"} {
		asked.Type = kind
		if err := dial.Validate(asked); err != nil {
			t.Fatalf("%s: %v", kind, err)
		}
		wrong := asked
		wrong.KeyAuthorization = token + ".another-account"
		if err := dial.Validate(wrong); err == nil {
			t.Fatalf("%s: an answer for another account was accepted", kind)
		}
	}

	unreachable, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	closed := portOf(t, unreachable.Addr().String())
	_ = unreachable.Close()
	asked.Type = "http-01"
	dial.Resolve = func(string) ([]string, error) { return []string{"127.0.0.1", "127.0.0.1"}, nil }
	if err := dial.Validate(asked); err != nil {
		t.Fatalf("two addresses that both answer: %v", err)
	}
	dial.HTTPPort = closed
	if err := dial.Validate(asked); err == nil {
		t.Fatal("an address that does not answer was accepted")
	}
}
