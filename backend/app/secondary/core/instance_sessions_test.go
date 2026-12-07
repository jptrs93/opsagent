package core

import (
	"bytes"
	"context"
	"errors"
	"io"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"sync"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/instancesession"
)

// fakeWrites answers the writes of the session listeners in place of the
// primary, and keeps each write it was stated.
type fakeWrites struct {
	mu      sync.Mutex
	stated  []*apigen.WriteRequest
	ids     []uint64
	refused *apigen.OperationError
	err     error
}

func (f *fakeWrites) Create(_ context.Context, write *apigen.WriteRequest) ([]uint64, *apigen.OperationError, error) {
	f.mu.Lock()
	defer f.mu.Unlock()
	f.stated = append(f.stated, write)
	return f.ids, f.refused, f.err
}

func (f *fakeWrites) count() int {
	f.mu.Lock()
	defer f.mu.Unlock()
	return len(f.stated)
}

func runsAs(instanceID uint64, account uint64) apigen.InstanceState {
	st := apigen.InstanceState{Instance: apigen.Instance{ID: instanceID}}
	if account != 0 {
		st.Config.Deployment.Spec.ServiceAccount = apigen.Some(account)
	}
	return st
}

// ask is the request of a container on the socket of an instance.
func ask(t *testing.T, root string, instanceID uint64, method, path string, body []byte) (int, *apigen.InstanceSessionReply) {
	t.Helper()
	sock := filepath.Join(instancesession.HostDir(root, instanceID), instancesession.SocketName)
	client := &http.Client{Transport: &http.Transport{DialContext: func(ctx context.Context, _, _ string) (net.Conn, error) {
		return (&net.Dialer{}).DialContext(ctx, "unix", sock)
	}}}
	req, err := http.NewRequest(method, "http://node"+path, bytes.NewReader(body))
	if err != nil {
		t.Fatal(err)
	}
	req.Header.Set("Content-Type", instancesession.ContentType)
	res, err := client.Do(req)
	if err != nil {
		t.Fatalf("asking on the socket of instance %d: %v", instanceID, err)
	}
	defer res.Body.Close()
	raw, err := io.ReadAll(res.Body)
	if err != nil {
		t.Fatal(err)
	}
	if res.StatusCode != http.StatusOK {
		return res.StatusCode, nil
	}
	reply, err := apigen.DecodeInstanceSessionReply(raw)
	if err != nil {
		t.Fatalf("the reply does not decode: %v", err)
	}
	return res.StatusCode, reply
}

func sessionRequest(secret string) []byte {
	return (&apigen.InstanceSessionRequest{SecretSha256: instancesession.SecretHash(secret)}).Encode()
}

func sessionsForTest(t *testing.T, writes stateWrites) (*instanceSessions, string) {
	t.Helper()
	root, err := os.MkdirTemp("/tmp", "odsess")
	if err != nil {
		t.Fatal(err)
	}
	s := newInstanceSessions(context.Background(), root, 3, writes)
	t.Cleanup(func() {
		s.Align(nil)
		os.RemoveAll(root)
	})
	return s, root
}

func TestTheCoreAnswersAContainerWithASessionThePrimaryMade(t *testing.T) {
	writes := &fakeWrites{ids: []uint64{77}}
	s, root := sessionsForTest(t, writes)
	s.setAPI(apigen.ApiEndpoint{Scheme: "https", Host: "primary.example.test", Port: 443, CaPem: "CA"})
	s.Align([]apigen.InstanceState{runsAs(41, 5), runsAs(42, 0)})
	if _, err := os.Stat(instancesession.HostDir(root, 42)); !os.IsNotExist(err) {
		t.Fatalf("an instance that runs as no account has a session directory: %v", err)
	}
	if info, err := os.Stat(instancesession.HostDir(root, 41)); err != nil || info.Mode().Perm() != 0o755 {
		t.Fatalf("the session directory of the instance: %v, %v", info, err)
	}

	status, reply := ask(t, root, 41, http.MethodPost, instancesession.RequestPath, sessionRequest("secret"))
	granted := reply.Result.Session
	if status != http.StatusOK || granted == nil {
		t.Fatalf("the reply = %d %+v, want a session", status, reply)
	}
	if granted.SessionID != 77 || granted.RenewAfterSeconds != uint32(instancesession.RenewAfter.Seconds()) ||
		granted.ApiOrigin != "https://primary.example.test:443" || granted.ApiCaPem != "CA" {
		t.Fatalf("the session granted = %+v", granted)
	}
	if writes.count() != 1 {
		t.Fatalf("the core stated %d writes, want one", writes.count())
	}
	w := writes.stated[0]
	if w.OperationGroupID != apigen.OperationGroup_OPERATION_GROUP_INSTANCE_SESSION || len(w.Mutations) != 1 {
		t.Fatalf("the write stated = group %v with %d mutations", w.OperationGroupID, len(w.Mutations))
	}
	m := &w.Mutations[0]
	stated := m.Entity().Value.InstanceSession
	if m.Kind() != apigen.MutationKind_MUTATION_KIND_CREATE || m.EntityID() != 0 || m.Header.Version != 1 || stated == nil {
		t.Fatalf("the mutation stated = %+v", m.Header)
	}
	if stated.ServiceAccountID != 5 || stated.InstanceID != 41 || stated.NodeID != 3 || !bytes.Equal(stated.SecretHash, instancesession.SecretHash("secret")) {
		t.Fatalf("the session stated = %+v", stated)
	}

	if status, _ := ask(t, root, 41, http.MethodGet, instancesession.RequestPath, nil); status == http.StatusOK {
		t.Fatal("a GET was answered as a request for a session")
	}
	if status, _ := ask(t, root, 41, http.MethodPost, "/v1/write", sessionRequest("secret")); status != http.StatusNotFound {
		t.Fatalf("another path = %d, want 404", status)
	}
	for name, body := range map[string][]byte{
		"a hash that is not 32 bytes": {0x0a, 0x03, 1, 2, 3},
		"a body that is no request":   bytes.Repeat([]byte{0xff}, 40),
		"a body over the limit":       bytes.Repeat([]byte{0}, sessionBodyLimit+1),
	} {
		_, reply := ask(t, root, 41, http.MethodPost, instancesession.RequestPath, body)
		if reply == nil || reply.Result.Error == nil || reply.Result.Error.Kind.Refused == nil {
			t.Errorf("%s: reply = %+v, want a refusal", name, reply)
		}
	}
	if writes.count() != 1 {
		t.Fatalf("a request that does not read was stated to the primary: %d writes", writes.count())
	}

	s.Align([]apigen.InstanceState{runsAs(42, 0)})
	if _, err := os.Stat(instancesession.HostDir(root, 41)); !os.IsNotExist(err) {
		t.Fatalf("the session directory of an instance the node no longer holds stays: %v", err)
	}
}

func TestTheCoreTellsAContainerToWaitOrThatItIsRefused(t *testing.T) {
	writes := &fakeWrites{err: errNoSession}
	s, root := sessionsForTest(t, writes)
	s.Align([]apigen.InstanceState{runsAs(41, 5)})
	post := func() *apigen.InstanceSessionError {
		t.Helper()
		_, reply := ask(t, root, 41, http.MethodPost, instancesession.RequestPath, sessionRequest("secret"))
		if reply == nil || reply.Result.Error == nil {
			t.Fatalf("reply = %+v, want an error", reply)
		}
		return reply.Result.Error
	}

	if e := post(); e.Kind.Temporary == nil || e.Kind.Temporary.RetryAfterSeconds != uint32(sessionRetry.Seconds()) {
		t.Fatalf("with no session with the primary: %+v, want a wait of %s", e, sessionRetry)
	}
	writes.err = nil
	writes.refused = &apigen.OperationError{Rejection: apigen.OperationRejection{Value: apigen.OperationRejectionValueOneof{
		Group: &apigen.GroupRejection{Rule: apigen.GroupRule_GROUP_RULE_INSTANCE_SESSION_ACCOUNT}}}}
	if e := post(); e.Kind.Refused == nil {
		t.Fatalf("a write the primary refused: %+v, want a refusal", e)
	}
	writes.refused, writes.err = nil, errors.New("the session with the primary ended")
	for writes.count() < sessionBurst {
		post()
	}
	// The burst of the instance is spent: the next request is not stated.
	e := post()
	if e.Kind.Temporary == nil || e.Kind.Temporary.RetryAfterSeconds == 0 || e.Kind.Temporary.RetryAfterSeconds > uint32(sessionRefill.Seconds()) {
		t.Fatalf("a request over the rate of the instance: %+v, want a wait within %s", e, sessionRefill)
	}
	if writes.count() != sessionBurst {
		t.Fatalf("the core stated %d writes, want the burst of %d", writes.count(), sessionBurst)
	}

	// Another instance has a rate of its own, and a listener that is made
	// again for another account starts with a full one.
	s.Align([]apigen.InstanceState{runsAs(41, 6), runsAs(43, 5)})
	writes.err, writes.ids = nil, []uint64{9}
	for _, instance := range []uint64{41, 43} {
		if _, reply := ask(t, root, instance, http.MethodPost, instancesession.RequestPath, sessionRequest("secret")); reply.Result.Session == nil {
			t.Fatalf("instance %d: reply = %+v, want a session", instance, reply)
		}
	}
	if got := writes.stated[len(writes.stated)-2].Mutations[0].Entity().Value.InstanceSession.ServiceAccountID; got != 6 {
		t.Fatalf("the account stated after the deployment names another = %d, want 6", got)
	}
}
