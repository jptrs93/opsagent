package netproxy

import (
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/sha256"
	"crypto/tls"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/asn1"
	"math/big"
	"sync"
	"time"
)

const acmeTLSProtocol = "acme-tls/1"

var acmeIdentifierOID = asn1.ObjectIdentifier{1, 3, 6, 1, 5, 5, 7, 1, 31}

// alpnChallengeCert builds the certificate of a TLS-ALPN-01 handshake: self
// signed, for the hostname alone, with the SHA-256 of the key authorisation
// in the critical acmeIdentifier extension. It needs no account key, so an
// answering node builds it from the answer it was given.
func alpnChallengeCert(hostname, keyAuthorization string) (*tls.Certificate, error) {
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		return nil, err
	}
	digest := sha256.Sum256([]byte(keyAuthorization))
	identifier, err := asn1.Marshal(digest[:])
	if err != nil {
		return nil, err
	}
	serial, err := rand.Int(rand.Reader, new(big.Int).Lsh(big.NewInt(1), 127))
	if err != nil {
		return nil, err
	}
	now := time.Now()
	template := &x509.Certificate{
		SerialNumber:          serial,
		Subject:               pkix.Name{CommonName: "ACME challenge"},
		DNSNames:              []string{hostname},
		NotBefore:             now.Add(-time.Hour),
		NotAfter:              now.Add(24 * time.Hour),
		KeyUsage:              x509.KeyUsageDigitalSignature,
		BasicConstraintsValid: true,
		ExtraExtensions:       []pkix.Extension{{Id: acmeIdentifierOID, Critical: true, Value: identifier}},
	}
	der, err := x509.CreateCertificate(rand.Reader, template, template, &key.PublicKey, key)
	if err != nil {
		return nil, err
	}
	return &tls.Certificate{Certificate: [][]byte{der}, PrivateKey: key}, nil
}

// alpnCertCache keeps the certificate of each answer across snapshots, so a
// snapshot that changes something else builds no key.
type alpnCertCache struct {
	mu    sync.Mutex
	certs map[string]alpnCert
}

type alpnCert struct {
	keyAuthorization string
	cert             *tls.Certificate
}

func (c *alpnCertCache) get(hostname, keyAuthorization string) (*tls.Certificate, error) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if held, ok := c.certs[hostname]; ok && held.keyAuthorization == keyAuthorization {
		return held.cert, nil
	}
	cert, err := alpnChallengeCert(hostname, keyAuthorization)
	if err != nil {
		return nil, err
	}
	if c.certs == nil {
		c.certs = make(map[string]alpnCert)
	}
	c.certs[hostname] = alpnCert{keyAuthorization: keyAuthorization, cert: cert}
	return cert, nil
}

func (c *alpnCertCache) keep(live map[string]*tls.Certificate) {
	c.mu.Lock()
	defer c.mu.Unlock()
	for hostname := range c.certs {
		if _, ok := live[hostname]; !ok {
			delete(c.certs, hostname)
		}
	}
}
