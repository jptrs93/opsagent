package deployrules

import (
	"crypto/tls"
	"crypto/x509"
	"time"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
)

// CheckCertificate reads value as the certificate an ingress route of
// hostname serves: a PEM certificate and its private key, which covers the
// hostname and has not expired at now. notAfter is the end of the validity
// of the certificate, when value holds one. No write makes this check. A
// client asks for it before a write, and a node makes it when it prepares an
// instance.
func CheckCertificate(value []byte, hostname string, now time.Time) (result apigen.CertificateCheckResult, notAfter time.Time) {
	pair, err := tls.X509KeyPair(value, value)
	if err != nil {
		return apigen.CertificateCheckResult_CERTIFICATE_CHECK_RESULT_NOT_A_CERTIFICATE_AND_KEY, time.Time{}
	}
	leaf, err := x509.ParseCertificate(pair.Certificate[0])
	if err != nil {
		return apigen.CertificateCheckResult_CERTIFICATE_CHECK_RESULT_NOT_A_CERTIFICATE_AND_KEY, time.Time{}
	}
	switch {
	case leaf.VerifyHostname(hostname) != nil:
		return apigen.CertificateCheckResult_CERTIFICATE_CHECK_RESULT_HOSTNAME_NOT_COVERED, leaf.NotAfter
	case now.After(leaf.NotAfter):
		return apigen.CertificateCheckResult_CERTIFICATE_CHECK_RESULT_EXPIRED, leaf.NotAfter
	}
	return apigen.CertificateCheckResult_CERTIFICATE_CHECK_RESULT_OK, leaf.NotAfter
}

// CertSecret is a secret that an ingress of a spec names as the certificate
// of a hostname.
type CertSecret struct {
	Ref      apigen.ValueRef
	Hostname string
}

// CertSecrets is the secrets the ingress of a spec in its normal form names
// as certificates.
func CertSecrets(spec *apigen.DeploymentSpec) []CertSecret {
	var out []CertSecret
	for i := range spec.Networking.Ingress {
		route := &spec.Networking.Ingress[i]
		https := route.Config.Value.Https
		if https == nil || !https.CertSource.Present || https.CertSource.Value.Value.Secret == nil {
			continue
		}
		out = append(out, CertSecret{Ref: https.CertSource.Value.Value.Secret.Secret.Ref(), Hostname: route.Hostname})
	}
	return out
}
