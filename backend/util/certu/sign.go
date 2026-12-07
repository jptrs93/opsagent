package certu

import (
	"crypto"
	"crypto/ecdsa"
	"crypto/ed25519"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/sha256"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/hex"
	"encoding/pem"
	"fmt"
	"math/big"
	"net"
	"strings"
	"time"
)

func GenerateClusterCA(name string) (certPEM, keyPEM []byte, err error) {
	if name == "" {
		return nil, nil, fmt.Errorf("CA name is empty")
	}
	pub, priv, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		return nil, nil, fmt.Errorf("generating CA key: %w", err)
	}
	serial, err := randomSerial()
	if err != nil {
		return nil, nil, err
	}
	tmpl := &x509.Certificate{
		SerialNumber: serial,
		Subject: pkix.Name{
			CommonName: name,
		},
		NotBefore:             time.Now().Add(-time.Minute),
		NotAfter:              time.Now().Add(caValidity),
		KeyUsage:              x509.KeyUsageCertSign | x509.KeyUsageCRLSign,
		BasicConstraintsValid: true,
		IsCA:                  true,
	}
	certDER, err := x509.CreateCertificate(rand.Reader, tmpl, tmpl, pub, priv)
	if err != nil {
		return nil, nil, fmt.Errorf("signing CA certificate: %w", err)
	}
	keyPEM, err = marshalPrivateKey(priv)
	if err != nil {
		return nil, nil, err
	}
	return pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: certDER}), keyPEM, nil
}

const (
	caValidity            = 100 * 365 * 24 * time.Hour
	secondaryCertValidity = 365 * 24 * time.Hour
)

func GenerateWorkloadCA(name string) (certPEM, keyPEM []byte, err error) {
	if name == "" {
		return nil, nil, fmt.Errorf("CA name is empty")
	}
	pub, priv, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		return nil, nil, fmt.Errorf("generating CA key: %w", err)
	}
	serial, err := randomSerial()
	if err != nil {
		return nil, nil, err
	}
	tmpl := &x509.Certificate{
		SerialNumber: serial,
		Subject: pkix.Name{
			CommonName: name,
		},
		NotBefore:             time.Now().Add(-time.Minute),
		NotAfter:              time.Now().Add(caValidity),
		KeyUsage:              x509.KeyUsageCertSign | x509.KeyUsageCRLSign,
		BasicConstraintsValid: true,
		IsCA:                  true,
	}
	certDER, err := x509.CreateCertificate(rand.Reader, tmpl, tmpl, pub, priv)
	if err != nil {
		return nil, nil, fmt.Errorf("signing CA certificate: %w", err)
	}
	keyPEM, err = marshalPrivateKey(priv)
	if err != nil {
		return nil, nil, err
	}
	return pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: certDER}), keyPEM, nil
}

func GenerateNodeCertificate(caCertPEM, caKeyPEM []byte, nodeName string) (certPEM, keyPEM []byte, err error) {
	return GenerateNodeCertificateWithServerName(caCertPEM, caKeyPEM, nodeName, nodeName)
}

// PrimaryServerName is the DNS name in the primary's cluster certificate
// and the server name every secondary verifies it against. It is a fixed
// label, not a hostname, so the two sides always agree.
const PrimaryServerName = "primary"

func GenerateNodeCertificateWithServerName(caCertPEM, caKeyPEM []byte, commonName, serverName string) (certPEM, keyPEM []byte, err error) {
	if commonName == "" {
		return nil, nil, fmt.Errorf("node name is empty")
	}
	if serverName == "" {
		return nil, nil, fmt.Errorf("server name is empty")
	}
	_, caCert, err := ParseCertificate(caCertPEM, "CA cert")
	if err != nil {
		return nil, nil, err
	}
	caKey, err := parsePrivateKey(caKeyPEM, "CA key")
	if err != nil {
		return nil, nil, err
	}
	pub, priv, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		return nil, nil, fmt.Errorf("generating node key: %w", err)
	}
	serial, err := randomSerial()
	if err != nil {
		return nil, nil, err
	}
	tmpl := &x509.Certificate{
		SerialNumber: serial,
		Subject: pkix.Name{
			CommonName: commonName,
		},
		DNSNames:    []string{serverName},
		NotBefore:   time.Now().Add(-time.Minute),
		NotAfter:    time.Now().Add(365 * 24 * time.Hour),
		KeyUsage:    x509.KeyUsageDigitalSignature,
		ExtKeyUsage: []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth},
	}
	if ip := net.ParseIP(serverName); ip != nil {
		tmpl.IPAddresses = []net.IP{ip}
	}
	certDER, err := x509.CreateCertificate(rand.Reader, tmpl, caCert, pub, caKey)
	if err != nil {
		return nil, nil, fmt.Errorf("signing node certificate: %w", err)
	}
	keyPEM, err = marshalPrivateKey(priv)
	if err != nil {
		return nil, nil, err
	}
	return pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: certDER}), keyPEM, nil
}

func SignWorkloadCertificate(caCertPEM, caKeyPEM []byte, commonName string, names []string, validity time.Duration) (certPEM, keyPEM []byte, err error) {
	if commonName == "" {
		return nil, nil, fmt.Errorf("workload certificate common name is empty")
	}
	_, caCert, err := ParseCertificate(caCertPEM, "workload CA cert")
	if err != nil {
		return nil, nil, err
	}
	caKey, err := parsePrivateKey(caKeyPEM, "workload CA key")
	if err != nil {
		return nil, nil, err
	}
	pub, priv, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		return nil, nil, fmt.Errorf("generating workload key: %w", err)
	}
	serial, err := randomSerial()
	if err != nil {
		return nil, nil, err
	}
	dnsNames, ipAddresses := ServerCertificateNames(names)
	tmpl := &x509.Certificate{
		SerialNumber: serial,
		Subject: pkix.Name{
			CommonName: commonName,
		},
		DNSNames:    dnsNames,
		IPAddresses: ipAddresses,
		NotBefore:   time.Now().Add(-time.Minute),
		NotAfter:    time.Now().Add(validity),
		KeyUsage:    x509.KeyUsageDigitalSignature,
		ExtKeyUsage: []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth},
	}
	certDER, err := x509.CreateCertificate(rand.Reader, tmpl, caCert, pub, caKey)
	if err != nil {
		return nil, nil, fmt.Errorf("signing workload certificate: %w", err)
	}
	keyPEM, err = marshalPrivateKey(priv)
	if err != nil {
		return nil, nil, err
	}
	return pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: certDER}), keyPEM, nil
}

// GenerateWebUICA creates a CA meant to be imported into OS and browser trust
// stores. It is ECDSA P-256 rather than Ed25519 like the cluster and workload
// CAs: Ed25519 server certificates are still rejected by Safari, older
// LibreSSL/OpenSSL clients, and some trust-store importers, whereas P-256 is
// accepted everywhere.
func GenerateWebUICA(name string, validity time.Duration) (certPEM, keyPEM []byte, err error) {
	if name == "" {
		return nil, nil, fmt.Errorf("CA name is empty")
	}
	priv, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		return nil, nil, fmt.Errorf("generating CA key: %w", err)
	}
	serial, err := randomSerial()
	if err != nil {
		return nil, nil, err
	}
	tmpl := &x509.Certificate{
		SerialNumber:          serial,
		Subject:               pkix.Name{CommonName: name, Organization: []string{"OpenDeploy"}},
		NotBefore:             time.Now().Add(-time.Minute),
		NotAfter:              time.Now().Add(validity),
		KeyUsage:              x509.KeyUsageCertSign | x509.KeyUsageCRLSign,
		BasicConstraintsValid: true,
		IsCA:                  true,
		MaxPathLenZero:        true,
	}
	certDER, err := x509.CreateCertificate(rand.Reader, tmpl, tmpl, &priv.PublicKey, priv)
	if err != nil {
		return nil, nil, fmt.Errorf("signing CA certificate: %w", err)
	}
	keyPEM, err = marshalPrivateKey(priv)
	if err != nil {
		return nil, nil, err
	}
	return pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: certDER}), keyPEM, nil
}

// SignWebUICertificate issues a browser-facing server certificate (ECDSA
// P-256, see GenerateWebUICA) under the given CA for the given names.
func SignWebUICertificate(caCertPEM, caKeyPEM []byte, commonName string, names []string, validity time.Duration) (certPEM, keyPEM []byte, err error) {
	if commonName == "" {
		return nil, nil, fmt.Errorf("Web UI certificate common name is empty")
	}
	_, caCert, err := ParseCertificate(caCertPEM, "Web UI CA cert")
	if err != nil {
		return nil, nil, err
	}
	caKey, err := parsePrivateKey(caKeyPEM, "Web UI CA key")
	if err != nil {
		return nil, nil, err
	}
	priv, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		return nil, nil, fmt.Errorf("generating Web UI key: %w", err)
	}
	serial, err := randomSerial()
	if err != nil {
		return nil, nil, err
	}
	dnsNames, ipAddresses := ServerCertificateNames(names)
	tmpl := &x509.Certificate{
		SerialNumber:          serial,
		Subject:               pkix.Name{CommonName: commonName},
		DNSNames:              dnsNames,
		IPAddresses:           ipAddresses,
		NotBefore:             time.Now().Add(-time.Minute),
		NotAfter:              time.Now().Add(validity),
		KeyUsage:              x509.KeyUsageDigitalSignature,
		ExtKeyUsage:           []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth},
		BasicConstraintsValid: true,
	}
	certDER, err := x509.CreateCertificate(rand.Reader, tmpl, caCert, &priv.PublicKey, caKey)
	if err != nil {
		return nil, nil, fmt.Errorf("signing Web UI certificate: %w", err)
	}
	keyPEM, err = marshalPrivateKey(priv)
	if err != nil {
		return nil, nil, err
	}
	return pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: certDER}), keyPEM, nil
}

func GenerateSelfSignedServerCertificate(names []string) (certPEM, keyPEM []byte, err error) {
	pub, priv, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		return nil, nil, fmt.Errorf("generating server key: %w", err)
	}
	serial, err := randomSerial()
	if err != nil {
		return nil, nil, err
	}
	dnsNames, ipAddresses := ServerCertificateNames(names)
	commonName := "opendeploy"
	if len(dnsNames) > 0 {
		commonName = dnsNames[0]
	} else if len(ipAddresses) > 0 {
		commonName = ipAddresses[0].String()
	}
	tmpl := &x509.Certificate{
		SerialNumber: serial,
		Subject: pkix.Name{
			CommonName: commonName,
		},
		DNSNames:              dnsNames,
		IPAddresses:           ipAddresses,
		NotBefore:             time.Now().Add(-time.Minute),
		NotAfter:              time.Now().Add(2 * 365 * 24 * time.Hour),
		KeyUsage:              x509.KeyUsageDigitalSignature,
		ExtKeyUsage:           []x509.ExtKeyUsage{x509.ExtKeyUsageServerAuth},
		BasicConstraintsValid: true,
	}
	certDER, err := x509.CreateCertificate(rand.Reader, tmpl, tmpl, pub, priv)
	if err != nil {
		return nil, nil, fmt.Errorf("signing self-signed server certificate: %w", err)
	}
	keyPEM, err = marshalPrivateKey(priv)
	if err != nil {
		return nil, nil, err
	}
	return pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: certDER}), keyPEM, nil
}

func ServerCertificateNames(names []string) ([]string, []net.IP) {
	dnsSeen := map[string]bool{}
	ipSeen := map[string]bool{}
	dnsNames := []string{}
	ipAddresses := []net.IP{}
	add := func(name string) {
		name = strings.TrimSpace(name)
		if name == "" || name == "0.0.0.0" || name == "::" {
			return
		}
		if host, _, err := net.SplitHostPort(name); err == nil {
			name = strings.Trim(host, "[]")
		}
		if ip := net.ParseIP(name); ip != nil {
			key := ip.String()
			if !ipSeen[key] {
				ipSeen[key] = true
				ipAddresses = append(ipAddresses, ip)
			}
			return
		}
		if !dnsSeen[name] {
			dnsSeen[name] = true
			dnsNames = append(dnsNames, name)
		}
	}
	for _, name := range names {
		add(name)
	}
	add("localhost")
	add("127.0.0.1")
	add("::1")
	return dnsNames, ipAddresses
}

func GenerateSecondaryKey() ([]byte, error) {
	_, priv, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		return nil, fmt.Errorf("generating secondary key: %w", err)
	}
	return marshalPrivateKey(priv)
}

func GenerateSecondaryCertificateRequest(requestingMachineID string) (csrPEM, keyPEM []byte, err error) {
	if requestingMachineID == "" {
		return nil, nil, fmt.Errorf("requesting machine ID is empty")
	}
	_, priv, err := ed25519.GenerateKey(rand.Reader)
	if err != nil {
		return nil, nil, fmt.Errorf("generating secondary key: %w", err)
	}
	keyPEM, err = marshalPrivateKey(priv)
	if err != nil {
		return nil, nil, err
	}
	csrPEM, err = secondaryCertificateRequest(requestingMachineID, priv)
	if err != nil {
		return nil, nil, err
	}
	return csrPEM, keyPEM, nil
}

func SecondaryIdentity(keyPEM []byte) (identifier string, csrPEM []byte, err error) {
	priv, err := parsePrivateKey(keyPEM, "secondary key")
	if err != nil {
		return "", nil, err
	}
	signer, ok := priv.(crypto.Signer)
	if !ok {
		return "", nil, fmt.Errorf("secondary key does not support signing")
	}
	identifier, err = publicKeySPKISHA256Hex(signer.Public())
	if err != nil {
		return "", nil, err
	}
	csrPEM, err = secondaryCertificateRequest(identifier, priv)
	if err != nil {
		return "", nil, err
	}
	return identifier, csrPEM, nil
}

func VerifySecondaryCertificateRequest(csrPEM []byte, identifier string) error {
	got, err := SecondaryCertificateRequestIdentifier(csrPEM)
	if err != nil {
		return err
	}
	if got != identifier {
		return fmt.Errorf("secondary identifier is not the SHA-256 of the CSR public key")
	}
	return nil
}

// SecondaryCertificateRequestIdentifier is the identifier of the node a
// certificate request is for: the SHA-256 of its public key, which is also
// its common name. The request is signed with the key, so its holder made
// it.
func SecondaryCertificateRequestIdentifier(csrPEM []byte) (string, error) {
	csr, err := parseCertificateRequest(csrPEM)
	if err != nil {
		return "", err
	}
	if err := csr.CheckSignature(); err != nil {
		return "", fmt.Errorf("validating secondary CSR signature: %w", err)
	}
	sum := sha256.Sum256(csr.RawSubjectPublicKeyInfo)
	identifier := hex.EncodeToString(sum[:])
	if csr.Subject.CommonName != identifier {
		return "", fmt.Errorf("secondary CSR common name is not the SHA-256 of its public key")
	}
	return identifier, nil
}

func publicKeySPKISHA256Hex(pub any) (string, error) {
	der, err := x509.MarshalPKIXPublicKey(pub)
	if err != nil {
		return "", fmt.Errorf("marshalling secondary public key: %w", err)
	}
	sum := sha256.Sum256(der)
	return hex.EncodeToString(sum[:]), nil
}

func secondaryCertificateRequest(commonName string, priv any) ([]byte, error) {
	tmpl := &x509.CertificateRequest{
		Subject: pkix.Name{CommonName: commonName},
	}
	csrDER, err := x509.CreateCertificateRequest(rand.Reader, tmpl, priv)
	if err != nil {
		return nil, fmt.Errorf("creating secondary CSR: %w", err)
	}
	return pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE REQUEST", Bytes: csrDER}), nil
}

func SignSecondaryCertificateRequestFromPEM(caCertPEM, caKeyPEM, csrPEM []byte, identifier string) ([]byte, []byte, error) {
	if identifier == "" {
		return nil, nil, fmt.Errorf("secondary identifier is empty")
	}
	_, caCert, err := ParseCertificate(caCertPEM, "CA cert")
	if err != nil {
		return nil, nil, err
	}
	caKey, err := parsePrivateKey(caKeyPEM, "CA key")
	if err != nil {
		return nil, nil, err
	}
	csr, err := parseCertificateRequest(csrPEM)
	if err != nil {
		return nil, nil, err
	}
	if signatureErr := csr.CheckSignature(); signatureErr != nil {
		return nil, nil, fmt.Errorf("validating secondary CSR signature: %w", signatureErr)
	}
	if csr.Subject.CommonName != identifier {
		return nil, nil, fmt.Errorf("secondary CSR common name does not match identifier")
	}
	certPEM, _, err := signSecondaryCertificate(caCert, caKey, identifier, csr.PublicKey)
	if err != nil {
		return nil, nil, err
	}
	return caCertPEM, certPEM, nil
}

func SignSecondaryCertificateFromPublicKey(caCertPEM, caKeyPEM []byte, identifier string, publicKey any) (certPEM []byte, notAfter time.Time, err error) {
	if identifier == "" {
		return nil, time.Time{}, fmt.Errorf("secondary identifier is empty")
	}
	_, caCert, err := ParseCertificate(caCertPEM, "CA cert")
	if err != nil {
		return nil, time.Time{}, err
	}
	caKey, err := parsePrivateKey(caKeyPEM, "CA key")
	if err != nil {
		return nil, time.Time{}, err
	}
	return signSecondaryCertificate(caCert, caKey, identifier, publicKey)
}

func signSecondaryCertificate(caCert *x509.Certificate, caKey any, identifier string, publicKey any) (certPEM []byte, notAfter time.Time, err error) {
	serial, err := randomSerial()
	if err != nil {
		return nil, time.Time{}, err
	}
	tmpl := &x509.Certificate{
		SerialNumber: serial,
		Subject: pkix.Name{
			CommonName: identifier,
		},
		NotBefore:   time.Now().Add(-time.Minute),
		NotAfter:    time.Now().Add(secondaryCertValidity),
		KeyUsage:    x509.KeyUsageDigitalSignature,
		ExtKeyUsage: []x509.ExtKeyUsage{x509.ExtKeyUsageClientAuth},
	}
	certDER, err := x509.CreateCertificate(rand.Reader, tmpl, caCert, publicKey, caKey)
	if err != nil {
		return nil, time.Time{}, fmt.Errorf("signing secondary certificate: %w", err)
	}
	return pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: certDER}), tmpl.NotAfter, nil
}

func CertificateNotAfter(certPEM []byte) (time.Time, error) {
	_, cert, err := ParseCertificate(certPEM, "certificate")
	if err != nil {
		return time.Time{}, err
	}
	return cert.NotAfter, nil
}

func ParseCertificate(certPEM []byte, label string) ([]byte, *x509.Certificate, error) {
	block, _ := pem.Decode(certPEM)
	if block == nil || block.Type != "CERTIFICATE" {
		return nil, nil, fmt.Errorf("%s contains no certificate PEM", label)
	}
	cert, err := x509.ParseCertificate(block.Bytes)
	if err != nil {
		return nil, nil, fmt.Errorf("parsing %s: %w", label, err)
	}
	return certPEM, cert, nil
}

func parseCertificateRequest(csrPEM []byte) (*x509.CertificateRequest, error) {
	block, _ := pem.Decode(csrPEM)
	if block == nil || block.Type != "CERTIFICATE REQUEST" {
		return nil, fmt.Errorf("secondary CSR contains no certificate request PEM")
	}
	csr, err := x509.ParseCertificateRequest(block.Bytes)
	if err != nil {
		return nil, fmt.Errorf("parsing secondary CSR: %w", err)
	}
	return csr, nil
}

func parsePrivateKey(keyPEM []byte, label string) (any, error) {
	block, _ := pem.Decode(keyPEM)
	if block == nil {
		return nil, fmt.Errorf("%s contains no PEM data", label)
	}
	if key, err := x509.ParsePKCS8PrivateKey(block.Bytes); err == nil {
		return key, nil
	}
	if key, err := x509.ParsePKCS1PrivateKey(block.Bytes); err == nil {
		return key, nil
	}
	if key, err := x509.ParseECPrivateKey(block.Bytes); err == nil {
		return key, nil
	}
	return nil, fmt.Errorf("parsing %s: unsupported private key format", label)
}

func marshalPrivateKey(key any) ([]byte, error) {
	privDER, err := x509.MarshalPKCS8PrivateKey(key)
	if err != nil {
		return nil, fmt.Errorf("marshalling private key: %w", err)
	}
	return pem.EncodeToMemory(&pem.Block{Type: "PRIVATE KEY", Bytes: privDER}), nil
}

func randomSerial() (*big.Int, error) {
	serialLimit := new(big.Int).Lsh(big.NewInt(1), 128)
	serial, err := rand.Int(rand.Reader, serialLimit)
	if err != nil {
		return nil, fmt.Errorf("generating cert serial: %w", err)
	}
	return serial, nil
}
