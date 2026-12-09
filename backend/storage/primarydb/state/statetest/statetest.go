package statetest

import (
	"bytes"
	"context"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/x509"
	"crypto/x509/pkix"
	"database/sql"
	"encoding/binary"
	"encoding/pem"
	"errors"
	"fmt"
	"math/big"
	"net/netip"
	"slices"
	"testing"
	"time"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/laws"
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
		next.Ending = apigen.InstanceEnding_INSTANCE_ENDING_UNSPECIFIED
		if target.IsFinal() {
			next.Ending = apigen.InstanceEnding_INSTANCE_ENDING_CONFIRMED
		}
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
// one that does not is created as a member with no role, with the
// architecture and the capacity of a machine of a test.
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
				Reported: apigen.NodeReported{Identifier: identifier, HostAddresses: []apigen.IpAddress{},
					Architecture: apigen.Some(pqtest.Architecture), Capacity: apigen.Some(pqtest.Capacity()),
					Agent: apigen.Some(pqtest.Release())},
				Software: apigen.Some(Software()),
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

// WriteAsset writes the asset through a write of entities, as the node of
// the primary: a create for an asset with no id, and an update of the asset
// otherwise. The content store holds the content the asset names. It
// returns the id of the asset.
func WriteAsset(s *state.Engine, a apigen.Asset) (uint64, error) {
	ctx := context.Background()
	const assetType = apigen.CoreEntityType_CORE_ENTITY_ASSET
	header := apigen.MutationHeader{EntityType: assetType, Kind: pq.Create, EntityID: a.ID, Version: 1}
	if a.ID != 0 {
		md, err := s.Queries().MetadataOf(ctx, assetType, a.ID)
		if err != nil {
			return 0, err
		}
		header.Kind = pq.Update
		if md != nil {
			header.Version = md.Authorship.Version + 1
		}
	}
	m := apigen.Mutation{Header: header}
	m.Body.Payload = apigen.Some(apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Asset: &a}})
	receipt, err := s.Submit(ctx, state.Operation{
		Author: s.Self(), Group: apigen.OperationGroup_OPERATION_GROUP_ENTITY_WRITES, Mutations: []apigen.Mutation{m},
	}).Wait(ctx)
	if err != nil {
		return 0, err
	}
	return receipt.Applied[0].Mutation.EntityID(), nil
}

// StateStatuses states statuses of instances as a node does: one write of
// the operation group of instance statuses, authored by the node.
func StateStatuses(s *state.Engine, nodeID uint64, statuses ...apigen.StatusVersion) error {
	ms := make([]apigen.Mutation, len(statuses))
	for i := range statuses {
		ms[i] = apigen.InstanceStatusMutationOf(statuses[i].Version, statuses[i].Status)
	}
	_, err := s.Submit(context.Background(), state.Operation{
		Author: apigen.NodeAuthor(nodeID), Group: apigen.OperationGroup_OPERATION_GROUP_INSTANCE_STATUSES, Mutations: ms,
	}).Wait(context.Background())
	return err
}

// AcmeReport states a report of a node on an ACME issuance attempt: the
// attempt as the state holds it with what change makes of it, as the
// version after the one the state holds.
func AcmeReport(s *state.Engine, nodeID, attemptID uint64, change func(*apigen.AcmeIssuanceAttempt)) error {
	ctx := context.Background()
	row, err := s.Queries().GetAcmeIssuanceAttempt(ctx, attemptID)
	if err != nil {
		panic(err)
	}
	attempt := row.Value
	change(&attempt)
	_, err = s.Submit(ctx, state.Operation{
		Author: apigen.NodeAuthor(nodeID), Group: apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_REPORT,
		Mutations: []apigen.Mutation{apigen.AcmeIssuanceAttemptUpdateOf(row.Meta.Authorship.Version+1, attempt)},
	}).Wait(ctx)
	return err
}

// FailAcmeAttempt states the failure of an ACME issuance attempt as its
// initiator, with the retry time the delay of its number gives.
func FailAcmeAttempt(s *state.Engine, attemptID uint64, reason string) error {
	row, err := s.Queries().GetAcmeIssuanceAttempt(context.Background(), attemptID)
	if err != nil {
		panic(err)
	}
	return AcmeReport(s, row.Value.Initiator, attemptID, func(a *apigen.AcmeIssuanceAttempt) {
		a.State = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_FAILED
		a.Failure = apigen.Some(apigen.AcmeIssuanceFailure{Reason: reason, RetryAfter: time.UnixMilli(row.Meta.Acceptance.Time).Add(apigen.AcmeRetryDelay(a.Attempt))})
	})
}

// Certificate makes a self-signed certificate of a hostname and the key of
// it, each as PEM.
func Certificate(hostname string, notBefore, notAfter time.Time) (chainPEM, keyPEM []byte) {
	key, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		panic(err)
	}
	template := &x509.Certificate{SerialNumber: big.NewInt(time.Now().UnixNano()), Subject: pkix.Name{CommonName: hostname}, DNSNames: []string{hostname}, NotBefore: notBefore, NotAfter: notAfter}
	der, err := x509.CreateCertificate(rand.Reader, template, template, &key.PublicKey, key)
	if err != nil {
		panic(err)
	}
	keyDER, err := x509.MarshalECPrivateKey(key)
	if err != nil {
		panic(err)
	}
	return pem.EncodeToMemory(&pem.Block{Type: "CERTIFICATE", Bytes: der}), pem.EncodeToMemory(&pem.Block{Type: "EC PRIVATE KEY", Bytes: keyDER})
}

// SealInTheClear gives the engine a seal that keeps the value a write
// states as it is, for a test with no secrets store.
func SealInTheClear(s *state.Engine) {
	s.SetSecretSealer(func(_ uint64, value []byte) (apigen.SealedSecret, bool) {
		return apigen.SealedSecret{SmkVersion: 1, Ciphertext: slices.Clone(value), Nonce: []byte{1}}, true
	})
	s.SetSecretResealer(func(sealed apigen.SealedSecret, _, _ uint64) (apigen.SealedSecret, error) {
		return sealed, nil
	})
}

// AcmeCertificateWrite is the write a node states of the certificate of an
// ACME issuance attempt: the internal secret of the hostname with the chain
// and the key as its value, created when no attempt of the hostname is
// issued and given its next value version otherwise, and the attempt as
// issued at the version after the one the state holds.
func AcmeCertificateWrite(s *state.Engine, attemptID uint64, chainPEM, keyPEM []byte) []apigen.Mutation {
	ctx := context.Background()
	row, err := s.Queries().GetAcmeIssuanceAttempt(ctx, attemptID)
	if err != nil {
		panic(err)
	}
	attempt := row.Value
	block, _ := pem.Decode(chainPEM)
	leaf, err := x509.ParseCertificate(block.Bytes)
	if err != nil {
		panic(err)
	}
	secret := apigen.Secret{Fs: apigen.SecretFs{Key: laws.AcmeCertificateSecretName(attempt.Hostname)}, Value: slices.Concat(chainPEM, []byte("\n"), keyPEM)}
	kind, ref := apigen.MutationKind_MUTATION_KIND_CREATE, apigen.SecretRef{SecretID: apigen.PlaceholderID(0), Version: 1}
	existing, err := s.Queries().AcmeIssuanceAttemptsOfHostname(ctx, attempt.Hostname)
	if err != nil {
		panic(err)
	}
	var last uint64
	for _, other := range existing {
		if other.Value.State == apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_ISSUED && other.AttemptID > last {
			last = other.AttemptID
			held := other.Value.Certificate.Value.Secret
			secret.ID = held.SecretID
			kind, ref = apigen.MutationKind_MUTATION_KIND_UPDATE, apigen.SecretRef{SecretID: held.SecretID, Version: held.Version + 1}
		}
	}
	attempt.State = apigen.AcmeIssuanceState_ACME_ISSUANCE_STATE_ISSUED
	attempt.Certificate = apigen.Some(apigen.AcmeIssuedCertificate{Secret: ref, NotAfter: leaf.NotAfter, NotBefore: leaf.NotBefore})
	return []apigen.Mutation{
		apigen.SecretValueMutationOf(kind, ref.Version, secret),
		apigen.AcmeIssuanceAttemptUpdateOf(row.Meta.Authorship.Version+1, attempt),
	}
}

// AcmeCertificate states the certificate of an ACME issuance attempt as a
// node.
func AcmeCertificate(s *state.Engine, nodeID, attemptID uint64, chainPEM, keyPEM []byte) error {
	ctx := context.Background()
	_, err := s.Submit(ctx, state.Operation{
		Author: apigen.NodeAuthor(nodeID), Group: apigen.OperationGroup_OPERATION_GROUP_ACME_ATTEMPT_CERTIFICATE,
		Mutations: AcmeCertificateWrite(s, attemptID, chainPEM, keyPEM),
	}).Wait(ctx)
	return err
}

// SecretValueWrite is the mutation that states the value of a secret, as
// its author builds it from the state: the create of a secret that states no
// id, and otherwise an update of the secret at the version after the one it
// is at, with the key and the directory it holds.
func SecretValueWrite(s *state.Engine, secret apigen.Secret, value []byte) apigen.Mutation {
	secret.Value, secret.Sealed = value, apigen.Maybe[apigen.SealedSecret]{}
	if secret.ID == 0 {
		return apigen.SecretValueMutationOf(apigen.MutationKind_MUTATION_KIND_CREATE, 1, secret)
	}
	row, err := s.Queries().GetSecretRowByID(context.Background(), secret.ID)
	if err != nil {
		panic(err)
	}
	held := pq.SecretEntity(row, pq.SecretVersionRow{})
	secret.Fs, secret.SpaceID = held.Fs, held.SpaceID
	return apigen.SecretValueMutationOf(apigen.MutationKind_MUTATION_KIND_UPDATE, row.Meta.Authorship.Version+1, secret)
}

// SecretPlacementWrite is the mutation that states the place of a secret:
// the secret as the state holds it with what change makes of its key and its
// directory, and with no value.
func SecretPlacementWrite(s *state.Engine, id uint64, change func(*apigen.SecretFs)) apigen.Mutation {
	row, err := s.Queries().GetSecretRowByID(context.Background(), id)
	if err != nil {
		panic(err)
	}
	secret := pq.SecretEntity(row, pq.SecretVersionRow{})
	secret.ID, secret.Sealed = id, apigen.Maybe[apigen.SealedSecret]{}
	change(&secret.Fs)
	return apigen.SecretValueMutationOf(apigen.MutationKind_MUTATION_KIND_UPDATE, row.Meta.Authorship.Version+1, secret)
}

// StateSecretValue states the value of a secret as author, with the updates
// of deployments made in the same write.
func StateSecretValue(s *state.Engine, author apigen.Author, secret apigen.Secret, value []byte, deployments ...apigen.Mutation) (*state.Receipt, error) {
	ctx := context.Background()
	return s.Submit(ctx, state.Operation{
		Author: author, Group: apigen.OperationGroup_OPERATION_GROUP_SECRET_VALUE,
		Mutations: append([]apigen.Mutation{SecretValueWrite(s, secret, value)}, deployments...),
	}).Wait(ctx)
}

// PlaceSecret states the place of a secret as author.
func PlaceSecret(s *state.Engine, author apigen.Author, id uint64, change func(*apigen.SecretFs)) error {
	ctx := context.Background()
	_, err := s.Submit(ctx, state.Operation{
		Author: author, Group: apigen.OperationGroup_OPERATION_GROUP_SECRET_PLACEMENT,
		Mutations: []apigen.Mutation{SecretPlacementWrite(s, id, change)},
	}).Wait(ctx)
	return err
}

// WriteStatus states the next status of an instance as the node that runs
// it: f changes the latest status and reports whether it is written. An
// instance that is finalised or does not exist is left alone.
func WriteStatus(s *state.Engine, instanceID uint64, f func(*apigen.InstanceStatus) bool) {
	ctx := context.Background()
	inst, err := s.Queries().GetInstance(ctx, instanceID)
	if errors.Is(err, sql.ErrNoRows) || err == nil && inst.Value.State == apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED {
		return
	}
	if err != nil {
		panic(err)
	}
	current, err := s.Queries().GetLatestInstanceStatus(ctx, instanceID)
	if errors.Is(err, sql.ErrNoRows) {
		current = &apigen.InstanceStatus{}
	} else if err != nil {
		panic(err)
	}
	current.InstanceID = instanceID
	if !f(current) {
		return
	}
	current.InstanceID = instanceID
	held, err := s.Queries().StatusVersion(ctx, apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, instanceID)
	if err != nil {
		panic(err)
	}
	if err := StateStatuses(s, inst.Value.NodeID, apigen.StatusVersion{Version: held + 1, Status: *current}); err != nil {
		panic(fmt.Sprintf("write instance status: %v", err))
	}
}

// ViewedUpdate is the update of an entity as a viewer states it: the entity
// as the state holds it, without the fields no viewer receives, with what
// change makes of it, at the next version. An id the state does not hold is
// stated with another entity of the type.
func ViewedUpdate(s *state.Engine, t apigen.CoreEntityType, id uint64, change func(*apigen.CoreEntityValueOneof)) apigen.Mutation {
	rows, err := s.Queries().SnapshotOf(context.Background(), t)
	if err != nil {
		panic(err)
	}
	var held *apigen.EntityRow
	for _, row := range rows {
		if !row.Deleted && (held == nil || row.ID == id) {
			held = row
		}
	}
	if held == nil {
		panic(fmt.Sprintf("the state holds no entity of the type %v", t))
	}
	e, err := apigen.DecodeCoreEntity(held.Entity.EncodeUnchecked())
	if err != nil {
		panic(err)
	}
	e.ClearHidden()
	pq.StampEntityID(e, id)
	change(&e.Value)
	m := apigen.UpdateMutationOf(t, id, *e)
	m.Header.Version = held.Metadata.Authorship.Version + 1
	return m
}

// ViewedUpdateBy submits one viewed update as author.
func ViewedUpdateBy(s *state.Engine, author apigen.Author, t apigen.CoreEntityType, id uint64, change func(*apigen.CoreEntityValueOneof)) (*state.Receipt, error) {
	ctx := context.Background()
	return s.Submit(ctx, state.Operation{
		Author: author, Group: apigen.OperationGroup_OPERATION_GROUP_VIEWED_UPDATES,
		Mutations: []apigen.Mutation{ViewedUpdate(s, t, id, change)},
	}).Wait(ctx)
}
