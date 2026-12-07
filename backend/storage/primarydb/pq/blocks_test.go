package pq

import (
	"bytes"
	"context"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const (
	instanceType       = apigen.CoreEntityType_CORE_ENTITY_INSTANCE
	instanceStatusType = apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS
	plainValueType     = apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE
	deploymentType     = apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT
)

// seedBlocksForTest writes blocks 2 to 5 after the genesis. Block 4 holds
// the events of three authors: the primary writes both streams, a worker
// reports, and a user writes core.
func seedBlocksForTest(t *testing.T, q *Queries) {
	t.Helper()
	user, agent := apigen.UserAuthor(7).InUserSession(3), apigen.UserAuthor(7).InAgentSession(4)
	primary, worker := apigen.NodeAuthor(1), apigen.NodeAuthor(9)
	writeBlockForTest(t, q, by(user, 1000,
		SpaceMutation(Create, apigen.Space{ID: 2, Name: "team"}),
		PlainValueMutation(Create, 1, plainValueForTest(1, "level", "one"))))
	writeBlockForTest(t, q, by(agent, 2000,
		DeploymentMutation(Create, deploymentForTest(42, "app")),
		CloneMutation(PlainValueMutation(Create, 2, plainValueForTest(2, "level", "one")), 1),
		DeleteMutation(plainValueType, 1)))
	at := time.UnixMilli(1_700_000_000_000)
	instance := &apigen.Instance{ID: 5, Deployment: apigen.DeploymentRef{DeploymentID: 42, Version: 1}, NodeID: 9, State: apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING}
	status := func(restarts uint32) *apigen.InstanceStatus {
		return &apigen.InstanceStatus{InstanceID: 5, UpdatedAt: apigen.Some(at), Runner: apigen.Some(apigen.RunnerStatus{Status: apigen.RunningStatus_RUNNING_STATUS_RUNNING, NumberOfRestarts: restarts})}
	}
	writeBlockForTest(t, q,
		by(primary, 5000, InstanceMutation(Create, instance), InstanceStatusMutation(1, status(0))),
		by(worker, 5001, InstanceStatusMutation(2, status(1))),
		by(user, 5002, PlainValueMutation(Create, 3, plainValueForTest(1, "other", "two"))))
	writeBlockForTest(t, q, by(worker, 6000, InstanceStatusMutation(3, status(2))))
}

func TestTheLogReadsBackAsBlocksAndAsEachStream(t *testing.T) {
	ctx := context.Background()
	q := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	defer q.Close()
	seedBlocksForTest(t, q)

	if seq, err := q.LastBlockSeq(ctx); err != nil || seq != 5 {
		t.Fatalf("the last block = %d, %v, want 5", seq, err)
	}
	blocks, err := q.Blocks(ctx, 0, 5)
	if err != nil {
		t.Fatal(err)
	}
	if len(blocks) != 5 {
		t.Fatalf("the log holds %d blocks, want the genesis and the four written", len(blocks))
	}
	for i, b := range blocks {
		if b.BlockSeq != int64(i+1) || b.Epoch != Epoch {
			t.Fatalf("block %d is numbered %d in epoch %d", i+1, b.BlockSeq, b.Epoch)
		}
	}
	genesis, user, agent, three, reported := blocks[0], blocks[1], blocks[2], blocks[3], blocks[4]
	if genesis.Reported.Present || genesis.Seal.Core.WriteSeq != 1 || genesis.Seal.Reported.WriteSeq != 0 || !bytes.Equal(genesis.Seal.Reported.Hash, make([]byte, 32)) {
		t.Fatalf("the genesis: %+v", genesis.Seal)
	}
	if h := genesis.Core.Value.Events[0].Header; h.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_ROOT_KEY || h.Author != 0 || h.Session.Present {
		t.Fatalf("the genesis is stated by %+v, want the root key", h)
	}
	if user.Reported.Present || !user.Core.Present || len(user.Core.Value.Events) != 1 {
		t.Fatalf("a write to core alone holds %+v", user)
	}
	if !reflect.DeepEqual(user.Seal.Reported, genesis.Seal.Reported) {
		t.Fatal("a block that does not write reported changed its head")
	}
	if h := user.Core.Value.Events[0].Header; h.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_USER || h.Author != 7 || h.Session.Value.Value.UserSession == nil || *h.Session.Value.Value.UserSession != 3 || user.Time != 1000 || h.AuthorTime != 1000 {
		t.Fatalf("the header of a user's write: %+v", h)
	}
	if h := agent.Core.Value.Events[0].Header; h.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_USER || h.Author != 7 || h.Session.Value.Value.AgentSession == nil || *h.Session.Value.Value.AgentSession != 4 {
		t.Fatalf("the header of an agent's write: %+v", h)
	}
	if got := kindsOf(user.Core.Value.Events[0].Mutations); !reflect.DeepEqual(got, []string{"SPACE:CREATE:v1", "PLAIN_VALUE:CREATE:v1"}) {
		t.Fatalf("the mutations of block 2: %v", got)
	}
	if got := kindsOf(agent.Core.Value.Events[0].Mutations); !reflect.DeepEqual(got, []string{"DEPLOYMENT:CREATE:v1", "PLAIN_VALUE:CLONE:v1", "PLAIN_VALUE:DELETE:v2"}) {
		t.Fatalf("the mutations of block 3: %v", got)
	}
	if id, ok := agent.Core.Value.Events[0].Mutations[1].SourceID(); !ok || id != 1 {
		t.Fatalf("the clone names source %d, %v", id, ok)
	}

	core, statuses := three.Core.Value.Events, three.Reported.Value.Events
	if len(core) != 2 || len(statuses) != 2 {
		t.Fatalf("block 4 holds %d core events and %d reported events, want two of each", len(core), len(statuses))
	}
	if !reflect.DeepEqual(core[0].Header, statuses[0].Header) || core[0].Header.Author != 1 || core[0].Header.AuthorTime != 5000 || three.Time != 5000 {
		t.Fatalf("an author that writes both streams has the headers %+v and %+v", core[0].Header, statuses[0].Header)
	}
	if h := statuses[1].Header; h.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_NODE || h.Author != 9 || h.AuthorTime != 5001 {
		t.Fatalf("the header of a worker's report: %+v", h)
	}
	if h := core[1].Header; h.Author != 7 || h.AuthorTime != 5002 {
		t.Fatalf("the header of the user's write in block 4: %+v", h)
	}
	for i, want := range [][]string{{"INSTANCE:CREATE:v1"}, {"PLAIN_VALUE:CREATE:v1"}} {
		if got := kindsOf(core[i].Mutations); !reflect.DeepEqual(got, want) {
			t.Fatalf("core event %d of block 4: %v", i, got)
		}
	}
	for i, want := range [][]string{{"INSTANCE_STATUS:CREATE:v1"}, {"INSTANCE_STATUS:UPDATE:v2"}} {
		if got := kindsOf(statuses[i].Mutations); !reflect.DeepEqual(got, want) {
			t.Fatalf("reported event %d of block 4: %v", i, got)
		}
	}
	if three.Seal.Core.WriteSeq != 5 || three.Seal.Reported.WriteSeq != 2 || reported.Seal.Core.WriteSeq != 5 || reported.Seal.Reported.WriteSeq != 3 {
		t.Fatalf("the heads after blocks 4 and 5: %+v, %+v", three.Seal, reported.Seal)
	}
	if reported.Core.Present || !bytes.Equal(reported.Seal.Core.Hash, three.Seal.Core.Hash) || bytes.Equal(reported.Seal.Reported.Hash, three.Seal.Reported.Hash) {
		t.Fatal("a block that writes reported alone moved the head of core or left the head of reported")
	}

	accepted := func(md *apigen.WriteMetadata, block int64, write uint64, at int64) bool {
		return md != nil && md.Acceptance.BlockSeq == block && md.Acceptance.WriteSeq == write && md.Acceptance.Time == at
	}
	if md, err := q.MetadataOf(ctx, instanceType, 5); err != nil || !accepted(md, 4, 4, 5000) || md.Authorship.Author != 1 || md.Authorship.Version != 1 {
		t.Fatalf("the metadata of the instance block 4 wrote = %+v, %v", md, err)
	}
	if md, err := q.MetadataOf(ctx, plainValueType, 3); err != nil || !accepted(md, 4, 5, 5000) || md.Authorship.Time != 5002 ||
		md.Authorship.AuthorKind != apigen.AuthorKind_AUTHOR_KIND_USER || md.Authorship.Author != 7 || md.Authorship.Session.Value.Value.UserSession == nil {
		t.Fatalf("the metadata of the plain value block 4 wrote = %+v, %v", md, err)
	}
	if st, err := q.GetLatestInstanceStatus(ctx, 5); err != nil || st.Runner.Value.NumberOfRestarts != 2 {
		t.Fatalf("the status after block 5 = %+v, %v", st, err)
	}

	for stream, want := range map[Stream][]int64{StreamCore: {1, 2, 3, 4}, StreamReported: {4, 5}} {
		parts, err := q.StreamBlocks(ctx, stream, 0, 100)
		if err != nil {
			t.Fatal(err)
		}
		var got []int64
		var events uint64
		for _, part := range parts {
			got = append(got, part.BlockSeq)
			block := blocks[part.BlockSeq-1]
			in, head := block.Core, block.Seal.Core
			if stream == StreamReported {
				in, head = block.Reported, block.Seal.Reported
			}
			events += uint64(len(part.Events))
			if part.Head.WriteSeq != events || !reflect.DeepEqual(part.Head, head) || !reflect.DeepEqual(part.Events, in.Value.Events) {
				t.Fatalf("%s at block %d reads differently alone than in its block", stream, part.BlockSeq)
			}
		}
		if !reflect.DeepEqual(got, want) {
			t.Fatalf("the blocks that write %s = %v, want %v", stream, got, want)
		}
	}
	if tail, err := q.StreamBlocks(ctx, StreamCore, 3, 100); err != nil || len(tail) != 1 || tail[0].BlockSeq != 4 || len(tail[0].Events) != 2 {
		t.Fatalf("core after event 3 = %+v, %v", tail, err)
	}
	if tail, err := q.StreamBlocks(ctx, StreamCore, 4, 100); err != nil || len(tail) != 1 || len(tail[0].Events) != 1 || tail[0].Events[0].Header.Author != 7 {
		t.Fatalf("core after event 4 = %+v, %v", tail, err)
	}
	if page, err := q.StreamBlocks(ctx, StreamCore, 0, 2); err != nil || len(page) != 2 || page[1].BlockSeq != 2 {
		t.Fatalf("the first two events of core = %+v, %v", page, err)
	}
	if none, err := q.StreamBlocks(ctx, StreamReported, 3, 100); err != nil || len(none) != 0 {
		t.Fatalf("reported after its last event = %+v, %v", none, err)
	}
	if err := q.VerifyLog(ctx); err != nil {
		t.Fatal(err)
	}
}

// The tables are a function of the log: a replay of the blocks gives the
// tables the writes made, for a block of one operation and for a block of
// several.
func TestARebuildFromTheLogGivesTheTablesTheWritesMade(t *testing.T) {
	dbPath := filepath.Join(t.TempDir(), "primary.db")
	q := openForTest(dbPath)
	defer q.Close()
	seedBlocksForTest(t, q)
	primary := apigen.NodeAuthor(1)
	writeBlockForTest(t, q,
		by(apigen.UserAuthor(7).InUserSession(3), 7000, DeploymentMutation(Update, deploymentForTest(42, "renamed"))),
		by(primary, 7000, InstanceMutation(Update, &apigen.Instance{ID: 5, Deployment: apigen.DeploymentRef{DeploymentID: 42, Version: 1}, NodeID: 9, State: apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED})),
		by(apigen.UserAuthor(7).InUserSession(3), 7001, DeleteMutation(deploymentType, 42)),
		by(primary, 7001, DeleteMutation(instanceType, 5)))
	want := dumpTablesForTest(t, dbPath, entityTablesForTest)
	if len(want["scheduled_instance_status"]) != 0 || len(want["scheduled_instance_status_history"]) != 0 || len(want["scheduled_instances"]) != 0 || len(want["deployments"]) != 0 {
		t.Fatalf("the delete of the deployment and its instance left rows: %v %v %v %v", want["deployments"], want["scheduled_instances"], want["scheduled_instance_status"], want["scheduled_instance_status_history"])
	}
	if versions := want["deployment_versions"]; len(versions) != 3 || strings.Contains(strings.Join(versions, "\n"), "in_view=1") {
		t.Fatalf("a deleted deployment keeps its versions, and none is in the view state: %v", versions)
	}
	log := dumpTablesForTest(t, dbPath, logTablesForTest)
	rebuildForTest(t, q)
	if differ := differingTablesForTest(want, dumpTablesForTest(t, dbPath, entityTablesForTest)); len(differ) != 0 {
		t.Fatalf("a rebuild from the log gives other rows in %v", differ)
	}
	if differ := differingTablesForTest(log, dumpTablesForTest(t, dbPath, logTablesForTest)); len(differ) != 0 {
		t.Fatalf("a rebuild changed the log in %v", differ)
	}
	if err := q.VerifyLog(context.Background()); err != nil {
		t.Fatal(err)
	}
}

// The marks of the view state are set at the close of an event, so a version
// that an event of the same block still pins stays in the view state until
// the event that unpins it. No version is removed.
func TestViewStateIsMarkedAtTheCloseOfEachEvent(t *testing.T) {
	ctx := context.Background()
	q := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	defer q.Close()
	user, primary := apigen.UserAuthor(7), apigen.NodeAuthor(1)
	instance := &apigen.Instance{ID: 5, Deployment: apigen.DeploymentRef{DeploymentID: 42, Version: 1}, NodeID: 1, State: apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING}
	writeBlockForTest(t, q,
		by(user, 1000, DeploymentMutation(Create, deploymentForTest(42, "app"))),
		by(primary, 1000, InstanceMutation(Create, instance)),
		by(user, 1001, DeploymentMutation(Update, deploymentForTest(42, "renamed"))))
	versions, err := q.ListViewVersionsOf(ctx, 42)
	if err != nil || len(versions) != 2 || versions[0].Version() != 1 || versions[1].Version() != 2 {
		t.Fatalf("versions while the instance pins the first = %+v, %v", versions, err)
	}
	if md := versions[1].Metadata; md.Acceptance.BlockSeq != 2 || md.Acceptance.WriteSeq != 4 || md.CreatedTime != 1000 || md.Acceptance.Time != 1000 || md.Authorship.Time != 1001 {
		t.Fatalf("the metadata of the second version = %+v", md)
	}
	gone := *instance
	gone.State = apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED
	writeBlockForTest(t, q, by(primary, 2000, InstanceMutation(Update, &gone)), by(primary, 2001, DeleteMutation(instanceType, 5)))
	if versions, err := q.ListViewVersionsOf(ctx, 42); err != nil || len(versions) != 1 || versions[0].Version() != 2 {
		t.Fatalf("versions of the view state after the instance went = %+v, %v", versions, err)
	}
	if versions, err := q.ListDeploymentVersions(ctx, 42); err != nil || len(versions) != 2 || versions[0].Version() != 1 {
		t.Fatalf("versions after the instance went = %+v, %v", versions, err)
	}
}

func TestVerifyLogFindsAChangedRow(t *testing.T) {
	ctx := context.Background()
	for name, c := range map[string]struct{ change, want string }{
		"a payload":           {`UPDATE core_write_event_mutations SET payload = payload || x'00' WHERE write_seq = 2 AND idx = 0`, "block 2: the seal of core"},
		"a mutation header":   {`UPDATE core_write_event_mutations SET entity_id = 99 WHERE write_seq = 3 AND idx = 2`, "block 3: the seal of core"},
		"a stated version":    {`UPDATE core_write_event_mutations SET version = 9 WHERE write_seq = 3 AND idx = 0`, "block 3: the seal of core"},
		"an event header":     {`UPDATE reported_write_events SET author_time = author_time + 1 WHERE write_seq = 1`, "block 4: the seal of reported"},
		"the time of a block": {`UPDATE blocks SET time = time + 1 WHERE block_seq = 5`, "block 5: the seal of reported"},
		"an author":           {`UPDATE core_write_events SET author = 8 WHERE write_seq = 5`, "block 4: the seal of core"},
		"a session":           {`UPDATE core_write_events SET session_id = 9 WHERE write_seq = 2`, "block 2: the seal of core"},
		"a removed mutation":  {`DELETE FROM core_write_event_mutations WHERE write_seq = 3 AND idx = 2`, "block 3: the seal of core"},
		"a renumbered event":  {`UPDATE reported_write_event_mutations SET write_seq = 4 WHERE write_seq = 3; UPDATE reported_write_events SET write_seq = 4 WHERE write_seq = 3`, "reported event 4 follows event 2"},
		"a seal":              {`UPDATE blocks SET core_hash = x'00' WHERE block_seq = 5`, "block 5: the seal of core"},
		"a removed block":     {`DELETE FROM blocks WHERE block_seq = 3`, "block 3 is missing"},
		"a block of no event": {`INSERT INTO blocks (block_seq, epoch, time, core_write_seq, core_hash, reported_write_seq, reported_hash) SELECT 6, epoch, time, core_write_seq, core_hash, reported_write_seq, reported_hash FROM blocks WHERE block_seq = 5`, "block 6: no event"},
		"a renumbered block":  {`UPDATE blocks SET block_seq = 7 WHERE block_seq = 5; UPDATE reported_write_events SET block_seq = 7 WHERE block_seq = 5`, "block 7 follows block 4"},
	} {
		q := openForTest(filepath.Join(t.TempDir(), "primary.db"))
		seedBlocksForTest(t, q)
		if err := q.VerifyLog(ctx); err != nil {
			t.Fatalf("%s: the log as written does not verify: %v", name, err)
		}
		if _, err := q.sqlDB().Exec(c.change); err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		if err := q.VerifyLog(ctx); err == nil || !strings.Contains(err.Error(), c.want) {
			t.Fatalf("%s: the check = %v, want an error naming %q", name, err, c.want)
		}
		q.Close()
	}
}

func TestABlockOfNoMutationIsNotSealed(t *testing.T) {
	ctx := context.Background()
	q := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	defer q.Close()
	if _, err := tryBlockForTest(q, by(apigen.UserAuthor(7), 1000)); err == nil || !strings.Contains(err.Error(), "no mutation") {
		t.Fatalf("a block of no mutation was sealed: %v", err)
	}
	if seq, err := q.LastBlockSeq(ctx); err != nil || seq != 1 {
		t.Fatalf("the refused block moved the log to %d, %v", seq, err)
	}
	if events, err := q.StreamBlocks(ctx, StreamCore, 1, 100); err != nil || len(events) != 0 {
		t.Fatalf("the refused block left events: %+v, %v", events, err)
	}
}
