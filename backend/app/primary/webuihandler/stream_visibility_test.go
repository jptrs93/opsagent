package webuihandler

import (
	"fmt"
	"sync"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

type spaceEntities struct {
	deployment, instance, secret, plainValue, asset uint64
}

func (e spaceEntities) byType() map[apigen.CoreEntityType]uint64 {
	return map[apigen.CoreEntityType]uint64{
		apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:  e.deployment,
		apigen.CoreEntityType_CORE_ENTITY_INSTANCE:    e.instance,
		apigen.CoreEntityType_CORE_ENTITY_SECRET:      e.secret,
		apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE: e.plainValue,
		apigen.CoreEntityType_CORE_ENTITY_ASSET:       e.asset,
	}
}

func seedSpaceEntities(t *testing.T, h *Handler, spaceID uint64, tag string) spaceEntities {
	t.Helper()
	admin := enforceCtx(1, false)
	node := ensureTestNode(h.Store, "node-"+tag, "node-"+tag)
	dep := createTestDeployment(h.Store, "node-"+tag, spaceID, "dep-"+tag, ptr(remoteDeploymentSpec("nginx", hostNetworking())))
	inst := statetest.CreateInstance(h.Store, dep.Deployment.ID, dep.Meta.Version, node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	secret, err := h.Secrets.Create("secret-"+tag, []byte("s"), 1, spaceID, 0)
	if err != nil {
		t.Fatalf("create secret: %v", err)
	}
	plainValue, err := values.CreatePlainValue(h.Store, "config-"+tag, spaceID, 0, 1, "c")
	if err != nil {
		t.Fatalf("create config: %v", err)
	}
	asset, err := createTestAsset(h, admin, "asset-"+tag, spaceID, 0, []byte("blob-"+tag))
	if err != nil {
		t.Fatalf("create asset: %v", err)
	}
	return spaceEntities{dep.Deployment.ID, inst.ID, secret.SecretID, plainValue.PlainValueID, asset.AssetID}
}

func assertFoldHasOnly(t *testing.T, fold map[apigen.CoreEntityType]map[uint64]*apigen.CoreEntity, present, absent spaceEntities) {
	t.Helper()
	for typ, id := range present.byType() {
		if fold[typ][id] == nil {
			t.Fatalf("%v %d missing from the bootstrap: %v", typ, id, fold[typ])
		}
	}
	for typ, id := range absent.byType() {
		if fold[typ][id] != nil {
			t.Fatalf("%v %d from the hidden space leaked into the bootstrap", typ, id)
		}
	}
}

func TestSpaceScopedStreamSeesOnlyItsSpace(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	h.Assets = testAssetStore(t, h)
	visible := seedSpaceEntities(t, h, nodes.DefaultSpaceID, "default")
	hidden := seedSpaceEntities(t, h, staging.ID, "staging")

	opening, err := h.PostV1GlobalEvents(enforceCtx(2, false), &apigen.EventStreamRequest{})
	if err != nil {
		t.Fatal(err)
	}
	fold := foldOpening(opening)
	assertFoldHasOnly(t, fold, visible, hidden)
	for typ, ids := range fold {
		if want, ok := visible.byType()[typ]; ok && (len(ids) != 1 || ids[want] == nil) {
			t.Fatalf("%v bootstrap = %v, want only %d", typ, ids, want)
		}
	}

	stream := startTestEventStream(t, h, 2)
	statetest.DeleteDeployment(h.Store, apigen.Context{}, visible.deployment)
	msg := recvMsg(t, stream)
	var deleted bool
	for _, m := range mutationsOf(msg, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT) {
		deleted = deleted || (m.Kind() == apigen.AuthzVerb_AUTHZ_VERB_DELETE && m.EntityID() == visible.deployment)
	}
	if !deleted || msg.Snapshot.Present {
		t.Fatalf("delete of a sent deployment was not forwarded: %+v", msg)
	}

	statetest.DeleteDeployment(h.Store, apigen.Context{}, hidden.deployment)
	marker, err := values.CreatePlainValue(h.Store, "marker", nodes.DefaultSpaceID, 0, 1, "ready")
	if err != nil {
		t.Fatal(err)
	}
	for {
		msg := recvMsg(t, stream)
		if msg.Snapshot.Present {
			t.Fatalf("hidden delete reset the stream: %+v", msg)
		}
		for _, m := range mutationsOf(msg, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT) {
			if m.EntityID() == hidden.deployment {
				t.Fatalf("delete of a never-sent deployment was forwarded: %+v", m)
			}
		}
		if plainValues := mutationsOf(msg, apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE); len(plainValues) == 1 && plainValues[0].EntityID() == marker.PlainValueID {
			break
		}
	}

	if _, err := h.Authz.CreateGrant(clusterAdminGrant(2), 0); err != nil {
		t.Fatal(err)
	}
	reset := recvMsg(t, stream)
	if !reset.Snapshot.Present || !reset.Synced {
		t.Fatalf("grant change did not send a fresh snapshot: %+v", reset)
	}
	fold = foldOpening(reset)
	for typ, id := range hidden.byType() {
		if typ == apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT {
			continue
		}
		if fold[typ][id] == nil {
			t.Fatalf("%v %d still hidden after the grant: %v", typ, id, fold[typ])
		}
	}
	if fold[apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT][hidden.deployment] != nil || fold[apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT][visible.deployment] != nil {
		t.Fatal("deleted deployments reappeared in the re-bootstrap")
	}
}

func TestStreamsOpenedDuringCommitsSeeEverySeqOnce(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	const writers, perWriter = 4, 40
	startSeq := globalSeq(t, h)
	var wg sync.WaitGroup
	var mu sync.Mutex
	created := map[uint64]int64{}
	start := make(chan struct{})
	for w := range writers {
		wg.Add(1)
		go func() {
			defer wg.Done()
			<-start
			for i := range perWriter {
				event, err := values.CreatePlainValue(h.Store, fmt.Sprintf("c-%d-%d", w, i), nodes.DefaultSpaceID, 0, 1, "v")
				if err != nil {
					t.Error(err)
					return
				}
				mu.Lock()
				created[event.PlainValueID] = event.Seq
				mu.Unlock()
			}
		}()
	}
	close(start)
	type stream struct {
		ch      <-chan *apigen.EventStreamMsg
		opening *apigen.EventStreamMsg
	}
	var streams []stream
	for k := range 6 {
		for globalSeq(t, h) < startSeq+int64(k*15) {
			time.Sleep(time.Millisecond)
		}
		ch, opening := openTestEventStream(t, h, 1)
		streams = append(streams, stream{ch, opening})
	}
	wg.Wait()
	marker, err := values.CreatePlainValue(h.Store, "marker", nodes.DefaultSpaceID, 0, 1, "ready")
	if err != nil {
		t.Fatal(err)
	}
	for k, s := range streams {
		seen := map[uint64]int64{}
		record := func(events []apigen.CoreWriteUpdate) {
			for _, e := range events {
				for _, m := range e.Mutations {
					if m.Type() != apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE {
						continue
					}
					if prev, dup := seen[m.EntityID()]; dup {
						t.Fatalf("stream %d: config %d delivered twice (seq %d and %d)", k, m.EntityID(), prev, e.Seq)
					}
					seen[m.EntityID()] = e.Seq
				}
			}
		}
		for _, e := range s.opening.Snapshot.Value.Entities {
			if e.EntityType != apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE {
				continue
			}
			if e.Meta.UpdatedSeq > s.opening.Seq {
				t.Fatalf("stream %d: snapshot entry at seq %d above the opening seq %d", k, e.Meta.UpdatedSeq, s.opening.Seq)
			}
			seen[e.EntityID] = e.Meta.UpdatedSeq
		}
		last := s.opening.Seq
		for seen[marker.PlainValueID] == 0 {
			msg := recvMsg(t, s.ch)
			if msg.Snapshot.Present {
				t.Fatalf("stream %d reset without a visibility change", k)
			}
			if msg.Seq <= last || len(msg.Events) != 1 || msg.Events[0].Seq != msg.Seq {
				t.Fatalf("stream %d: live message seq %d after %d with %d events", k, msg.Seq, last, len(msg.Events))
			}
			last = msg.Seq
			record(msg.Events)
		}
		delete(seen, marker.PlainValueID)
		for id, seq := range created {
			got, ok := seen[id]
			if !ok || got != seq {
				t.Fatalf("stream %d: config %d created at seq %d seen at %d (%v)", k, id, seq, got, ok)
			}
		}
		for id := range seen {
			if _, ok := created[id]; !ok {
				t.Fatalf("stream %d: unknown plain value %d delivered", k, id)
			}
		}
	}
}

func TestOpeningDecidesAnEntityByItsNewestRow(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	secret, err := h.Secrets.Create("moved", []byte("s"), 1, staging.ID, 0)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := h.Secrets.SetWithDeploymentUpdates(secret.SecretID, []byte("s2"), 1, false, nil, nil); err != nil {
		t.Fatal(err)
	}
	id := secret.SecretID
	noop := func(*pq.Queries) error { return nil }
	rows := func(msg *apigen.EventStreamMsg) int {
		n := 0
		for _, e := range msg.Snapshot.Value.Entities {
			if e.EntityType == apigen.CoreEntityType_CORE_ENTITY_SECRET && e.EntityID == id {
				n++
			}
		}
		return n
	}
	if err := h.Secrets.MoveSpace(secret.SecretID, nodes.DefaultSpaceID, 0, 1, noop); err != nil {
		t.Fatal(err)
	}
	opening, err := h.PostV1GlobalEvents(enforceCtx(2, false), &apigen.EventStreamRequest{})
	if err != nil {
		t.Fatal(err)
	}
	if got := rows(opening); got != 2 {
		t.Fatalf("secret moved into the visible space shipped %d entries, want both versions", got)
	}

	stream := startTestEventStream(t, h, 2)
	if err := h.Secrets.MoveSpace(secret.SecretID, staging.ID, 0, 1, noop); err != nil {
		t.Fatal(err)
	}
	reset := recvMsg(t, stream)
	if !reset.Snapshot.Present {
		t.Fatalf("space move did not send a fresh snapshot: %+v", reset)
	}
	if got := rows(reset); got != 0 {
		t.Fatalf("secret moved out of the visible space still shipped %d entries", got)
	}
	opening, err = h.PostV1GlobalEvents(enforceCtx(2, false), &apigen.EventStreamRequest{})
	if err != nil {
		t.Fatal(err)
	}
	if got := rows(opening); got != 0 {
		t.Fatalf("one-shot opening shipped %d entries of a hidden secret", got)
	}
}
