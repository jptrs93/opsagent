package enrollment

import (
	"fmt"
	"net/url"
	"path"
	"strconv"
	"strings"

	"github.com/jptrs93/opsagent/backend/util/certu"
)

const (
	// InviteLinkPath is the path element before the token in an invite link.
	InviteLinkPath = "node-invite"
	// InviteTokenKind starts the token of a node invite.
	InviteTokenKind = "n_"
)

// InviteLink is a node invite link in its parts. The link is
// <web origin>/node-invite/<token>?ca=sha256:<hex>.
type InviteLink struct {
	// BaseURL is the web listener of the primary.
	BaseURL string
	Token   string
	// InviteID is the id of the invite, which the token holds.
	InviteID uint64
	// CAFingerprint is the SHA-256 of the public key of the cluster CA.
	CAFingerprint []byte
}

// FormatInviteLink is the link of a node invite.
func FormatInviteLink(baseURL, token, caFingerprint string) string {
	return strings.TrimSuffix(baseURL, "/") + "/" + InviteLinkPath + "/" + token + "?ca=" + caFingerprint
}

func ParseInviteLink(link string) (InviteLink, error) {
	u, err := url.Parse(strings.TrimSpace(link))
	if err != nil {
		return InviteLink{}, fmt.Errorf("the node invite link is not a URL: %w", err)
	}
	if (u.Scheme != "https" && u.Scheme != "http") || u.Host == "" {
		return InviteLink{}, fmt.Errorf("the node invite link must start with https:// or http:// and name a host")
	}
	dir, token := path.Split(strings.TrimSuffix(u.Path, "/"))
	if path.Base(dir) != InviteLinkPath {
		return InviteLink{}, fmt.Errorf("the node invite link has no /%s/<token> path", InviteLinkPath)
	}
	idText, secret, ok := strings.Cut(strings.TrimPrefix(token, InviteTokenKind), ".")
	id, err := strconv.ParseUint(idText, 10, 64)
	if !strings.HasPrefix(token, InviteTokenKind) || !ok || secret == "" || err != nil || id == 0 {
		return InviteLink{}, fmt.Errorf("the node invite link holds no node invite token")
	}
	fingerprint, err := certu.ParseSHA256Fingerprint(u.Query().Get("ca"))
	if err != nil {
		return InviteLink{}, fmt.Errorf("the node invite link holds no fingerprint of the cluster CA (ca=sha256:<hex>): %w", err)
	}
	return InviteLink{BaseURL: u.Scheme + "://" + u.Host, Token: token, InviteID: id, CAFingerprint: fingerprint}, nil
}
