package state_test

import (
	"bytes"
	"context"
	"fmt"
	"math/rand/v2"
	"path/filepath"
	"reflect"
	"sync/atomic"
	"testing"
	"time"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

const (
	spaceType      = apigen.CoreEntityType_CORE_ENTITY_SPACE
	plainValueType = apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE
)

func subscribeCommits(s *state.Engine) (chan *state.Commit, func()) {
	_, ch, unsubscribe := state.Subscribe(s, func() struct{} { return struct{}{} }, func(c *state.Commit) (*state.Commit, bool) { return c, true })
	return ch, unsubscribe
}

func runningStatus(q *pq.Queries, instanceID uint64, at time.Time, status apigen.RunningStatus) pq.Mutation {
	return erru.Must(q.NextInstanceStatus(context.Background(), pq.CanonicalInstanceStatus(&apigen.InstanceStatus{
		InstanceID: instanceID, UpdatedAt: apigen.Some(at), Runner: apigen.Some(apigen.RunnerStatus{Status: status}),
	})))
}

// A block cut after three operations holds the events of each in the order
// they ran: the event of its author, and the event of the primary where the
// scheduler reacted. Each event has its own number in its stream, and every
// write of the block is at the block's number and of the block's time, which
// is one reading of the clock.
func TestABlockHoldsTheEventsOfSeveralOperations(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	ctx := context.Background()
	node := nodestest.EnsureNode(store, "primary", "primary", testUnderlay, "")
	startScheduler(t, store)
	var tick atomic.Int64
	base := time.UnixMilli(1_800_000_000_000)
	store.SetClock(func() time.Time { return base.Add(time.Duration(tick.Add(1)) * time.Second) })
	commits, unsubscribe := subscribeCommits(store)
	defer unsubscribe()
	head, err := store.Queries().LastBlock(ctx)
	if err != nil {
		t.Fatal(err)
	}
	before, sealBefore := head.BlockSeq, head.Seal

	alice, bob := apigen.UserAuthor(7).InUserSession(3), apigen.UserAuthor(8).InAgentSession(4)
	worker, primary := apigen.NodeAuthor(node.ID), store.Self()
	var spaceID, deploymentID, instanceID uint64
	var at [3]time.Time
	ran := make(chan struct{})
	store.HoldCut(true)
	results := []<-chan error{
		store.QueueOperation(alice, func(q *pq.Queries, b *state.Block) {
			at[0] = b.Now()
			spaceID = erru.Must(q.NextEntityID(ctx, spaceType))
			b.Apply(ctx, pq.SpaceMutation(pq.Create, apigen.Space{ID: spaceID, Name: "team"}))
		}),
		store.QueueOperation(bob, func(q *pq.Queries, b *state.Block) {
			at[1] = b.Now()
			deploymentID = erru.Must(q.NextDeploymentID(ctx))
			b.Apply(ctx, pq.DeploymentMutation(pq.Create, &apigen.Deployment{
				ID: deploymentID, SpaceID: nodes.DefaultSpaceID, Name: "app", Spec: *testRunningSpec("v1"), Scheduling: apigen.DedicatedScheduling(true, node.ID),
			}))
		}),
		store.QueueOperation(worker, func(q *pq.Queries, b *state.Block) {
			defer close(ran)
			at[2] = b.Now()
			placed := erru.Must(q.ListNonFinalInstancesForDeployment(ctx, deploymentID))
			if len(placed) != 1 {
				panic(fmt.Sprintf("the third operation reads %d instances of the deployment the second one created", len(placed)))
			}
			instanceID = placed[0].InstanceID
			b.Apply(ctx, runningStatus(q, instanceID, b.Now(), apigen.RunningStatus_RUNNING_STATUS_RUNNING))
		}),
	}
	<-ran
	for i, result := range results {
		select {
		case err := <-result:
			t.Fatalf("operation %d was answered before its block was cut: %v", i, err)
		default:
		}
	}
	store.HoldCut(false)
	for i, result := range results {
		if err := <-result; err != nil {
			t.Fatalf("operation %d: %v", i, err)
		}
	}

	commit := <-commits
	block := commit.Block
	select {
	case more := <-commits:
		t.Fatalf("three operations in one block published a second block: %+v", more.Block)
	default:
	}
	if block.BlockSeq != before+1 || lastBlockSeq(t, store) != before+1 {
		t.Fatalf("the block is %d and the log ends at %d, want both %d", block.BlockSeq, lastBlockSeq(t, store), before+1)
	}
	type event struct {
		header apigen.EventHeader
		types  []apigen.CoreEntityType
	}
	eventsOf := func(stream apigen.Maybe[apigen.StreamBlock]) []event {
		var out []event
		for i := range stream.Value.Events {
			e := event{header: stream.Value.Events[i].Header}
			for j := range stream.Value.Events[i].Mutations {
				e.types = append(e.types, stream.Value.Events[i].Mutations[j].Type())
			}
			out = append(out, e)
		}
		return out
	}
	if !at[0].Equal(at[1]) || !at[1].Equal(at[2]) || block.Time != at[0].UnixMilli() || block.Time <= base.UnixMilli() {
		t.Fatalf("the operations of the block read the times %v and the block is of %d, want one reading of the clock", at, block.Time)
	}
	wantCore := []event{
		{alice.Header(block.Time), []apigen.CoreEntityType{spaceType}},
		{bob.Header(block.Time), []apigen.CoreEntityType{deploymentType}},
		{primary.Header(block.Time), []apigen.CoreEntityType{instanceType}},
	}
	wantReported := []event{{worker.Header(block.Time), []apigen.CoreEntityType{instanceStatusType}}}
	if got := eventsOf(block.Core); !reflect.DeepEqual(got, wantCore) {
		t.Fatalf("core events = %+v, want %+v", got, wantCore)
	}
	if got := eventsOf(block.Reported); !reflect.DeepEqual(got, wantReported) {
		t.Fatalf("reported events = %+v, want %+v", got, wantReported)
	}
	if block.Seal.Core.WriteSeq != sealBefore.Core.WriteSeq+3 || block.Seal.Reported.WriteSeq != sealBefore.Reported.WriteSeq+1 {
		t.Fatalf("the seal is at core event %d and reported event %d, want %d and %d", block.Seal.Core.WriteSeq, block.Seal.Reported.WriteSeq, sealBefore.Core.WriteSeq+3, sealBefore.Reported.WriteSeq+1)
	}
	for _, want := range []struct {
		typ      apigen.CoreEntityType
		id       uint64
		writeSeq uint64
		author   apigen.Author
	}{
		{spaceType, spaceID, sealBefore.Core.WriteSeq + 1, alice},
		{deploymentType, deploymentID, sealBefore.Core.WriteSeq + 2, bob},
		{instanceType, instanceID, sealBefore.Core.WriteSeq + 3, primary},
	} {
		md := erru.Must(store.Queries().MetadataOf(ctx, want.typ, want.id))
		if md.Acceptance.BlockSeq != block.BlockSeq || md.Acceptance.WriteSeq != want.writeSeq || md.Acceptance.Time != block.Time || !reflect.DeepEqual(md.Authorship.AuthorOf(), want.author) || md.Authorship.Version != 1 {
			t.Fatalf("%v %d was written as %+v, want event %d of block %d at %d by %+v", want.typ, want.id, md, want.writeSeq, block.BlockSeq, block.Time, want.author)
		}
	}
	if len(commit.Changes) == 0 || commit.Projection.BlockSeq != block.BlockSeq {
		t.Fatalf("the commit of the block states %d tree changes and the projection at block %d", len(commit.Changes), commit.Projection.BlockSeq)
	}
	statetest.AssertBlockMatchesLog(t, store, block)
	if err := store.Queries().VerifyLog(ctx); err != nil {
		t.Fatal(err)
	}
	statetest.AssertRebuildReproducesSnapshot(t, store.Queries())

	markRunning(t, store, instanceID, apigen.RunningStatus_RUNNING_STATUS_RUNNING)
	next := <-commits
	if next.Block.BlockSeq != block.BlockSeq+1 || lastBlockSeq(t, store) != block.BlockSeq+1 {
		t.Fatalf("the write after the cut is block %d, want %d", next.Block.BlockSeq, block.BlockSeq+1)
	}
}

// An operation that wrote nothing is answered when it returns, with the
// block still open, and the operation before it is answered at the cut.
func TestAnOperationThatWroteNothingDoesNotWaitForTheCut(t *testing.T) {
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	ctx := context.Background()
	before := lastBlockSeq(t, store)
	store.HoldCut(true)
	wrote := store.QueueOperation(apigen.UserAuthor(7), func(q *pq.Queries, b *state.Block) {
		b.Apply(ctx, pq.SpaceMutation(pq.Create, apigen.Space{ID: erru.Must(q.NextEntityID(ctx, spaceType)), Name: "team"}))
	})
	var seen int64
	refused := store.QueueOperation(apigen.UserAuthor(8), func(q *pq.Queries, b *state.Block) { seen = b.Seq() })
	if err := <-refused; err != nil {
		t.Fatal(err)
	}
	if seen != before+1 {
		t.Fatalf("the second operation ran in block %d, want the open block %d", seen, before+1)
	}
	select {
	case err := <-wrote:
		t.Fatalf("the operation that wrote was answered before the cut: %v", err)
	default:
	}
	store.HoldCut(false)
	if err := <-wrote; err != nil {
		t.Fatal(err)
	}
	block := erru.Must(store.Queries().Blocks(ctx, before, before+1))
	if len(block) != 1 || len(block[0].Core.Value.Events) != 1 || !reflect.DeepEqual(block[0].Core.Value.Events[0].Header.AuthorOf(), apigen.UserAuthor(7)) {
		t.Fatalf("the block holds %+v, want the one event of the operation that wrote", block)
	}
}

// walkStep is one operation of the walk. It reads what it acts on inside the
// engine, so it does the same in every store that is in the same state.
type walkStep struct {
	author apigen.Author
	op     func(ctx context.Context, q *pq.Queries, b *state.Block)
}

func walkSteps(nodeID uint64, n int) []walkStep {
	rng := rand.New(rand.NewPCG(11, 29))
	steps := make([]walkStep, 0, n)
	for i := range n {
		kind, pick, flag := rng.IntN(100), rng.IntN(1<<20), rng.IntN(2) == 0
		user := apigen.UserAuthor(uint64(1 + rng.IntN(3))).InUserSession(uint64(1 + rng.IntN(5)))
		if rng.IntN(4) == 0 {
			user = apigen.UserAuthor(user.ID).InAgentSession(uint64(1 + rng.IntN(5)))
		}
		step := walkStep{author: user}
		switch {
		case kind < 15:
			step.op = func(ctx context.Context, q *pq.Queries, b *state.Block) {
				spec := testRunningSpec("v1")
				if flag {
					spec = rolloverSpec("v1")
				}
				id := erru.Must(q.NextDeploymentID(ctx))
				b.Apply(ctx, pq.DeploymentMutation(pq.Create, &apigen.Deployment{
					ID: id, SpaceID: nodes.DefaultSpaceID, Name: fmt.Sprintf("d%d", id), Spec: *spec, Scheduling: apigen.DedicatedScheduling(pick%3 != 0, nodeID),
				}))
			}
		case kind < 45:
			step.op = func(ctx context.Context, q *pq.Queries, b *state.Block) {
				live := erru.Must(q.ListActiveDeployments(ctx))
				if len(live) == 0 {
					return
				}
				existing := live[pick%len(live)]
				def := existing.Deployment
				switch pick % 4 {
				case 0, 1:
					spec := erru.Must(apigen.DecodeDeploymentSpec(def.Spec.Encode()))
					erru.Must(0, spec.SetWorkloadVersion(fmt.Sprintf("v%d", i)))
					def.Spec = *spec
				case 2:
					def.Scheduling.Running = !def.Scheduling.Running
				case 3:
					placed := erru.Must(q.ListNonFinalInstancesForDeployment(ctx, def.ID))
					if !def.Scheduling.Running && len(placed) == 0 {
						b.Apply(ctx, pq.DeleteMutation(deploymentType, def.ID))
						return
					}
					def.Scheduling.Running = false
				}
				if next, changed := pq.BuildDeploymentUpdate(existing, &def); changed {
					b.Apply(ctx, pq.DeploymentMutation(pq.Update, next))
				}
			}
		case kind < 75:
			step.author = apigen.NodeAuthor(nodeID)
			step.op = func(ctx context.Context, q *pq.Queries, b *state.Block) {
				placed := erru.Must(q.ListNonFinalInstances(ctx))
				if len(placed) == 0 {
					return
				}
				inst := placed[pick%len(placed)]
				status := apigen.RunningStatus_RUNNING_STATUS_RUNNING
				if !inst.Value.State.WantsRunning() || inst.Value.State == apigen.InstanceTarget_INSTANCE_TARGET_RUN_DRAINING {
					status = apigen.RunningStatus_RUNNING_STATUS_STOPPED
				}
				b.Apply(ctx, runningStatus(q, inst.InstanceID, b.Now(), status))
			}
		default:
			step.op = func(ctx context.Context, q *pq.Queries, b *state.Block) {
				rows := erru.Must(q.ListPlainValueRows(ctx))
				if len(rows) == 0 || pick%5 == 0 {
					id := erru.Must(q.NextEntityID(ctx, plainValueType))
					b.Apply(ctx, pq.PlainValueMutation(pq.Create, id, apigen.PlainValue{SpaceID: nodes.DefaultSpaceID, Fs: apigen.PlainValueFs{Key: fmt.Sprintf("k%d", i)}, Value: "a"}))
					return
				}
				row := rows[pick%len(rows)]
				current := erru.Must(q.GetPlainValueEvent(ctx, row.ID)).Value
				switch pick % 5 {
				case 1, 2:
					current.Value = fmt.Sprintf("value-%d", i)
					b.Apply(ctx, pq.PlainValueMutation(pq.Update, row.ID, current))
				case 3:
					current.Fs.Key = fmt.Sprintf("k%d", i)
					b.Apply(ctx, pq.PlainValueMutation(pq.Update, row.ID, current))
				case 4:
					if flag {
						b.Apply(ctx, pq.DeleteMutation(plainValueType, row.ID))
						return
					}
					id := erru.Must(q.NextEntityID(ctx, plainValueType))
					current.Fs.Key = fmt.Sprintf("k%d", i)
					b.Apply(ctx,
						pq.CloneMutation(pq.PlainValueMutation(pq.Create, id, current), row.ID),
						pq.DeleteMutation(plainValueType, row.ID))
				}
			}
		}
		steps = append(steps, step)
	}
	return steps
}

func mutationHeaders(e *apigen.WriteEvent) []apigen.MutationHeader {
	out := make([]apigen.MutationHeader, 0, len(e.Mutations))
	for i := range e.Mutations {
		out = append(out, e.Mutations[i].Header)
	}
	return out
}

type walked struct {
	store   *state.Engine
	blocks  []*apigen.Block
	entries [][]byte
	events  map[pq.Stream][][]byte
}

// runWalk writes the steps to a fresh store, cutting a block after the number
// of steps the next entry of cuts gives. The clock stands still for the
// walk, at a time after the start of the store: a write is of the time of
// its block, so with a clock that moves the cut would decide the time of a
// write. It returns the
// blocks, the events and the rows the steps wrote, and leaves out what the
// start of the store wrote before them, which is at the wall clock.
func runWalk(t *testing.T, steps []walkStep, cuts []int) walked {
	t.Helper()
	ctx := context.Background()
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	t.Cleanup(func() { store.Close() })
	store.OnFatal = func(_ context.Context, err error) { panic(err) }
	var walking atomic.Int64
	base := time.UnixMilli(1_800_000_000_000)
	store.SetClock(func() time.Time { return base.Add(time.Duration(walking.Load()) * time.Second) })
	store.HoldBarrier(true)
	nodestest.EnsureNode(store, "primary", "primary", testUnderlay, "")
	startScheduler(t, store)
	commits, unsubscribe := subscribeCommits(store)
	defer unsubscribe()
	out := walked{store: store, events: map[pq.Stream][][]byte{}}
	head, err := store.Queries().LastBlock(ctx)
	if err != nil {
		t.Fatal(err)
	}
	started := head.Seal
	walking.Store(1)

	for done, round := 0, 0; done < len(steps); round++ {
		size := min(cuts[round%len(cuts)], len(steps)-done)
		store.HoldCut(true)
		results := make([]<-chan error, 0, size)
		for _, step := range steps[done : done+size] {
			ran := make(chan struct{})
			results = append(results, store.QueueOperation(step.author, func(q *pq.Queries, b *state.Block) {
				defer close(ran)
				step.op(ctx, q, b)
			}))
			<-ran
		}
		store.HoldCut(false)
		for _, result := range results {
			if err := <-result; err != nil {
				t.Fatal(err)
			}
		}
		done += size
	}
	for len(commits) > 0 {
		out.blocks = append(out.blocks, (<-commits).Block)
	}
	for _, entry := range statetest.Snapshot(t, store.Queries()) {
		if entry.Metadata.Acceptance.Time <= base.UnixMilli() {
			continue
		}
		entry.Metadata.Acceptance.BlockSeq = 0
		out.entries = append(out.entries, statetest.EncodeEntry(entry))
	}
	for stream, head := range map[pq.Stream]uint64{pq.StreamCore: started.Core.WriteSeq, pq.StreamReported: started.Reported.WriteSeq} {
		for _, block := range erru.Must(store.Queries().StreamBlocks(ctx, stream, head, 1<<30)) {
			for i := range block.Events {
				out.events[stream] = append(out.events[stream], block.Events[i].Encode())
			}
		}
	}
	return out
}

// The cut decides which block an event is in and nothing else. A walk
// written with a block for each operation and the same walk written with
// blocks of several operations leave the same events in each stream and the
// same rows, apart from the number of the block of a write. The log of the
// second reads back as it was published, verifies, and replays to its tables.
func TestTheCutChangesTheBlockOfAnEventAndNothingElse(t *testing.T) {
	ctx := context.Background()
	steps := walkSteps(1, 400)
	single := runWalk(t, steps, []int{1})
	several := runWalk(t, steps, []int{2, 3, 5, 8, 13, 1})

	if len(several.blocks) >= len(single.blocks) || len(single.blocks) < 200 {
		t.Fatalf("the walk wrote %d blocks with a block for each operation and %d with blocks of several", len(single.blocks), len(several.blocks))
	}
	for _, stream := range pq.Streams {
		a, b := single.events[stream], several.events[stream]
		if len(a) != len(b) || len(a) == 0 {
			t.Fatalf("the %s stream holds %d events with a block for each operation and %d with blocks of several", stream, len(a), len(b))
		}
		for i := range a {
			if !bytes.Equal(a[i], b[i]) {
				first, second := erru.Must(apigen.DecodeWriteEvent(a[i])), erru.Must(apigen.DecodeWriteEvent(b[i]))
				t.Fatalf("event %d of the walk in the %s stream differs between the two cuts:\n%+v writing %v\n%+v writing %v", i+1, stream, first.Header, mutationHeaders(first), second.Header, mutationHeaders(second))
			}
		}
	}
	if len(single.entries) != len(several.entries) {
		t.Fatalf("the tables hold %d rows with a block for each operation and %d with blocks of several", len(single.entries), len(several.entries))
	}
	for i := range single.entries {
		if !bytes.Equal(single.entries[i], several.entries[i]) {
			t.Fatalf("row %d of the tables differs between the two cuts", i)
		}
	}

	q := several.store.Queries()
	multi := 0
	for _, block := range several.blocks {
		authors := 0
		for range block.Events() {
			authors++
		}
		if authors > 2 {
			multi++
		}
	}
	if multi < 20 {
		t.Fatalf("%d of %d blocks hold the events of more than one operation", multi, len(several.blocks))
	}
	first := several.blocks[0].BlockSeq
	logged := erru.Must(q.Blocks(ctx, first-1, erru.Must(q.LastBlockSeq(ctx))))
	if len(logged) != len(several.blocks) {
		t.Fatalf("%d blocks were published and the log holds %d", len(several.blocks), len(logged))
	}
	for i := range logged {
		if !bytes.Equal(logged[i].Encode(), several.blocks[i].Encode()) {
			t.Fatalf("block %d reads back from the log other than it was published", logged[i].BlockSeq)
		}
	}
	if err := q.VerifyLog(ctx); err != nil {
		t.Fatal(err)
	}
	statetest.AssertRebuildReproducesSnapshot(t, q)
	if err := several.store.CheckProjection(ctx); err != nil {
		t.Fatal(err)
	}
}
