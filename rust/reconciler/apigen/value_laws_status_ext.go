package apigen

import "strings"

const (
	MaxMissingAccounts = 256
	MaxHostAddresses   = 256
	MaxDevices         = 64

	maxSoftwareVersion = 64
	maxDeviceModel     = 64
	maxDeviceID        = 64
	maxImageReference  = 512
	maxAcmeToken       = 256
	acmeThumbprint     = 43
)

func alphanumeric(c byte) bool {
	return c >= 'a' && c <= 'z' || c >= 'A' && c <= 'Z' || c >= '0' && c <= '9'
}

func formed(s string, max int, rest string) bool {
	if s == "" || len(s) > max || !alphanumeric(s[0]) {
		return false
	}
	for i := 1; i < len(s); i++ {
		if !alphanumeric(s[i]) && strings.IndexByte(rest, s[i]) < 0 {
			return false
		}
	}
	return true
}

const softwareVersionMarks = "+._:~-"

func IsSoftwareVersion(s string) bool { return formed(s, maxSoftwareVersion, softwareVersionMarks) }

func IsDeviceID(s string) bool { return formed(s, maxDeviceID, "_.:-") }

func IsImageReference(s string) bool { return formed(s, maxImageReference, "_./:@+-") }

func IsDeviceModel(s string) bool {
	if s == "" || len(s) > maxDeviceModel || s[0] == ' ' || s[len(s)-1] == ' ' {
		return false
	}
	for i := 0; i < len(s); i++ {
		if s[i] < ' ' || s[i] > '~' {
			return false
		}
	}
	return true
}

func base64URL(s string) bool {
	for i := 0; i < len(s); i++ {
		if !alphanumeric(s[i]) && s[i] != '_' && s[i] != '-' {
			return false
		}
	}
	return true
}

func IsAcmeToken(s string) bool {
	return s != "" && len(s) <= maxAcmeToken && base64URL(s)
}

func IsAcmeKeyAuthorization(s string) bool {
	token, thumbprint, ok := strings.Cut(s, ".")
	return ok && IsAcmeToken(token) && len(thumbprint) == acmeThumbprint && base64URL(thumbprint)
}

func NormalSoftwareVersion(raw string) string {
	var b strings.Builder
	for i := 0; i < len(raw) && b.Len() < maxSoftwareVersion; i++ {
		c := raw[i]
		if alphanumeric(c) || b.Len() > 0 && strings.IndexByte(softwareVersionMarks, c) >= 0 {
			b.WriteByte(c)
		}
	}
	return b.String()
}

func NormalDeviceModel(raw string) string {
	var b strings.Builder
	for i := 0; i < len(raw); i++ {
		if raw[i] >= ' ' && raw[i] <= '~' {
			b.WriteByte(raw[i])
		}
	}
	model := strings.Trim(b.String(), " ")
	if len(model) > maxDeviceModel {
		model = strings.TrimRight(model[:maxDeviceModel], " ")
	}
	return model
}

func First[T any](list []T, max int) []T {
	if len(list) > max {
		return list[:max]
	}
	return list
}
