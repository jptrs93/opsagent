package statetest

import (
	"bytes"
	"context"
	"database/sql"
	"encoding/binary"
	"errors"
	"fmt"
	"net/netip"
	"testing"
	"time"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq/pqtest"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

func applyDeployment(ctx context.Context, b *state.Block, kind apigen.MutationKind, d *apigen.Deployment) *apigen.DeploymentRecord {
	return b.Apply(ctx, pq.DeploymentMutation(kind, d))[0].DeploymentRecord()
}

func createDeployment(s *state.Engine, ctx apigen.Context, def *apigen.Deployment, inlockValidate func(*pq.Queries) error) (*apigen.DeploymentRecord, error) {
	var record *apigen.DeploymentRecord
	err := state.Write(s, ctx.Author(), func(q *pq.Queries, b *state.Block) error {
		if inlockValidate != nil {
			if err := inlockValidate(q); err != nil {
				return err
			}
		}
		id, err := q.NextDeploymentID(ctx)
		if err != nil {
			return err
		}
		created := *def
		created.ID = id
		record = applyDeployment(ctx, b, pq.Create, &created)
		return nil
	})
	return record, err
}

func updateDeployment(s *state.Engine, ctx apigen.Context, deploymentID uint64, mutate func(def *apigen.Deployment, existing *apigen.DeploymentRecord) error) *apigen.DeploymentRecord {
	var record *apigen.DeploymentRecord
	erru.Must(0, state.Write(s, ctx.Author(), func(q *pq.Queries, b *state.Block) error {
		existing, err := q.GetLatestDeployment(ctx, deploymentID)
		if err != nil {
			return err
		}
		def := existing.Deployment
		if err := mutate(&def, existing); err != nil {
			return err
		}
		next, changed := pq.BuildDeploymentUpdate(existing, &def)
		if !changed {
			record = existing
			return nil
		}
		record = applyDeployment(ctx, b, pq.Update, next)
		return nil
	}))
	return record
}

func MustCreateDeploymentForNode(s *state.Engine, ctx apigen.Context, spaceID uint64, name string, nodeID uint64, spec *apigen.DeploymentSpec) *apigen.DeploymentRecord {
	return mustCreateDeploymentForNode(s, ctx, spaceID, name, nodeID, true, spec)
}

func MustCreateStoppedDeploymentForNode(s *state.Engine, ctx apigen.Context, spaceID uint64, name string, nodeID uint64, spec *apigen.DeploymentSpec) *apigen.DeploymentRecord {
	return mustCreateDeploymentForNode(s, ctx, spaceID, name, nodeID, false, spec)
}

func mustCreateDeploymentForNode(s *state.Engine, ctx apigen.Context, spaceID uint64, name string, nodeID uint64, running bool, spec *apigen.DeploymentSpec) *apigen.DeploymentRecord {
	stored := erru.Must(apigen.DecodeDeploymentSpec(spec.Encode()))
	return erru.Must(createDeployment(s, ctx, &apigen.Deployment{Scheduling: apigen.DedicatedScheduling(running, nodeID), SpaceID: spaceID, Name: name, Spec: *stored}, func(q *pq.Queries) error {
		records, err := q.ListActiveDeployments(ctx)
		if err != nil {
			return err
		}
		for _, cfg := range records {
			if storage.DeploymentKeyMatches(cfg.Deployment, nodeID, spaceID, name) {
				return fmt.Errorf("deployment node=%d space=%d name=%q already exists", nodeID, spaceID, name)
			}
		}
		return nil
	}))
}

func MustCreateStoppedDeploymentHoldingVolume(s *state.Engine, ctx apigen.Context, spaceID uint64, name string, nodeID, volumeID uint64, spec *apigen.DeploymentSpec) *apigen.DeploymentRecord {
	stored := erru.Must(apigen.DecodeDeploymentSpec(spec.Encode()))
	return erru.Must(createDeployment(s, ctx, &apigen.Deployment{Scheduling: apigen.DedicatedScheduling(false, nodeID), SpaceID: spaceID, Name: name, Spec: *stored, VolumeID: apigen.Some(volumeID)}, nil))
}

func UpdateDeploymentSpec(s *state.Engine, ctx apigen.Context, deploymentID uint64, spec *apigen.DeploymentSpec) *apigen.DeploymentRecord {
	return updateDeployment(s, ctx, deploymentID, func(def *apigen.Deployment, _ *apigen.DeploymentRecord) error {
		def.Spec = *erru.Must(apigen.DecodeDeploymentSpec(spec.Encode()))
		return nil
	})
}

func UpdateDeploymentSpecKeepingWorkload(s *state.Engine, ctx apigen.Context, deploymentID uint64, spec *apigen.DeploymentSpec) *apigen.DeploymentRecord {
	return updateDeployment(s, ctx, deploymentID, func(def *apigen.Deployment, existing *apigen.DeploymentRecord) error {
		stored := erru.Must(apigen.DecodeDeploymentSpec(spec.Encode()))
		if err := stored.SetWorkloadVersion(existing.WorkloadVersion()); err != nil {
			return err
		}
		def.Spec = *stored
		return nil
	})
}

func SetDeploymentWorkloadState(s *state.Engine, ctx apigen.Context, deploymentID uint64, version string, running bool) *apigen.DeploymentRecord {
	return updateDeployment(s, ctx, deploymentID, func(def *apigen.Deployment, existing *apigen.DeploymentRecord) error {
		spec := erru.Must(apigen.DecodeDeploymentSpec(existing.Deployment.Spec.Encode()))
		if err := spec.SetWorkloadVersion(version); err != nil {
			return err
		}
		def.Spec = *spec
		def.Scheduling.Running = running
		return nil
	})
}

func RestartDeployment(s *state.Engine, ctx apigen.Context, deploymentID uint64) *apigen.DeploymentRecord {
	return updateDeployment(s, ctx, deploymentID, func(def *apigen.Deployment, _ *apigen.DeploymentRecord) error {
		def.Scheduling.RestartGeneration++
		return nil
	})
}

func RenameDeployment(s *state.Engine, ctx apigen.Context, deploymentID uint64, name string) *apigen.DeploymentRecord {
	return updateDeployment(s, ctx, deploymentID, func(def *apigen.Deployment, _ *apigen.DeploymentRecord) error {
		def.Name = name
		return nil
	})
}

func DeleteDeployment(s *state.Engine, ctx apigen.Context, deploymentID uint64) *apigen.DeploymentRecord {
	var record *apigen.DeploymentRecord
	erru.Must(0, state.Write(s, ctx.Author(), func(q *pq.Queries, b *state.Block) error {
		if _, err := q.GetLatestDeployment(ctx, deploymentID); err != nil {
			return err
		}
		record = b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, deploymentID))[0].DeploymentRecord()
		return nil
	}))
	return record
}

// CreateInstance writes an instance as the primary writes one. A test that
// writes instances by hand holds the scheduler first.
func CreateInstance(s *state.Engine, deploymentID uint64, deploymentVersion uint32, nodeID uint64, instanceOrdinal uint32, target apigen.InstanceTarget) *apigen.Instance {
	ctx := context.Background()
	inst := &apigen.Instance{
		Deployment:      apigen.DeploymentRef{DeploymentID: deploymentID, Version: deploymentVersion},
		NodeID:          nodeID,
		InstanceOrdinal: instanceOrdinal,
		State:           target,
	}
	erru.Must(0, state.Write(s, s.Self(), func(q *pq.Queries, b *state.Block) error {
		if _, err := q.GetDeploymentVersion(ctx, deploymentID, deploymentVersion); err != nil {
			return err
		}
		inst.ID = erru.Must(q.NextInstanceID(ctx))
		b.Apply(ctx, pq.InstanceMutation(pq.Create, inst))
		return nil
	}))
	return inst
}

func SetInstanceState(s *state.Engine, instanceID uint64, target apigen.InstanceTarget) {
	ctx := context.Background()
	erru.Must(0, state.Write(s, s.Self(), func(q *pq.Queries, b *state.Block) error {
		current, err := q.GetInstance(ctx, instanceID)
		if err != nil {
			return err
		}
		if current.Value.State == target {
			return nil
		}
		next := current.Value
		next.State = target
		b.Apply(ctx, pq.InstanceMutation(pq.Update, &next))
		return nil
	}))
}

func NonFinalInstances(s *state.Engine, deploymentID uint64) []*apigen.Instance {
	events := erru.Must(s.Queries().ListNonFinalInstancesForDeployment(context.Background(), deploymentID))
	out := make([]*apigen.Instance, 0, len(events))
	for _, event := range events {
		inst := event.Value
		out = append(out, &inst)
	}
	return out
}

func NonEmptySpec() *apigen.DeploymentSpec {
	return &apigen.DeploymentSpec{
		Workload: apigen.Workload{Value: apigen.WorkloadValueOneof{Container: &apigen.ContainerSpec{
			Source:          apigen.ContainerSource{Value: apigen.ContainerSourceValueOneof{RemoteImage: &apigen.RemoteImage{Image: "example/app"}}},
			Runtime:         apigen.ContainerRuntime{User: "1000"},
			UpgradeStrategy: apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE,
		}}},
		Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_HOST},
	}
}

func SpecWithVersion(version string) *apigen.DeploymentSpec {
	spec := NonEmptySpec()
	if err := spec.SetWorkloadVersion(version); err != nil {
		panic(err)
	}
	return spec
}

func EnvRefSpec(configs map[string]apigen.ValueRef, secrets map[string]apigen.ValueRef) *apigen.DeploymentSpec {
	spec := SpecWithVersion("v1")
	env := make(map[string]apigen.EnvVar, len(configs)+len(secrets))
	for key, ref := range configs {
		env[key] = apigen.EnvVar{Value: apigen.EnvVarValueOneof{PlainValue: &apigen.PlainValueEnv{PlainValue: apigen.PlainValueRef{PlainValueID: ref.ID, Version: ref.Version}}}}
	}
	for key, ref := range secrets {
		env[key] = apigen.EnvVar{Value: apigen.EnvVarValueOneof{Secret: &apigen.SecretEnv{Secret: apigen.SecretRef{SecretID: ref.ID, Version: ref.Version}}}}
	}
	spec.Container().Runtime.EnvVars = env
	return spec
}

func DeploymentEnvRef(t testing.TB, cfg *apigen.DeploymentRecord, key string, secret bool) apigen.ValueRef {
	t.Helper()
	value, ok := cfg.Deployment.Spec.Container().Runtime.EnvVars[key]
	if !ok {
		t.Fatalf("deployment %d env %s is missing", cfg.Deployment.ID, key)
	}
	if secret {
		if value.Value.Secret == nil {
			t.Fatalf("deployment %d env %s has no secret ref", cfg.Deployment.ID, key)
		}
		return apigen.ValueRef{ID: value.Value.Secret.Secret.SecretID, Version: value.Value.Secret.Secret.Version}
	}
	if value.Value.PlainValue == nil {
		t.Fatalf("deployment %d env %s has no plain value ref", cfg.Deployment.ID, key)
	}
	return apigen.ValueRef{ID: value.Value.PlainValue.PlainValue.PlainValueID, Version: value.Value.PlainValue.PlainValue.Version}
}

// AssertBlockMatchesLog checks a published block against what the write
// wrote: it is the last block of the log, it reads back from the log as it
// was published, and the trees the engine holds are the ones a start builds
// from the tables.
func AssertBlockMatchesLog(t testing.TB, s *state.Engine, block *apigen.Block) {
	t.Helper()
	ctx := context.Background()
	last := erru.Must(s.Queries().LastBlockSeq(ctx))
	if block.BlockSeq != last {
		t.Fatalf("published block %d, and the last block of the log is %d", block.BlockSeq, last)
	}
	logged := erru.Must(s.Queries().Blocks(ctx, last-1, last))
	if len(logged) != 1 {
		t.Fatalf("block %d reads back as %d blocks", last, len(logged))
	}
	if !bytes.Equal(block.Encode(), logged[0].Encode()) {
		t.Fatalf("the published block differs from the log at block %d\ngot: %+v\nwant: %+v", last, block, logged[0])
	}
	if err := s.CheckProjection(ctx); err != nil {
		t.Fatalf("the trees differ from the tables at block %d: %v", last, err)
	}
}

// AssertRebuildReproducesSnapshot checks that a rebuild of the tables from
// the write log leaves the state as it is, and the view state with it. The
// rebuild runs in a transaction that is rolled back.
func AssertRebuildReproducesSnapshot(t testing.TB, q *pq.Queries) {
	t.Helper()
	ctx := context.Background()
	live, liveView := erru.Must(q.SnapshotAll(ctx)), erru.Must(q.ViewSnapshot(ctx))
	var rebuilt, rebuiltView []*apigen.EntityRow
	rollback := errors.New("rollback")
	if err := q.Tx(ctx, func(tx *pq.Queries) error {
		if err := tx.RebuildFromLog(ctx); err != nil {
			return err
		}
		var err error
		if rebuilt, err = tx.SnapshotAll(ctx); err != nil {
			return err
		}
		if rebuiltView, err = tx.ViewSnapshot(ctx); err != nil {
			return err
		}
		return rollback
	}); !errors.Is(err, rollback) {
		t.Fatalf("rebuild: %v", err)
	}
	for label, pair := range map[string][2][]*apigen.EntityRow{"snapshot": {live, rebuilt}, "view state": {liveView, rebuiltView}} {
		live, rebuilt := pair[0], pair[1]
		if len(live) != len(rebuilt) {
			t.Fatalf("%s holds %d entries, rebuilt %d", label, len(live), len(rebuilt))
		}
		for i := range live {
			if !bytes.Equal(EncodeEntry(live[i]), EncodeEntry(rebuilt[i])) {
				t.Fatalf("%s entry %d differs from the rebuild\nlive: %+v %+v\nrebuilt: %+v %+v", label, i, live[i].Metadata, live[i].Entity, rebuilt[i].Metadata, rebuilt[i].Entity)
			}
		}
	}
}

// EncodeEntry is a snapshot entry as bytes to compare. The version that
// deletes a deployment holds no document, so its entry is its id and its
// metadata.
func EncodeEntry(e *apigen.EntityRow) []byte {
	out := binary.BigEndian.AppendUint64([]byte{byte(e.Type)}, e.ID)
	out = binary.BigEndian.AppendUint32(out, e.ValueVersion)
	out = append(out, e.Metadata.Encode()...)
	if e.Deleted {
		return out
	}
	return append(out, e.Entity.Encode()...)
}

// Fold applies the mutations of blocks in order and returns the live entity
// payloads keyed by type and id, the state a consumer of the stream of blocks
// holds after them.
func Fold(blocks []*apigen.Block) map[apigen.CoreEntityType]map[uint64]*apigen.CoreEntity {
	out := map[apigen.CoreEntityType]map[uint64]*apigen.CoreEntity{}
	for _, b := range blocks {
		for m := range b.Mutations() {
			if out[m.Type()] == nil {
				out[m.Type()] = map[uint64]*apigen.CoreEntity{}
			}
			if m.Kind() == apigen.MutationKind_MUTATION_KIND_DELETE {
				delete(out[m.Type()], m.EntityID())
				continue
			}
			out[m.Type()][m.EntityID()] = m.Entity()
		}
	}
	return out
}

// Snapshot returns the opening snapshot with the chunk records an opening
// leaves out.
func Snapshot(t testing.TB, q *pq.Queries) []*apigen.EntityRow {
	t.Helper()
	return erru.Must(q.SnapshotAll(context.Background()))
}

// FoldSnapshot returns, by type and id, the live entity payloads the tables
// hold: the newest version of each entity, and nothing for a deployment
// whose last version deletes it.
func FoldSnapshot(entries []*apigen.EntityRow) map[apigen.CoreEntityType]map[uint64]*apigen.CoreEntity {
	out := map[apigen.CoreEntityType]map[uint64]*apigen.CoreEntity{}
	for _, e := range entries {
		if e.Deleted {
			delete(out[e.Type], e.ID)
			continue
		}
		if out[e.Type] == nil {
			out[e.Type] = map[uint64]*apigen.CoreEntity{}
		}
		out[e.Type][e.ID] = &e.Entity
	}
	return out
}

// Live returns the entity payloads a fresh subscriber holds after the opening
// snapshot.
func Live(t testing.TB, q *pq.Queries, typ apigen.CoreEntityType) map[uint64]*apigen.CoreEntity {
	t.Helper()
	return FoldSnapshot(Snapshot(t, q))[typ]
}

// Open opens the database of a test cluster at dbPath as the node of its
// primary, node 1, and creates the cluster when no file is there.
func Open(dbPath string) *state.Engine {
	pqtest.CreateCluster(dbPath)
	return state.Open(dbPath, pqtest.PrimaryIdentifier)
}

// EnsureNode returns the id of the node with the identifier. A node that
// exists is given the name, the underlay address and the WireGuard key, and
// one that does not is created as a member with no role.
func EnsureNode(s *state.Engine, name, identifier string, underlay netip.Addr, wgPublicKey string) uint64 {
	ctx := context.Background()
	var id uint64
	err := state.Write(s, s.Self(), func(q *pq.Queries, b *state.Block) error {
		kind := pq.Update
		row, err := q.GetNodeRowByIdentifier(ctx, identifier)
		if errors.Is(err, sql.ErrNoRows) {
			kind = pq.Create
			row, err = q.NewNode(ctx, apigen.Node{
				Status:   apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL,
				Operator: apigen.NodeOperator{EnrolledTime: apigen.TimeOf(time.UnixMilli(b.Now().UnixMilli()))},
				Reported: apigen.NodeReported{Identifier: identifier, HostAddresses: []apigen.IpAddress{}},
			})
		}
		if err != nil {
			return err
		}
		node := row.Event.Value
		node.Operator.Name = name
		node.Reported.UnderlayAddress = apigen.AddrOf(underlay)
		node.Reported.WgPublicKey = wgPublicKey
		id = node.ID
		b.Apply(ctx, pq.NodeMutation(kind, &node))
		return nil
	})
	if err != nil {
		panic(fmt.Sprintf("ensure node %q: %v", identifier, err))
	}
	return id
}

// WriteUser stores the account, allocating its id when it has none, as a
// write of the primary. An account that states no status is active.
func WriteUser(s *state.Engine, user *apigen.User) {
	ctx := context.Background()
	if user.Status == apigen.UserStatus_USER_STATUS_UNSPECIFIED {
		user.Status = apigen.UserStatus_USER_STATUS_ACTIVE
	}
	erru.Must(0, state.Write(s, s.Self(), func(q *pq.Queries, b *state.Block) error {
		if user.ID == 0 {
			id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_USER)
			if err != nil {
				return err
			}
			user.ID = id
		}
		kind := pq.Update
		_, err := q.GetUserRow(ctx, user.ID)
		switch {
		case errors.Is(err, sql.ErrNoRows):
			kind = pq.Create
		case err != nil:
			return err
		}
		b.Apply(ctx, pq.UserMutation(kind, *user))
		return nil
	}))
}
