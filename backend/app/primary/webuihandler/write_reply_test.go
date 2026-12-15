package webuihandler

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strconv"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func TestAWriteAnswersAReceiptOrARefusal(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	admin, viewer := enforceCtx(1, false), enforceCtx(3, false)
	write := func(ctx apigen.Context, group apigen.OperationGroup, ms ...apigen.Mutation) apigen.OperationRejectionValueOneof {
		t.Helper()
		before := h.Store.Head().Block.BlockSeq
		reply, err := h.PostV1Write(ctx, &apigen.WriteRequest{OperationGroupID: group, Mutations: ms})
		if err != nil || reply.Result.Refused == nil {
			t.Fatalf("err %v, reply %+v, want a reply with a refusal", err, reply)
		}
		if after := h.Store.Head().Block.BlockSeq; after != before {
			t.Fatalf("a refused write moved the last block from %d to %d", before, after)
		}
		return reply.Result.Refused.Rejection.Value
	}
	createSpace := func(name string) apigen.Mutation {
		return writeMutationOf(pq.Create, spaceEntity, 0, 1, apigen.CoreEntityValueOneof{Space: &apigen.Space{Name: name}})
	}

	reply, err := h.PostV1Write(admin, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{createSpace("team")}})
	if err != nil || reply.Result.Receipt == nil || reply.Result.Refused != nil {
		t.Fatalf("err %v, reply %+v, want a reply with a receipt", err, reply)
	}

	if r := write(admin, 0, createSpace("other")); r.Malformed == nil || r.Malformed.Reason != apigen.MalformedReason_MALFORMED_REASON_GROUP_UNKNOWN {
		t.Fatalf("a write that states no group: %+v, want malformed for the group", r)
	}
	if r := write(admin, entityWrites); r.Malformed == nil || r.Malformed.Reason != apigen.MalformedReason_MALFORMED_REASON_NO_MUTATIONS {
		t.Fatalf("a write with no mutation: %+v, want malformed for no mutations", r)
	}
	if r := write(admin, entityWrites, createSpace(""), createSpace(" padded")); r.Laws == nil || r.Laws.Truncated || len(r.Laws.Mutations) != 2 ||
		len(r.Laws.Mutations[0].Violations) != 1 || r.Laws.Mutations[0].Violations[0].Law.Law() != apigen.LawLabelNotEmpty ||
		len(r.Laws.Mutations[1].Violations) != 1 || r.Laws.Mutations[1].Violations[0].Law.Law() != apigen.LawLabelTrimmed {
		t.Fatalf("two creates that each break a value law: %+v, want every violation, by mutation", r)
	}
	if r := write(viewer, entityWrites, createSpace("mine")); r.Access == nil || len(r.Access.Items) != 1 || r.Access.Items[0].Verb != apigen.AuthzVerb_AUTHZ_VERB_MANAGE {
		t.Fatalf("a create by a user who may not create a space: %+v, want an access rejection", r)
	}
	rename := func(version uint32, name string) apigen.Mutation {
		return writeMutationOf(pq.Update, spaceEntity, staging.ID, version, apigen.CoreEntityValueOneof{Space: &apigen.Space{ID: staging.ID, Name: name}})
	}
	if r := write(admin, entityWrites, rename(9, "stage")); r.Stale == nil || len(r.Stale.Mutations) != 1 {
		t.Fatalf("an update at a version the space is not at: %+v, want stale", r)
	}
	if r := write(admin, entityWrites, rename(2, staging.Name)); r.Group == nil || r.Group.Rule != apigen.GroupRule_GROUP_RULE_UNCHANGED || r.Group.Group != entityWrites {
		t.Fatalf("an update that changes nothing: %+v, want the rule of the group", r)
	}
	if r := write(admin, entityWrites, rename(2, "team")); r.Laws == nil || !r.Laws.Truncated || r.Laws.Mutations[0].Violations[0].Law.Law() != apigen.LawSpaceSpaceName {
		t.Fatalf("a rename to a name that is taken: %+v, want the law of the name", r)
	}
}

// The instructions of an agent state the write over JSON, so the status and
// the names of the reply are checked through the mux here. The mux runs no
// generated validation on a write: a write that states no group reaches the
// engine and is answered with a refusal.
func TestAWriteThroughTheMuxAnswers200WithAReceiptOrARefusal(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	mux := apigen.CreateApiServerMux(h, &apigen.MuxConfig{
		MaxRequestBodySize: 1 << 20,
		VerifyAuth: func(ctx context.Context, _ http.ResponseWriter, r *http.Request, _ apigen.AccessPolicy) (apigen.Context, error) {
			id, err := strconv.ParseUint(r.Header.Get("X-Test-User"), 10, 64)
			return apigen.Context{Ctx: ctx, User: &apigen.User{ID: id}}, err
		},
	})
	postJSON := func(user uint64, body string) map[string]any {
		t.Helper()
		req := httptest.NewRequest("POST", "/v1/write", strings.NewReader(body))
		req.Header.Set("Content-Type", "application/json")
		req.Header.Set("Accept", "application/json")
		req.Header.Set("X-Test-User", strconv.FormatUint(user, 10))
		rec := httptest.NewRecorder()
		mux.ServeHTTP(rec, req)
		if rec.Code != http.StatusOK {
			t.Fatalf("status %d, want 200 (body %s)", rec.Code, rec.Body.String())
		}
		var out map[string]any
		if err := json.Unmarshal(rec.Body.Bytes(), &out); err != nil {
			t.Fatalf("the reply is not JSON: %v", err)
		}
		return out
	}
	at := func(v any, keys ...string) any {
		for _, k := range keys {
			m, _ := v.(map[string]any)
			v = m[k]
		}
		return v
	}
	create := `{"operation_group_id": 1, "mutations": [{
		"header": {"entity_type": 8, "kind": 1, "entity_id": 0, "version": 1},
		"body": {"payload": {"value": {"space": {"id": 0, "name": %q}}}}}]}`

	made := postJSON(1, fmt.Sprintf(create, "team"))
	if at(made, "result", "receipt", "core") == nil || at(made, "result", "refused") != nil {
		t.Fatalf("a create over JSON: %v, want result.receipt", made)
	}
	denied := postJSON(3, fmt.Sprintf(create, "mine"))
	if at(denied, "result", "refused", "rejection", "value", "access", "items") == nil {
		t.Fatalf("a create by a user who may not create a space: %v, want result.refused.rejection.value.access", denied)
	}
	broken := postJSON(1, fmt.Sprintf(create, " padded"))
	law := at(at(at(broken, "result", "refused", "rejection", "value", "laws", "mutations").([]any)[0], "violations").([]any)[0], "law")
	if at(law, "level") != float64(1) || at(law, "owner_n") == nil {
		t.Fatalf("a create that breaks a value law: %v, want the identity of the law as numbers", broken)
	}
	noGroup := postJSON(1, strings.Replace(fmt.Sprintf(create, "other"), `"operation_group_id": 1`, `"operation_group_id": 0`, 1))
	if at(noGroup, "result", "refused", "rejection", "value", "malformed", "reason") != float64(apigen.MalformedReason_MALFORMED_REASON_GROUP_UNKNOWN) {
		t.Fatalf("a write that states no group: %v, want a malformed refusal from the engine", noGroup)
	}
}
