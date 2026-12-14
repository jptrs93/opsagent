package core

import (
	"context"
	"errors"
	"fmt"
	"io"
	"log/slog"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"strconv"
	"sync"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/instancesession"
)

const (
	// A container asks for a session in a burst of sessionBurst requests,
	// and for one more every sessionRefill after.
	sessionBurst  = 4
	sessionRefill = time.Minute
	// sessionRetry is how long a container is told to wait when the node
	// has no session with the primary.
	sessionRetry        = 5 * time.Second
	sessionWriteTimeout = 20 * time.Second
	sessionReadTimeout  = 5 * time.Second
	sessionBodyLimit    = 1 << 10
	sessionConnections  = 8
)

// stateWrites states a write of the node and waits for its answer: the ids
// of the entities of a write that was made, or its refusal.
type stateWrites interface {
	Create(ctx context.Context, write *apigen.WriteRequest) ([]uint64, *apigen.OperationError, error)
}

// instanceSessions answers the containers of the instances that run as a
// service account: a listener for each such instance, on a Unix socket in a
// directory of the instance that the container mounts read-only. A request
// is given a session by a write of the node to the primary, so the core
// holds no token and nothing between two requests but the rate of each
// instance.
type instanceSessions struct {
	ctx    context.Context
	dir    string
	nodeID uint64
	writes stateWrites

	mu   sync.Mutex
	held map[uint64]*sessionListener
	api  *apigen.ApiEndpoint
}

type sessionListener struct {
	instanceID uint64
	account    uint64
	server     *http.Server

	mu     sync.Mutex
	tokens float64
	at     time.Time
	open   int
}

func newInstanceSessions(ctx context.Context, dir string, nodeID uint64, writes stateWrites) *instanceSessions {
	return &instanceSessions{ctx: ctx, dir: dir, nodeID: nodeID, writes: writes, held: map[uint64]*sessionListener{}}
}

// SessionSockets exposes the workload Unix listeners to the separate
// reconciler. The Rust parent handles the authenticated member write.
func SessionSockets(ctx context.Context, dir string, nodeID uint64, writes stateWrites) func(apigen.ApiEndpoint, []apigen.InstanceState) {
	s := newInstanceSessions(ctx, dir, nodeID, writes)
	return func(api apigen.ApiEndpoint, items []apigen.InstanceState) {
		s.setAPI(api)
		s.Align(items)
	}
}

func (s *instanceSessions) setAPI(api apigen.ApiEndpoint) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.api = &api
}

// origin is the origin of the API of the primary and the CA of its
// certificate, as the primary stated them at the head of the session.
func (s *instanceSessions) origin() (origin, ca string) {
	s.mu.Lock()
	api := s.api
	s.mu.Unlock()
	if api == nil {
		return "", ""
	}
	return api.Scheme + "://" + net.JoinHostPort(api.Host, strconv.FormatUint(uint64(api.Port), 10)), api.CaPem
}

// Align makes the listeners those of the instances given: one for each
// instance whose deployment runs as a service account. The directory of an
// instance exists when Align returns, so the container that mounts it can
// be created.
func (s *instanceSessions) Align(items []apigen.InstanceState) {
	s.mu.Lock()
	defer s.mu.Unlock()
	wanted := map[uint64]uint64{}
	for i := range items {
		if account := items[i].Config.Deployment.Spec.ServiceAccount; account.Present {
			wanted[items[i].Instance.ID] = account.Value
		}
	}
	for id, l := range s.held {
		if account, ok := wanted[id]; ok && account == l.account {
			delete(wanted, id)
			continue
		}
		l.server.Close()
		delete(s.held, id)
		if _, ok := wanted[id]; !ok {
			if err := os.RemoveAll(instancesession.HostDir(s.dir, id)); err != nil {
				slog.WarnContext(s.ctx, fmt.Sprintf("removing the session directory of instance %d failed", id), "err", err)
			}
		}
	}
	for id, account := range wanted {
		l, err := s.listen(id, account)
		if err != nil {
			slog.ErrorContext(s.ctx, fmt.Sprintf("listening for the session requests of instance %d failed", id), "err", err)
			continue
		}
		s.held[id] = l
	}
}

func (s *instanceSessions) listen(instanceID, account uint64) (*sessionListener, error) {
	dir := instancesession.HostDir(s.dir, instanceID)
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return nil, err
	}
	if err := os.Chmod(dir, 0o755); err != nil {
		return nil, err
	}
	path := filepath.Join(dir, instancesession.SocketName)
	if err := os.Remove(path); err != nil && !os.IsNotExist(err) {
		return nil, err
	}
	ln, err := net.Listen("unix", path)
	if err != nil {
		return nil, err
	}
	if err := os.Chmod(path, 0o666); err != nil {
		ln.Close()
		return nil, err
	}
	l := &sessionListener{instanceID: instanceID, account: account, tokens: sessionBurst, at: time.Now()}
	mux := http.NewServeMux()
	mux.HandleFunc("POST "+instancesession.RequestPath, func(w http.ResponseWriter, r *http.Request) {
		reply := s.answer(l, r)
		w.Header().Set("Content-Type", instancesession.ContentType)
		_, _ = w.Write(reply.Encode())
	})
	l.server = &http.Server{Handler: mux, ReadTimeout: sessionReadTimeout, ReadHeaderTimeout: sessionReadTimeout,
		WriteTimeout: sessionWriteTimeout + sessionReadTimeout, MaxHeaderBytes: 4 << 10}
	l.server.SetKeepAlivesEnabled(false)
	go func() {
		if err := l.server.Serve(ln); err != nil && !errors.Is(err, http.ErrServerClosed) {
			slog.ErrorContext(s.ctx, fmt.Sprintf("the session listener of instance %d ended", instanceID), "err", err)
		}
	}()
	return l, nil
}

// take takes one request of the rate of the instance, or reports how long
// the container waits for the next.
func (l *sessionListener) take(now time.Time) (time.Duration, bool) {
	l.mu.Lock()
	defer l.mu.Unlock()
	l.tokens = min(sessionBurst, l.tokens+now.Sub(l.at).Seconds()/sessionRefill.Seconds())
	l.at = now
	if l.tokens < 1 || l.open >= sessionConnections {
		return time.Duration((1 - min(1, l.tokens)) * float64(sessionRefill)), false
	}
	l.tokens--
	l.open++
	return 0, true
}

func (l *sessionListener) done() {
	l.mu.Lock()
	defer l.mu.Unlock()
	l.open--
}

func sessionTemporary(wait time.Duration, message string) apigen.InstanceSessionReply {
	seconds := uint32(max(1, (wait+time.Second-1)/time.Second))
	return apigen.InstanceSessionReply{Result: apigen.InstanceSessionReplyResultOneof{Error: &apigen.InstanceSessionError{
		Kind:    apigen.InstanceSessionErrorKindOneof{Temporary: &apigen.InstanceSessionTemporary{RetryAfterSeconds: seconds}},
		Message: message,
	}}}
}

func sessionRefused(message string) apigen.InstanceSessionReply {
	return apigen.InstanceSessionReply{Result: apigen.InstanceSessionReplyResultOneof{Error: &apigen.InstanceSessionError{
		Kind:    apigen.InstanceSessionErrorKindOneof{Refused: &apigen.InstanceSessionRefused{}},
		Message: message,
	}}}
}

// answer gives the request of a container its reply: a session the primary
// made, a refusal the primary stated, or a wait when the instance asks too
// often or the node cannot ask the primary now.
func (s *instanceSessions) answer(l *sessionListener, r *http.Request) apigen.InstanceSessionReply {
	body, err := io.ReadAll(http.MaxBytesReader(nil, r.Body, sessionBodyLimit))
	if err != nil {
		return sessionRefused("the request does not read")
	}
	req, err := apigen.DecodeInstanceSessionRequest(body)
	if err != nil || len(req.SecretSha256) != 32 {
		return sessionRefused("the request states no SHA-256 of a secret")
	}
	wait, ok := l.take(time.Now())
	if !ok {
		return sessionTemporary(wait, "the instance asks for sessions too often")
	}
	defer l.done()
	ctx, cancel := context.WithTimeout(r.Context(), sessionWriteTimeout)
	defer cancel()
	session := apigen.InstanceSession{ServiceAccountID: l.account, InstanceID: l.instanceID, NodeID: s.nodeID, SecretHash: req.SecretSha256}
	m := apigen.CreateMutationOf(apigen.CoreEntityType_CORE_ENTITY_INSTANCE_SESSION, 0, apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{InstanceSession: &session}})
	m.Header.Version = 1
	ids, refused, err := s.writes.Create(ctx, &apigen.WriteRequest{OperationGroupID: apigen.OperationGroup_OPERATION_GROUP_INSTANCE_SESSION, Mutations: []apigen.Mutation{m}})
	switch {
	case err != nil:
		return sessionTemporary(sessionRetry, "the node cannot ask the primary now: "+err.Error())
	case refused != nil:
		slog.WarnContext(s.ctx, fmt.Sprintf("the primary refused a session of service account %d for instance %d: %+v", l.account, l.instanceID, refused.Rejection.Value))
		return sessionRefused("the primary refused a session for this instance")
	case len(ids) != 1:
		return sessionTemporary(sessionRetry, "the primary answered with no session")
	}
	origin, ca := s.origin()
	return apigen.InstanceSessionReply{Result: apigen.InstanceSessionReplyResultOneof{Session: &apigen.InstanceSessionGranted{
		SessionID: ids[0], RenewAfterSeconds: uint32(instancesession.RenewAfter / time.Second), ApiOrigin: origin, ApiCaPem: ca,
	}}}
}
