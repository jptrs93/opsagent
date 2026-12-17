package core

import (
	"bytes"
	"context"
	"net/http/httptest"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
)

type sessionCapture struct {
	calls []apigen.InstanceSession
}

func (c *sessionCapture) CreateSession(_ context.Context, s apigen.InstanceSession) (apigen.InstanceSessionGranted, error) {
	c.calls = append(c.calls, s)
	return apigen.InstanceSessionGranted{SessionID: 1, Tenant: bytes.Repeat([]byte{9}, 32)}, nil
}

func TestSessionSocketBindsTheWorkloadKeyToTheListeningInstance(t *testing.T) {
	capture := &sessionCapture{}
	sessions := newInstanceSessions(t.Context(), "", 7, capture)
	listener := &sessionListener{instanceID: 12, account: 8, tokens: sessionBurst, at: time.Now()}
	secret := bytes.Repeat([]byte{3}, 32)
	key := bytes.Repeat([]byte{4}, 32)
	request := func(public []byte) apigen.InstanceSessionReply {
		body := apigen.AppendBytesField(nil, secret, 1)
		if public != nil {
			body = apigen.AppendBytesField(body, public, 2)
		}
		return sessions.answer(listener, httptest.NewRequest("POST", "/", bytes.NewReader(body)))
	}
	if request(key[:31]).Result.Error == nil || len(capture.calls) != 0 {
		t.Fatal("accepted malformed signing key")
	}
	grant := request(key)
	expected := append([]byte{10, 40, 8, 1, 16, 224, 168, 1, 42, 32}, bytes.Repeat([]byte{9}, 32)...)
	if !bytes.Equal(grant.Encode(), expected) {
		t.Fatalf("unexpected session grant %x", grant.Encode())
	}
	s := capture.calls[0]
	if s.NodeID != 7 || s.InstanceID != 12 || s.ServiceAccountID != 8 || !bytes.Equal(s.SecretHash, secret) || !bytes.Equal(s.SigningPublicKey, key) {
		t.Fatal("wrong session forwarded to the worker")
	}
	if request(nil).Result.Session == nil || capture.calls[1].SigningPublicKey != nil {
		t.Fatal("bearer-only request acquired a signing key")
	}
}
