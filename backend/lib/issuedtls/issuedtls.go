package issuedtls

import (
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const Validity = 10 * 365 * 24 * time.Hour

// Value is the certificate the primary issued to a deployment, with its key
// and the CA that signed it.
type Value struct {
	CertPEM   []byte    `json:"cert_pem"`
	KeyPEM    []byte    `json:"key_pem"`
	CACertPEM []byte    `json:"ca_cert_pem"`
	IssuedAt  time.Time `json:"issued_at"`
	NotAfter  time.Time `json:"not_after"`
	Version   uint32    `json:"version"`
}

func ValueFromResponse(res *apigen.ClusterIssuedTLSResponse) *Value {
	return &Value{
		CertPEM:   res.CertPem,
		KeyPEM:    res.KeyPem,
		CACertPEM: res.CaCertPem,
		IssuedAt:  time.UnixMilli(res.IssuedAt),
		NotAfter:  time.UnixMilli(res.NotAfter),
	}
}
