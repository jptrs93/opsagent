package enrollment

import (
	"bytes"
	"strings"
	"testing"
)

const testFingerprint = "sha256:00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff"

func TestInviteLinkRoundTrip(t *testing.T) {
	for _, base := range []string{"https://deploy.example.com", "https://deploy.example.com/", "http://10.0.0.1:8080", "https://[2001:db8::1]:8443"} {
		link := FormatInviteLink(base, "n_12.c2VjcmV0", testFingerprint)
		got, err := ParseInviteLink(link)
		if err != nil {
			t.Fatalf("ParseInviteLink(%q): %v", link, err)
		}
		if got.BaseURL != strings.TrimSuffix(base, "/") || got.Token != "n_12.c2VjcmV0" || got.InviteID != 12 {
			t.Fatalf("ParseInviteLink(%q) = %+v", link, got)
		}
		if len(got.CAFingerprint) != 32 || !bytes.Equal(got.CAFingerprint[:4], []byte{0x00, 0x11, 0x22, 0x33}) {
			t.Fatalf("fingerprint of %q = %x", link, got.CAFingerprint)
		}
	}
}

func TestParseInviteLinkTakesSurroundingSpaceAndATrailingSlash(t *testing.T) {
	got, err := ParseInviteLink("  https://deploy.example.com/node-invite/n_3.abc/?ca=" + testFingerprint + "\n")
	if err != nil || got.InviteID != 3 || got.Token != "n_3.abc" {
		t.Fatalf("ParseInviteLink = %+v, %v", got, err)
	}
}

func TestParseInviteLinkRefusesWhatIsNoInviteLink(t *testing.T) {
	for name, link := range map[string]string{
		"no scheme":                  "deploy.example.com/node-invite/n_3.abc?ca=" + testFingerprint,
		"another scheme":             "ftp://deploy.example.com/node-invite/n_3.abc?ca=" + testFingerprint,
		"no host":                    "https:///node-invite/n_3.abc?ca=" + testFingerprint,
		"the path of a user invite":  "https://deploy.example.com/invite/n_3.abc?ca=" + testFingerprint,
		"no token":                   "https://deploy.example.com/node-invite/?ca=" + testFingerprint,
		"the token of a user invite": "https://deploy.example.com/node-invite/i_3.abc?ca=" + testFingerprint,
		"a token with no secret":     "https://deploy.example.com/node-invite/n_3.?ca=" + testFingerprint,
		"a token with no id":         "https://deploy.example.com/node-invite/n_.abc?ca=" + testFingerprint,
		"a token with the id 0":      "https://deploy.example.com/node-invite/n_0.abc?ca=" + testFingerprint,
		"a token with no separator":  "https://deploy.example.com/node-invite/n_3abc?ca=" + testFingerprint,
		"no fingerprint":             "https://deploy.example.com/node-invite/n_3.abc",
		"a short fingerprint":        "https://deploy.example.com/node-invite/n_3.abc?ca=sha256:0011",
		"a fingerprint of no kind":   "https://deploy.example.com/node-invite/n_3.abc?ca=" + strings.TrimPrefix(testFingerprint, "sha256:") + "zz",
	} {
		if got, err := ParseInviteLink(link); err == nil {
			t.Fatalf("%s: ParseInviteLink(%q) = %+v, want an error", name, link, got)
		}
	}
}
