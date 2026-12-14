package state

import (
	"context"
	"errors"
	"fmt"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// Operation is one write as its author states it: the mutations of whole
// entities, and the operation group that says which combination of
// mutations it is. The engine runs the pathway of the group, which holds
// every rule of the write: the rules of each entity, the laws of the state
// and the permissions of the author.
type Operation struct {
	Author    apigen.Author
	Group     apigen.OperationGroup
	Mutations []apigen.Mutation
}

// Receipt is what an operation wrote: the block that holds its event, the
// time of the operation, and each mutation as the log holds it, with the id
// a create was given, the version the write made and the metadata the
// entity now holds. A pathway that derives mutations states them in the
// order it applied them.
type Receipt struct {
	BlockSeq int64
	Time     time.Time
	Applied  []apigen.Applied
}

// ErrorKind is why a refusal was made.
type ErrorKind uint8

const (
	// KindInvalid is a rule of an entity or a law of the state.
	KindInvalid ErrorKind = iota + 1
	// KindDenied is a permission the author does not hold.
	KindDenied
	// KindStale is an entity that is not at the version before the one the
	// write states.
	KindStale
)

// Refusal is one reason an operation is refused. Index and Type name the
// mutation it is stated against, and Type is unspecified for a refusal that
// names no mutation. Entities is the entities the refusal names beside it.
type Refusal struct {
	Err      error
	Index    int
	Type     apigen.CoreEntityType
	Entities []apigen.EntityRef
}

// Kind is why the refusal was made.
func (r Refusal) Kind() ErrorKind {
	switch {
	case errors.Is(r.Err, ErrDenied):
		return KindDenied
	case errors.Is(r.Err, ErrVersion):
		return KindStale
	}
	return KindInvalid
}

// OperationError is the refusal of an operation: every reason the pathway
// found before it stopped. An operation that is refused has touched nothing.
type OperationError struct {
	Refusals []Refusal
	// Group and Mutations are the group of the operation and the number of
	// mutations it stated.
	Group     apigen.OperationGroup
	Mutations int
	// Complete says the refusals are every law of their level that the
	// operation breaks, and not the first the pathway found.
	Complete bool
}

// refusalClass is the class of a refusal, in the order a write answers: a
// write that is refused for reasons of several classes is answered with the
// first of them.
type refusalClass uint8

const (
	classMalformed refusalClass = iota + 1
	classAccess
	classStale
	classGroup
	classLaw
	classNone
)

func (r Refusal) class() refusalClass {
	var (
		law       *apigen.LawError
		group     *apigen.GroupError
		access    *apigen.AccessError
		malformed *apigen.MalformedError
	)
	switch {
	case errors.As(r.Err, &malformed):
		return classMalformed
	case errors.As(r.Err, &access):
		return classAccess
	case errors.Is(r.Err, ErrVersion):
		return classStale
	case errors.As(r.Err, &group):
		return classGroup
	case errors.As(r.Err, &law):
		return classLaw
	}
	return classNone
}

// Unclassed is the refusals that no rule gave a class.
func (e *OperationError) Unclassed() []Refusal {
	var out []Refusal
	for _, r := range e.Refusals {
		if r.class() == classNone {
			out = append(out, r)
		}
	}
	return out
}

// Rejection is the refusal as a write answers with it. It is of one class:
// the first class, in the order of the classes, that a refusal has, with
// every refusal of that class. A rejection of a rule of the group is of the
// first such rule. ok is false when no refusal has a class.
func (e *OperationError) Rejection() (rejection apigen.OperationError, ok bool) {
	class := classNone
	for _, r := range e.Refusals {
		class = min(class, r.class())
	}
	var (
		law       *apigen.LawError
		group     *apigen.GroupError
		access    *apigen.AccessError
		malformed *apigen.MalformedError
	)
	out := &rejection.Rejection.Value
	switch class {
	case classMalformed:
		m := &apigen.Malformed{}
		for _, r := range e.Refusals {
			if !errors.As(r.Err, &malformed) || m.Reason != 0 && malformed.Reason != m.Reason {
				continue
			}
			m.Reason = malformed.Reason
			if r.named() {
				m.At = append(m.At, apigen.MutationPaths{Mutation: uint32(r.Index), Paths: malformed.Paths})
			}
		}
		out.Malformed = m
	case classAccess:
		a := &apigen.AccessRejection{}
		for _, r := range e.Refusals {
			// An author that holds no permission at all is refused with
			// no item.
			if errors.As(r.Err, &access) && (r.named() || access.Verb != 0 || access.Kind != 0) {
				a.Items = append(a.Items, apigen.AccessRejectionItem{Mutation: uint32(r.Index), Paths: access.Paths, Verb: access.Verb, Kind: access.Kind})
			}
		}
		out.Access = a
	case classStale:
		st := &apigen.Stale{}
		for _, r := range e.Refusals {
			if r.class() == classStale && r.named() {
				st.Mutations = append(st.Mutations, uint32(r.Index))
			}
		}
		out.Stale = st
	case classGroup:
		g := &apigen.GroupRejection{Group: e.Group}
		for _, r := range e.Refusals {
			if r.class() != classGroup || !errors.As(r.Err, &group) || g.Rule != 0 && group.Rule != g.Rule {
				continue
			}
			g.Rule = group.Rule
			if r.named() {
				g.Mutations = append(g.Mutations, uint32(r.Index))
			}
			g.Entities = append(g.Entities, r.Entities...)
		}
		out.Group = g
	case classLaw:
		l := &apigen.LawViolations{Mutations: make([]apigen.MutationViolations, max(e.Mutations, 1)), Truncated: !e.Complete}
		for _, r := range e.Refusals {
			if errors.As(r.Err, &law) && r.Index < len(l.Mutations) {
				vs := &l.Mutations[r.Index].Violations
				*vs = append(*vs, apigen.Violation{Law: law.Law.Identity(), Paths: law.Paths})
			}
		}
		out.Laws = l
	default:
		return rejection, false
	}
	return rejection, true
}

// named reports whether the refusal is stated against a mutation.
func (r Refusal) named() bool { return r.Type != apigen.CoreEntityType_CORE_ENTITY_UNSPECIFIED }

func (e *OperationError) Error() string {
	first := e.Refusals[0]
	if first.Type == apigen.CoreEntityType_CORE_ENTITY_UNSPECIFIED {
		return first.Err.Error()
	}
	return fmt.Sprintf("mutation %d: %v", first.Index, first.Err)
}

// Unwrap is the error of each refusal, so errors.Is and errors.As find any
// of them.
func (e *OperationError) Unwrap() []error {
	out := make([]error, len(e.Refusals))
	for i := range e.Refusals {
		out[i] = e.Refusals[i].Err
	}
	return out
}

// refused is the refusal of an operation for one reason that names no
// mutation.
func refused(err error) *OperationError {
	return &OperationError{Refusals: []Refusal{{Err: err}}}
}

// asRefusal is err as the refusal of an operation. An error a pathway
// returned that is not one already names no mutation.
func asRefusal(err error, op Operation) error {
	var refusal *OperationError
	if !errors.As(err, &refusal) {
		refusal = refused(err)
	}
	refusal.Group, refusal.Mutations = op.Group, len(op.Mutations)
	return refusal
}

// ErrGroupUnknown refuses an operation that states no operation group the
// engine takes.
var ErrGroupUnknown = errors.New("the write states no operation group that the primary takes")

// pathway is the part of an operation that runs on the engine's goroutine,
// under the write lock. It validates and then applies, and returns what it
// applied. An error is the refusal of the operation, returned before the
// first touch.
type pathway func(ctx context.Context, q *pq.Queries, b *Block) ([]apigen.Applied, error)

// Pending is an operation the engine was handed. It resolves once the block
// that holds the operation is on disk, or at once when the operation is
// refused.
type Pending struct {
	done    chan struct{}
	receipt *Receipt
	err     error
}

func resolved(err error) *Pending {
	p := &Pending{done: make(chan struct{}), err: err}
	close(p.done)
	return p
}

// Wait waits for the operation and returns its receipt. The error of a
// refused operation is an *OperationError. Cancelling ctx ends the wait and
// not the operation.
func (p *Pending) Wait(ctx context.Context) (*Receipt, error) {
	select {
	case <-p.done:
		return p.receipt, p.err
	case <-ctx.Done():
		return nil, ctx.Err()
	}
}

// Submit hands an operation to the engine. What the mutations alone decide
// is checked here, on the goroutine of the caller, and an operation refused
// by it is returned resolved. Everything else runs in the engine, one
// operation at a time. Cancelling ctx before the engine takes the operation
// withdraws it.
func (s *Engine) Submit(ctx context.Context, op Operation) *Pending {
	var run pathway
	var err error
	switch op.Group {
	case apigen.OperationGroup_OPERATION_GROUP_ENTITY_WRITES:
		run, err = s.entityWrites(op)
	case apigen.OperationGroup_OPERATION_GROUP_DEPLOYMENT_MOVE:
		run, err = s.deploymentMove(op)
	case apigen.OperationGroup_OPERATION_GROUP_PLAIN_VALUE_MOVE, apigen.OperationGroup_OPERATION_GROUP_ASSET_MOVE:
		run, err = s.valueMove(op)
	case apigen.OperationGroup_OPERATION_GROUP_INSTANCE_STATUSES:
		run, err = s.instanceStatuses(op)
	case apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_FAILURE:
		run, err = s.acmeAttemptFailure(op)
	case apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_REPORT:
		run, err = s.acmeAttemptReport(op)
	case apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_CERTIFICATE:
		run, err = s.acmeAttemptCertificate(op)
	case apigen.OperationGroup_OPERATION_GROUP_NODE_ENROLLMENT_REQUEST:
		run, err = s.nodeEnrollmentRequest(op)
	case apigen.OperationGroup_OPERATION_GROUP_SECRET_VALUE:
		run, err = s.secretValue(op)
	case apigen.OperationGroup_OPERATION_GROUP_SECRET_PLACEMENT:
		run, err = s.secretPlacement(op)
	case apigen.OperationGroup_OPERATION_GROUP_SECRET_MOVE:
		run, err = s.valueMove(op)
	case apigen.OperationGroup_OPERATION_GROUP_VIEWED_UPDATES:
		run, err = s.viewedUpdates(op)
	case apigen.OperationGroup_OPERATION_GROUP_USER_APPROVAL:
		run, err = s.userApproval(op)
	case apigen.OperationGroup_OPERATION_GROUP_NODE_REPORT:
		run, err = s.nodeReport(op)
	case apigen.OperationGroup_OPERATION_GROUP_NODE_STATUS:
		run, err = s.nodeStatus(op)
	case apigen.OperationGroup_OPERATION_GROUP_INSTANCE_SESSION:
		run, err = s.instanceSession(op)
	case apigen.OperationGroup_OPERATION_GROUP_AGENT_SESSION_REQUEST:
		run, err = s.agentSessionRequest(op)
	default:
		err = refused(apigen.NotAnOperation(apigen.MalformedReason_MALFORMED_REASON_GROUP_UNKNOWN, ErrGroupUnknown))
	}
	if err != nil {
		return resolved(asRefusal(err, op))
	}
	p := &Pending{done: make(chan struct{})}
	var rejected error
	result := make(chan error, 1)
	item := queued{author: op.Author, result: result, op: func(q *pq.Queries, b *Block) {
		if s.trees.authorLocked(op.Author) {
			denial := apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_UNSPECIFIED, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_UNSPECIFIED, ErrAuthor)
			rejected = asRefusal(denial, op)
			return
		}
		b.Group(op.Group)
		applied, err := run(context.Background(), q, b)
		if err != nil {
			rejected = asRefusal(err, op)
			return
		}
		p.receipt = &Receipt{BlockSeq: b.Seq(), Time: b.Now(), Applied: applied}
	}}
	select {
	case s.ops <- item:
	case <-ctx.Done():
		return resolved(ctx.Err())
	}
	go func() {
		if err := <-result; err != nil {
			p.receipt, p.err = nil, err
		} else if rejected != nil {
			p.receipt, p.err = nil, rejected
		}
		close(p.done)
	}()
	return p
}
