package certu

import (
	"crypto"
	"crypto/x509"
	"encoding/pem"
	"testing"
	"time"
)

func TestSignSecondaryCertificateFromPublicKey(t *testing.T) {
	caCert, caKey, err := GenerateClusterCA("opendeploy-cluster")
	if err != nil {
		t.Fatal(err)
	}
	csrPEM, _, err := GenerateSecondaryCertificateRequest("machine-1")
	if err != nil {
		t.Fatal(err)
	}
	_, originalPEM, err := SignSecondaryCertificateRequestFromPEM(caCert, caKey, csrPEM, "machine-1")
	if err != nil {
		t.Fatal(err)
	}
	block, _ := pem.Decode(originalPEM)
	original, err := x509.ParseCertificate(block.Bytes)
	if err != nil {
		t.Fatal(err)
	}
	renewedPEM, notAfter, err := SignSecondaryCertificateFromPublicKey(caCert, caKey, "machine-1", original.PublicKey)
	if err != nil {
		t.Fatal(err)
	}
	if time.Until(notAfter) < 364*24*time.Hour {
		t.Fatalf("renewed cert expires too soon: %v", notAfter)
	}
	block, _ = pem.Decode(renewedPEM)
	renewed, err := x509.ParseCertificate(block.Bytes)
	if err != nil {
		t.Fatal(err)
	}
	if renewed.Subject.CommonName != "machine-1" {
		t.Fatalf("renewed cert CN = %q", renewed.Subject.CommonName)
	}
	if !renewed.PublicKey.(interface{ Equal(x crypto.PublicKey) bool }).Equal(original.PublicKey) {
		t.Fatal("renewed cert does not keep the original public key")
	}
	roots := x509.NewCertPool()
	roots.AppendCertsFromPEM(caCert)
	if _, err := renewed.Verify(x509.VerifyOptions{
		Roots:     roots,
		KeyUsages: []x509.ExtKeyUsage{x509.ExtKeyUsageClientAuth},
	}); err != nil {
		t.Fatalf("renewed cert does not verify for client auth: %v", err)
	}
}
