package webuihandler

import (
	"errors"
	"fmt"
	"os"
	"sort"
	"sync"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// unclassed is the refusals of the engine that the tests of this package
// provoked and that no rule gave a class.
var unclassed = struct {
	sync.Mutex
	seen map[string]struct{}
}{seen: map[string]struct{}{}}

// postWrite is a write as most tests state it: the frame of the receipt, or
// the refusal as the API error the other endpoints answer with, which holds
// the error of the rule. It records a refusal that has no class.
func (h *Handler) postWrite(ctx apigen.Context, req *apigen.WriteRequest) (*apigen.BlockFrame, error) {
	receipt, err := h.write(ctx, req)
	if err == nil {
		return h.writtenAll(ctx, receipt.Applied), nil
	}
	var refused *state.OperationError
	if errors.As(err, &refused) {
		unclassed.Lock()
		for _, r := range refused.Unclassed() {
			unclassed.seen[fmt.Sprintf("%v: %T: %v", r.Type, r.Err, r.Err)] = struct{}{}
		}
		unclassed.Unlock()
	}
	return nil, &refusedWrite{api: h.writeErr(err, req.OperationGroupID), refusal: err}
}

// refusedWrite is a refused write as a test reads it: the API error, and
// the refusal of the engine behind it.
type refusedWrite struct{ api, refusal error }

func (e *refusedWrite) Error() string   { return e.api.Error() }
func (e *refusedWrite) Unwrap() []error { return []error{e.api, e.refusal} }

// valueRefused reports whether a write was refused for its values alone: a
// value that is not of its type, or a value law.
func valueRefused(err error) bool {
	return errors.Is(err, state.ErrValue) || errors.Is(err, state.ErrShape)
}

// accessRefused reports whether a write was refused for a permission its
// author does not hold or an entity its author cannot see.
func accessRefused(err error) bool {
	var access *apigen.AccessError
	return errors.As(err, &access)
}

// lawRefused reports whether a write was refused for a law.
func lawRefused(err error) bool {
	var broken *apigen.LawError
	return errors.As(err, &broken)
}

// brokenLaw reports whether a write was refused for the law.
func brokenLaw(err error, l apigen.Law) bool {
	var refused *state.OperationError
	if !errors.As(err, &refused) {
		return false
	}
	for _, r := range refused.Refusals {
		var broken *apigen.LawError
		if errors.As(r.Err, &broken) && broken.Law == l {
			return true
		}
	}
	return false
}

// refusalOf is the refusal a write is answered with.
func refusalOf(t *testing.T, h *Handler, ctx apigen.Context, req *apigen.WriteRequest) apigen.OperationRejectionValueOneof {
	t.Helper()
	reply, err := h.PostV1Write(ctx, req)
	if err != nil {
		t.Fatalf("the write was answered with an error and not a reply: %v", err)
	}
	if reply.Result.Refused == nil {
		t.Fatalf("the write was made")
	}
	return reply.Result.Refused.Rejection.Value
}

func TestMain(m *testing.M) {
	code := m.Run()
	if len(unclassed.seen) > 0 {
		lines := make([]string, 0, len(unclassed.seen))
		for line := range unclassed.seen {
			lines = append(lines, line)
		}
		sort.Strings(lines)
		fmt.Fprintf(os.Stderr, "%d refusals of a write have no class:\n", len(lines))
		for _, line := range lines {
			fmt.Fprintln(os.Stderr, "  "+line)
		}
		if code == 0 {
			code = 1
		}
	}
	os.Exit(code)
}
