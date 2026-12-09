package state

import (
	"context"
	"crypto/sha256"
	"database/sql"
	"encoding/hex"
	"errors"
	"fmt"
	"time"

	"github.com/google/uuid"
	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq/pqtest"
)

func nonEmptySpec() *apigen.DeploymentSpec {
	return &apigen.DeploymentSpec{
		Workload: apigen.Workload{Value: apigen.WorkloadValueOneof{Container: &apigen.ContainerSpec{
			Source:          apigen.ContainerSource{Value: apigen.ContainerSourceValueOneof{RemoteImage: &apigen.RemoteImage{Image: "example/app"}}},
			Runtime:         apigen.ContainerRuntime{User: "1000"},
			UpgradeStrategy: apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE,
		}}},
		Networking: apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_HOST},
	}
}

func testSpecWithVersion(version string) *apigen.DeploymentSpec {
	spec := nonEmptySpec()
	if err := spec.SetWorkloadVersion(version); err != nil {
		panic(err)
	}
	return spec
}

func writeAtForTest(s *Engine, at int64, author apigen.Author, op func(q *pq.Queries, b *Block) error) error {
	s.SetClock(func() time.Time { return time.UnixMilli(at) })
	defer s.SetClock(time.Now)
	return Write(s, author, op)
}

func applyDeploymentForTest(ctx context.Context, b *Block, kind apigen.MutationKind, d *apigen.Deployment) *apigen.DeploymentRecord {
	return b.Apply(ctx, pq.DeploymentMutation(kind, d))[0].DeploymentRecord()
}

func createDeploymentForTest(s *Engine, ctx apigen.Context, def *apigen.Deployment, inlockValidate func(*pq.Queries) error) (*apigen.DeploymentRecord, error) {
	var record *apigen.DeploymentRecord
	err := Write(s, ctx.Author(), func(q *pq.Queries, b *Block) error {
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
		record = applyDeploymentForTest(ctx, b, pq.Create, &created)
		return nil
	})
	return record, err
}

func updateDeploymentForTest(s *Engine, ctx apigen.Context, deploymentID uint64, mutate func(def *apigen.Deployment, existing *apigen.DeploymentRecord) error) *apigen.DeploymentRecord {
	var record *apigen.DeploymentRecord
	erru.Must(0, Write(s, ctx.Author(), func(q *pq.Queries, b *Block) error {
		existing, err := q.GetLatestDeployment(ctx, deploymentID)
		if err != nil {
			return err
		}
		if existing.Deleted {
			return fmt.Errorf("deployment %d is deleted", deploymentID)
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
		record = applyDeploymentForTest(ctx, b, pq.Update, next)
		return nil
	}))
	return record
}

func mustCreateDeploymentForNode(s *Engine, ctx apigen.Context, spaceID uint64, name string, nodeID uint64, spec *apigen.DeploymentSpec) *apigen.DeploymentRecord {
	return mustCreateDeploymentForNodeRunning(s, ctx, spaceID, name, nodeID, true, spec)
}

func mustCreateDeploymentForNodeRunning(s *Engine, ctx apigen.Context, spaceID uint64, name string, nodeID uint64, running bool, spec *apigen.DeploymentSpec) *apigen.DeploymentRecord {
	stored := erru.Must(apigen.DecodeDeploymentSpec(spec.Encode()))
	return erru.Must(createDeploymentForTest(s, ctx, &apigen.Deployment{Scheduling: apigen.DedicatedScheduling(running, nodeID), SpaceID: spaceID, Name: name, Spec: *stored}, func(q *pq.Queries) error {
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

func updateDeploymentSpec(s *Engine, ctx apigen.Context, deploymentID uint64, spec *apigen.DeploymentSpec) *apigen.DeploymentRecord {
	return updateDeploymentForTest(s, ctx, deploymentID, func(def *apigen.Deployment, _ *apigen.DeploymentRecord) error {
		def.Spec = *spec
		return nil
	})
}

func deleteDeployment(s *Engine, ctx apigen.Context, deploymentID uint64) *apigen.DeploymentRecord {
	var record *apigen.DeploymentRecord
	erru.Must(0, Write(s, ctx.Author(), func(q *pq.Queries, b *Block) error {
		if _, err := q.GetLatestDeployment(ctx, deploymentID); err != nil {
			return err
		}
		record = b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, deploymentID))[0].DeploymentRecord()
		return nil
	}))
	return record
}

func mustSetDeploymentWorkloadState(s *Engine, ctx apigen.Context, deploymentID uint64, version string, running bool) {
	updateDeploymentForTest(s, ctx, deploymentID, func(def *apigen.Deployment, existing *apigen.DeploymentRecord) error {
		spec := erru.Must(apigen.DecodeDeploymentSpec(existing.Deployment.Spec.Encode()))
		if err := spec.SetWorkloadVersion(version); err != nil {
			return err
		}
		def.Spec = *spec
		def.Scheduling.Running = running
		return nil
	})
}

func mustUpdateDeploymentSpec(s *Engine, ctx apigen.Context, deploymentID uint64, spec *apigen.DeploymentSpec) {
	updateDeploymentForTest(s, ctx, deploymentID, func(def *apigen.Deployment, existing *apigen.DeploymentRecord) error {
		storedSpec := erru.Must(apigen.DecodeDeploymentSpec(spec.Encode()))
		if err := storedSpec.SetWorkloadVersion(existing.WorkloadVersion()); err != nil {
			return err
		}
		def.Spec = *storedSpec
		return nil
	})
}

func fetchDeploymentForTest(s *Engine, deploymentID uint64) *apigen.DeploymentRecord {
	record, err := s.q.GetLatestDeployment(context.Background(), deploymentID)
	if errors.Is(err, sql.ErrNoRows) {
		return nil
	}
	return erru.Must(record, err)
}

func createInstanceForTest(s *Engine, deploymentID uint64, deploymentVersion uint32, nodeID uint64, instanceOrdinal uint32, target apigen.InstanceTarget) *apigen.Instance {
	ctx := context.Background()
	inst := &apigen.Instance{
		Deployment:      apigen.DeploymentRef{DeploymentID: deploymentID, Version: deploymentVersion},
		NodeID:          nodeID,
		InstanceOrdinal: instanceOrdinal,
		State:           target,
	}
	erru.Must(0, Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		if _, err := q.GetDeploymentVersion(ctx, deploymentID, deploymentVersion); err != nil {
			return err
		}
		inst.ID = erru.Must(q.NextInstanceID(ctx))
		b.Apply(ctx, pq.InstanceMutation(pq.Create, inst))
		return nil
	}))
	return inst
}

func setInstanceState(s *Engine, instanceID uint64, target apigen.InstanceTarget) {
	ctx := context.Background()
	erru.Must(0, Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		current, err := q.GetInstance(ctx, instanceID)
		if errors.Is(err, sql.ErrNoRows) && target == apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
			return nil
		}
		if err != nil {
			return err
		}
		if current.Value.State == target {
			return nil
		}
		next := current.Value
		next.State = target
		next.Ending = apigen.InstanceEnding_INSTANCE_ENDING_UNSPECIFIED
		if target.IsFinal() {
			next.Ending = apigen.InstanceEnding_INSTANCE_ENDING_CONFIRMED
		}
		b.Apply(ctx, pq.InstanceMutation(pq.Update, &next))
		return nil
	}))
}

func writeInstanceStatusForTest(s *Engine, instanceID uint64, f func(*apigen.InstanceStatus)) {
	ctx := context.Background()
	erru.Must(0, Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		if _, err := q.GetInstance(ctx, instanceID); err != nil {
			return err
		}
		current, err := q.GetLatestInstanceStatus(ctx, instanceID)
		if errors.Is(err, sql.ErrNoRows) {
			current = &apigen.InstanceStatus{}
		} else if err != nil {
			return err
		}
		current.InstanceID = instanceID
		f(current)
		write, err := q.NextInstanceStatus(ctx, pq.CanonicalInstanceStatus(current))
		if err != nil {
			return err
		}
		b.Apply(ctx, write)
		return nil
	}))
}

func runnerStatus(status apigen.RunningStatus, pid uint32) apigen.Maybe[apigen.RunnerStatus] {
	r := apigen.RunnerStatus{Status: status}
	if pid > 0 {
		r.RunningPid = apigen.Some(pid)
	}
	return apigen.Some(r)
}

func envRefSpec(configs map[string]apigen.ValueRef, secrets map[string]apigen.ValueRef) *apigen.DeploymentSpec {
	spec := testSpecWithVersion("v1")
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

func activeDeploymentsForTest(s *Engine, predicate storage.DeploymentPredicate) []apigen.DeploymentRecord {
	records := erru.Must(s.q.ListActiveDeployments(context.Background()))
	out := make([]apigen.DeploymentRecord, 0, len(records))
	for _, cfg := range records {
		if predicate != nil && !predicate(*cfg) {
			continue
		}
		out = append(out, *cfg)
	}
	return out
}

type testNodeRef struct {
	ID         uint64
	Identifier string
}

func testNode(s *Engine, identifier string) testNodeRef {
	ctx := context.Background()
	if row, err := s.q.GetNodeRowByIdentifier(ctx, identifier); err == nil {
		return testNodeRef{ID: row.Event.NodeID, Identifier: identifier}
	}
	var row pq.CurrentNode
	erru.Must(0, Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		var err error
		row, err = q.NewNode(ctx, apigen.Node{Status: apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL,
			Operator: apigen.NodeOperator{Name: identifier, EnrolledTime: apigen.TimeOf(time.UnixMilli(b.Now().UnixMilli())), Roles: []apigen.NodeRole{apigen.NodeRole_NODE_ROLE_PRIMARY}},
			Reported: apigen.NodeReported{Identifier: identifier, UnderlayAddress: apigen.IpAddress{Value: apigen.IpAddressValueOneof{Ipv4: &apigen.IPv4Address{Octets: []byte{10, 0, 0, 1}}}}}})
		if err != nil {
			return err
		}
		b.Apply(ctx, pq.NodeMutation(pq.Create, &row.Event.Value))
		return nil
	}))
	return testNodeRef{ID: row.Event.NodeID, Identifier: identifier}
}

func connectionStatusForTest(ctx context.Context, q *pq.Queries, identifier string, connected bool, at time.Time) (*apigen.NodeObservedStatus, error) {
	id, err := q.GetNodeIDByIdentifier(ctx, identifier)
	if err != nil {
		return nil, err
	}
	status, err := q.LatestNodeObservedStatus(ctx, id)
	if err != nil {
		return nil, err
	}
	status.BumpUpdatedAt()
	status.IsConnected = connected
	if connected {
		status.LastConnectedAt = apigen.TimeOf(time.UnixMilli(at.UnixMilli()))
	}
	return status, nil
}

func setNodeObservedStatusForTest(s *Engine, identifier string, connected bool, at time.Time) {
	ctx := context.Background()
	erru.Must(0, Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		status, err := connectionStatusForTest(ctx, q, identifier, connected, at)
		if err != nil {
			return err
		}
		write, err := q.NextNodeObservedStatus(ctx, status)
		if err != nil {
			return err
		}
		b.Apply(ctx, write)
		return nil
	}))
}

func createSpaceForTest(s *Engine, name string) *apigen.Space {
	ctx := context.Background()
	var space apigen.Space
	erru.Must(0, Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		id, err := q.NextEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_SPACE)
		if err != nil {
			return err
		}
		space = apigen.Space{ID: id, Name: name}
		b.Apply(ctx, pq.SpaceMutation(pq.Create, space))
		return nil
	}))
	return &space
}

func deleteSpaceForTest(s *Engine, id uint64) {
	ctx := context.Background()
	erru.Must(0, Write(s, s.Self(), func(q *pq.Queries, b *Block) error {
		if _, err := q.GetSpace(ctx, id); err != nil {
			return err
		}
		b.Apply(ctx, pq.DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_SPACE, id))
		return nil
	}))
}

const defaultSpaceID uint64 = 1

func putAssetContentForTest(s *Engine, blob []byte) (sha, storageKey string) {
	sum := sha256.Sum256(blob)
	sha = hex.EncodeToString(sum[:])
	ctx := context.Background()
	if row, err := s.q.GetAssetStoreRowBySha(ctx, sha); err == nil {
		return sha, row.ID
	}
	row := erru.Must(s.q.InsertAssetStoreRow(ctx, pq.InsertAssetStoreRowParams{ID: uuid.Must(uuid.NewV7()).String(), Sha256: sha, SizeBytes: int64(len(blob)), LocalStatus: 1, CreatedAt: time.Now().UnixMilli()}))
	return sha, row.ID
}

// openForTest opens the cluster at dbPath as the node of its primary, and
// creates the cluster first when no file is there.
func openForTest(dbPath string) *Engine {
	pqtest.CreateCluster(dbPath)
	return Open(dbPath, pqtest.PrimaryIdentifier)
}
