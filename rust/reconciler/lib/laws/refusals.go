package laws

// InternalSecretPrefix is reserved in the system space for the secrets the
// primary writes.
const InternalSecretPrefix = "internal."

// AcmeCertificateSecretName names the internal secret that holds the
// certificate of a hostname and the key of its leaf.
func AcmeCertificateSecretName(hostname string) string {
	return InternalSecretPrefix + "acme.cert." + hostname
}
