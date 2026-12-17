package acmetest

import (
	"bytes"
	"crypto/sha256"
	"crypto/tls"
	"encoding/asn1"
	"errors"
	"fmt"
	"io"
	"net"
	"net/http"
	"strconv"
	"time"
)

var acmeIdentifierOID = asn1.ObjectIdentifier{1, 3, 6, 1, 5, 5, 7, 1, 31}

// Dial validates a challenge as a CA does, over the network. It connects to
// every address the hostname resolves to, where a CA picks one, so a test
// fails when any publishing node does not serve the answer.
type Dial struct {
	// Resolve gives the addresses of a hostname. Nil uses the system resolver.
	Resolve  func(hostname string) ([]string, error)
	HTTPPort int
	TLSPort  int
	Timeout  time.Duration
}

func (d Dial) Validate(c Challenge) error {
	resolve := d.Resolve
	if resolve == nil {
		resolve = net.LookupHost
	}
	addresses, err := resolve(c.Hostname)
	if err != nil {
		return fmt.Errorf("resolving %s: %w", c.Hostname, err)
	}
	if len(addresses) == 0 {
		return fmt.Errorf("%s resolves to no address", c.Hostname)
	}
	timeout := d.Timeout
	if timeout == 0 {
		timeout = 10 * time.Second
	}
	for _, address := range addresses {
		switch c.Type {
		case "http-01":
			err = d.http01(c, address, timeout)
		case "tls-alpn-01":
			err = d.tlsALPN01(c, address, timeout)
		default:
			err = fmt.Errorf("unknown challenge type %q", c.Type)
		}
		if err != nil {
			return fmt.Errorf("%s at %s: %w", c.Type, address, err)
		}
	}
	return nil
}

func port(value, fallback int) string {
	if value == 0 {
		value = fallback
	}
	return strconv.Itoa(value)
}

func (d Dial) http01(c Challenge, address string, timeout time.Duration) error {
	client := &http.Client{Timeout: timeout, CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse }}
	req, err := http.NewRequest(http.MethodGet, "http://"+net.JoinHostPort(address, port(d.HTTPPort, 80))+"/.well-known/acme-challenge/"+c.Token, nil)
	if err != nil {
		return err
	}
	req.Host = c.Hostname
	resp, err := client.Do(req)
	if err != nil {
		return err
	}
	defer resp.Body.Close()
	body, err := io.ReadAll(io.LimitReader(resp.Body, 4096))
	if err != nil {
		return err
	}
	if resp.StatusCode != http.StatusOK {
		return fmt.Errorf("status %d", resp.StatusCode)
	}
	if string(bytes.TrimSpace(body)) != c.KeyAuthorization {
		return errors.New("the response is not the key authorisation")
	}
	return nil
}

func (d Dial) tlsALPN01(c Challenge, address string, timeout time.Duration) error {
	dialer := &net.Dialer{Timeout: timeout}
	conn, err := tls.DialWithDialer(dialer, "tcp", net.JoinHostPort(address, port(d.TLSPort, 443)), &tls.Config{
		ServerName: c.Hostname, NextProtos: []string{"acme-tls/1"}, InsecureSkipVerify: true, MinVersion: tls.VersionTLS12,
	})
	if err != nil {
		return err
	}
	defer conn.Close()
	state := conn.ConnectionState()
	if state.NegotiatedProtocol != "acme-tls/1" {
		return fmt.Errorf("negotiated protocol %q, want acme-tls/1", state.NegotiatedProtocol)
	}
	if len(state.PeerCertificates) == 0 {
		return errors.New("no certificate")
	}
	leaf := state.PeerCertificates[0]
	if len(leaf.DNSNames) != 1 || leaf.DNSNames[0] != c.Hostname {
		return fmt.Errorf("certificate names %v, want %s alone", leaf.DNSNames, c.Hostname)
	}
	sum := sha256.Sum256([]byte(c.KeyAuthorization))
	want, _ := asn1.Marshal(sum[:])
	for _, ext := range leaf.Extensions {
		if !ext.Id.Equal(acmeIdentifierOID) {
			continue
		}
		if !ext.Critical {
			return errors.New("the acmeIdentifier extension is not critical")
		}
		if !bytes.Equal(ext.Value, want) {
			return errors.New("the acmeIdentifier extension does not hold the digest of the key authorisation")
		}
		return nil
	}
	return errors.New("the certificate has no acmeIdentifier extension")
}
