// Package acmetest is an ACME CA for tests. It speaks the part of RFC 8555 an
// order for one DNS name needs, checks no signature, and asks its Validate
// hook whether a challenge is answered.
package acmetest

import (
	"crypto"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/sha256"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/base64"
	"encoding/json"
	"encoding/pem"
	"fmt"
	"io"
	"math/big"
	"net/http"
	"net/http/httptest"
	"strconv"
	"strings"
	"sync"
	"time"
)

// Challenge is what the CA was asked to validate.
type Challenge struct {
	Type             string
	Hostname         string
	Token            string
	KeyAuthorization string
}

type order struct {
	hostname  string
	account   string
	token     string
	authz     string
	status    string
	certPEM   []byte
	requested []string
}

type Server struct {
	// Validate decides a challenge. A nil hook accepts every challenge.
	Validate func(Challenge) error
	// PreAuthorized makes every authorisation valid from the start, as a CA
	// does for an account that validated the name a short while ago.
	PreAuthorized bool
	Lifetime      time.Duration

	server *httptest.Server
	base   string
	caKey  crypto.Signer
	caCert *x509.Certificate

	mu       sync.Mutex
	accounts map[string]string
	orders   []*order
}

// New starts a CA with a key of its own on a loopback port.
func New() *Server {
	key, _ := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	template := &x509.Certificate{
		SerialNumber: big.NewInt(1), Subject: pkix.Name{CommonName: "acmetest CA"},
		NotBefore: time.Now().Add(-time.Hour), NotAfter: time.Now().Add(365 * 24 * time.Hour),
		IsCA: true, BasicConstraintsValid: true, KeyUsage: x509.KeyUsageCertSign,
	}
	der, _ := x509.CreateCertificate(rand.Reader, template, template, &key.PublicKey, key)
	cert, _ := x509.ParseCertificate(der)
	s := NewHandler("", cert, key)
	s.server = httptest.NewServer(s)
	s.base = s.server.URL
	return s
}

// NewHandler makes a CA that signs with the given certificate and key and is
// served by the caller at baseURL.
func NewHandler(baseURL string, caCert *x509.Certificate, caKey crypto.Signer) *Server {
	return &Server{Lifetime: 90 * 24 * time.Hour, accounts: make(map[string]string), base: strings.TrimRight(baseURL, "/"), caCert: caCert, caKey: caKey}
}

func (s *Server) ServeHTTP(w http.ResponseWriter, r *http.Request) { s.serve(w, r) }

func (s *Server) Close() { s.server.Close() }

func (s *Server) DirectoryURL() string { return s.base + "/dir" }

// Orders counts the orders opened so far.
func (s *Server) Orders() int {
	s.mu.Lock()
	defer s.mu.Unlock()
	return len(s.orders)
}

// Accounts counts the accounts registered so far.
func (s *Server) Accounts() int {
	s.mu.Lock()
	defer s.mu.Unlock()
	return len(s.accounts)
}

type jws struct {
	Protected string `json:"protected"`
	Payload   string `json:"payload"`
}

type protected struct {
	Kid string          `json:"kid"`
	Jwk json.RawMessage `json:"jwk"`
}

func thumbprint(jwk json.RawMessage) (string, error) {
	var key struct {
		Crv string `json:"crv"`
		Kty string `json:"kty"`
		X   string `json:"x"`
		Y   string `json:"y"`
	}
	if err := json.Unmarshal(jwk, &key); err != nil {
		return "", err
	}
	canonical := fmt.Sprintf(`{"crv":%q,"kty":%q,"x":%q,"y":%q}`, key.Crv, key.Kty, key.X, key.Y)
	sum := sha256.Sum256([]byte(canonical))
	return base64.RawURLEncoding.EncodeToString(sum[:]), nil
}

func (s *Server) problem(w http.ResponseWriter, status int, kind, detail string) {
	w.Header().Set("Content-Type", "application/problem+json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(map[string]any{"type": "urn:ietf:params:acme:error:" + kind, "detail": detail, "status": status})
}

func (s *Server) reply(w http.ResponseWriter, status int, body any) {
	w.Header().Set("Content-Type", "application/json")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(body)
}

func (s *Server) url(parts ...any) string {
	return s.base + "/" + strings.TrimLeft(fmt.Sprint(parts...), "/")
}

func (s *Server) orderBody(id int, o *order) map[string]any {
	body := map[string]any{
		"status":         o.status,
		"identifiers":    []map[string]string{{"type": "dns", "value": o.hostname}},
		"authorizations": []string{s.url("authz/", id)},
		"finalize":       s.url("finalize/", id),
	}
	if o.status == "valid" {
		body["certificate"] = s.url("cert/", id)
	}
	return body
}

func (s *Server) serve(w http.ResponseWriter, r *http.Request) {
	w.Header().Set("Replay-Nonce", strconv.FormatInt(time.Now().UnixNano(), 36))
	if r.URL.Path == "/dir" {
		s.reply(w, http.StatusOK, map[string]string{"newNonce": s.url("nonce"), "newAccount": s.url("acct"), "newOrder": s.url("order")})
		return
	}
	if r.URL.Path == "/nonce" {
		w.WriteHeader(http.StatusOK)
		return
	}
	raw, err := io.ReadAll(r.Body)
	if err != nil {
		s.problem(w, http.StatusBadRequest, "malformed", err.Error())
		return
	}
	var envelope jws
	var head protected
	if err := json.Unmarshal(raw, &envelope); err != nil {
		s.problem(w, http.StatusBadRequest, "malformed", err.Error())
		return
	}
	headBytes, _ := base64.RawURLEncoding.DecodeString(envelope.Protected)
	_ = json.Unmarshal(headBytes, &head)
	payload, _ := base64.RawURLEncoding.DecodeString(envelope.Payload)

	s.mu.Lock()
	defer s.mu.Unlock()
	if r.URL.Path == "/acct" {
		print, err := thumbprint(head.Jwk)
		if err != nil {
			s.problem(w, http.StatusBadRequest, "malformed", err.Error())
			return
		}
		var req struct {
			OnlyReturnExisting bool `json:"onlyReturnExisting"`
		}
		_ = json.Unmarshal(payload, &req)
		kid := s.url("acct/", print)
		status := http.StatusOK
		if _, known := s.accounts[kid]; !known {
			if req.OnlyReturnExisting {
				s.problem(w, http.StatusBadRequest, "accountDoesNotExist", "no account for this key")
				return
			}
			s.accounts[kid] = print
			status = http.StatusCreated
		}
		w.Header().Set("Location", kid)
		s.reply(w, status, map[string]any{"status": "valid"})
		return
	}
	print, known := s.accounts[head.Kid]
	if !known {
		s.problem(w, http.StatusUnauthorized, "accountDoesNotExist", "unknown account")
		return
	}
	kind, rest, _ := strings.Cut(strings.TrimPrefix(r.URL.Path, "/"), "/")
	if kind == "order" && rest == "" {
		var req struct {
			Identifiers []struct{ Type, Value string } `json:"identifiers"`
		}
		if err := json.Unmarshal(payload, &req); err != nil || len(req.Identifiers) != 1 {
			s.problem(w, http.StatusBadRequest, "malformed", "an order names one identifier")
			return
		}
		token := make([]byte, 16)
		_, _ = rand.Read(token)
		o := &order{hostname: req.Identifiers[0].Value, account: print, token: base64.RawURLEncoding.EncodeToString(token), authz: "pending", status: "pending"}
		if s.PreAuthorized {
			o.authz, o.status = "valid", "ready"
		}
		s.orders = append(s.orders, o)
		id := len(s.orders) - 1
		w.Header().Set("Location", s.url("order/", id))
		s.reply(w, http.StatusCreated, s.orderBody(id, o))
		return
	}
	id, method, _ := strings.Cut(rest, "/")
	index, err := strconv.Atoi(id)
	if err != nil || index < 0 || index >= len(s.orders) {
		s.problem(w, http.StatusNotFound, "malformed", "no such order")
		return
	}
	o := s.orders[index]
	if o.account != print {
		s.problem(w, http.StatusUnauthorized, "unauthorized", "the order belongs to another account")
		return
	}
	challenge := func(kind string) map[string]any {
		status := "pending"
		if o.authz != "pending" {
			status = o.authz
		}
		return map[string]any{"type": kind, "url": s.url("chall/", index, "/", kind), "token": o.token, "status": status}
	}
	switch kind {
	case "order":
		w.Header().Set("Location", s.url("order/", index))
		s.reply(w, http.StatusOK, s.orderBody(index, o))
	case "authz":
		s.reply(w, http.StatusOK, map[string]any{
			"status":     o.authz,
			"identifier": map[string]string{"type": "dns", "value": o.hostname},
			"challenges": []map[string]any{challenge("http-01"), challenge("tls-alpn-01")},
		})
	case "chall":
		o.requested = append(o.requested, method)
		asked := Challenge{Type: method, Hostname: o.hostname, Token: o.token, KeyAuthorization: o.token + "." + print}
		validate := s.Validate
		s.mu.Unlock()
		var failure error
		if validate != nil {
			failure = validate(asked)
		}
		s.mu.Lock()
		if failure != nil {
			o.authz, o.status = "invalid", "invalid"
		} else {
			o.authz, o.status = "valid", "ready"
		}
		s.reply(w, http.StatusOK, challenge(method))
	case "finalize":
		if o.status != "ready" {
			s.problem(w, http.StatusForbidden, "orderNotReady", "the order is "+o.status)
			return
		}
		var req struct {
			Csr string `json:"csr"`
		}
		_ = json.Unmarshal(payload, &req)
		der, _ := base64.RawURLEncoding.DecodeString(req.Csr)
		csr, err := x509.ParseCertificateRequest(der)
		if err != nil || len(csr.DNSNames) != 1 || csr.DNSNames[0] != o.hostname {
			s.problem(w, http.StatusBadRequest, "badCSR", "the request is not for the name of the order")
			return
		}
		o.certPEM = s.issue(csr.PublicKey, o.hostname)
		o.status = "valid"
		w.Header().Set("Location", s.url("order/", index))
		s.reply(w, http.StatusOK, s.orderBody(index, o))
	case "cert":
		w.Header().Set("Content-Type", "application/pem-certificate-chain")
		_, _ = w.Write(o.certPEM)
	default:
		s.problem(w, http.StatusNotFound, "malformed", "unknown path")
	}
}

func (s *Server) issue(public crypto.PublicKey, hostname string) []byte {
	serial, _ := rand.Int(rand.Reader, new(big.Int).Lsh(big.NewInt(1), 100))
	now := time.Now()
	template := &x509.Certificate{
		SerialNumber: serial, Subject: pkix.Name{CommonName: hostname}, DNSNames: []string{hostname},
		NotBefore: now.Add(-time.Minute), NotAfter: now.Add(s.Lifetime),
		KeyUsage: x509.KeyUsageDigitalSignature, ExtKeyUsage: []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth},
	}
	der, _ := x509.CreateCertificate(rand.Reader, template, s.caCert, public, s.caKey)
	out := pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: der})
	return append(out, pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: s.caCert.Raw})...)
}
