package core

import (
	"bytes"
	"context"
	"encoding/json"
	"net/http/httptest"
	"os"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
)

type sessionCapture struct {
	calls    []apigen.InstanceSession
	grantFor *apigen.ServiceAccountRef
}

func (c *sessionCapture) CreateSession(_ context.Context, s apigen.InstanceSession) (apigen.InstanceSessionGranted, error) {
	c.calls = append(c.calls, s)
	account := s.ServiceAccount
	if c.grantFor != nil {
		account = *c.grantFor
	}
	return apigen.InstanceSessionGranted{SessionID: 1, ServiceAccount: account, Tenant: bytes.Repeat([]byte{9}, 32)}, nil
}

func TestSessionSocketBindsTheWorkloadKeyToTheListeningInstance(t *testing.T) {
	capture := &sessionCapture{}
	sessions := newInstanceSessions(t.Context(), "", 7, capture)
	listener := &sessionListener{instanceID: 11, account: apigen.ServiceAccountRef{Kind: "space", ID: 4}, tokens: sessionBurst, at: time.Now()}
	secret := bytes.Repeat([]byte{5}, 32)
	key := bytes.Repeat([]byte{6}, 32)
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
	expected := append([]byte{10, 46, 8, 1, 16, 224, 168, 1, 42, 32}, bytes.Repeat([]byte{9}, 32)...)
	expected = append(expected, 50, 4, 10, 2, 8, 4)
	if !bytes.Equal(grant.Encode(), expected) {
		t.Fatalf("unexpected session grant %x", grant.Encode())
	}
	s := capture.calls[0]
	// The Rust worker reads this same fixture and signs the instance write.
	fixture, err := os.ReadFile("testdata/instance_session.json")
	if err != nil {
		t.Fatal(err)
	}
	forwarded, err := json.Marshal(s)
	if err != nil || !bytes.Equal(forwarded, bytes.TrimSpace(fixture)) {
		t.Fatalf("wrong session forwarded to the worker: %s, %v", forwarded, err)
	}
	listener.account.Kind = "cluster"
	grant = request(key)
	expected[len(expected)-2] = 16
	if !bytes.Equal(grant.Encode(), expected) || capture.calls[1].ServiceAccount != listener.account {
		t.Fatal("lost cluster account kind for the same numeric ID")
	}
	capture.grantFor = &s.ServiceAccount
	if request(key).Result.Session != nil {
		t.Fatal("accepted a space-account grant on the cluster-account listener")
	}
	if request(nil).Result.Error == nil || len(capture.calls) != 3 {
		t.Fatal("forwarded a request without a signing key")
	}
}

func TestSessionListenerIdentityIncludesAccountKind(t *testing.T) {
	// Relative paths keep the socket name within the Unix address limit.
	t.Chdir(t.TempDir())
	sessions := newInstanceSessions(t.Context(), ".", 7, &sessionCapture{})
	defer sessions.Align(nil)
	var item apigen.InstanceState
	item.Instance.ID = 11
	account := apigen.ServiceAccountRef{Kind: "space", ID: 4}
	item.Config.Deployment.Spec.ServiceAccount = apigen.Some(account)
	sessions.Align([]apigen.InstanceState{item})
	local := sessions.held[11]
	if local == nil || local.account != account {
		t.Fatal("missing space account listener")
	}
	sessions.Align([]apigen.InstanceState{item})
	if sessions.held[11] != local {
		t.Fatal("unchanged assignment reset the listener")
	}
	account.Kind = "cluster"
	item.Config.Deployment.Spec.ServiceAccount = apigen.Some(account)
	sessions.Align([]apigen.InstanceState{item})
	if next := sessions.held[11]; next == nil || next == local || next.account != account {
		t.Fatal("retained the space account listener across a change of account kind")
	}
}
