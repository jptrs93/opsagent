package webuihandler

import (
	"context"
	"errors"
	"slices"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// statedCase is a write of a move that the primary refuses: change is made
// to the mutations of the whole move.
type statedCase struct {
	name   string
	change func(ms []apigen.Mutation) []apigen.Mutation
	want   error
}

func without(i int) func([]apigen.Mutation) []apigen.Mutation {
	return func(ms []apigen.Mutation) []apigen.Mutation { return slices.Delete(ms, i, i+1) }
}

func at(i int, change func(m *apigen.Mutation)) func([]apigen.Mutation) []apigen.Mutation {
	return func(ms []apigen.Mutation) []apigen.Mutation {
		if i < 0 {
			i += len(ms)
		}
		change(&ms[i])
		return ms
	}
}

func versionMoved(by int) func(m *apigen.Mutation) {
	return func(m *apigen.Mutation) { m.Header.Version = uint32(int(m.Header.Version) + by) }
}

// malformedMoves is the writes that are not the shape of a move, whatever
// the type of the entity it moves.
func malformedMoves() []statedCase {
	return []statedCase{
		{"the clone alone", func(ms []apigen.Mutation) []apigen.Mutation { return ms[:1] }, state.MoveMalformedErr},
		{"no clone", without(0), state.MoveMalformedErr},
		{"no delete", func(ms []apigen.Mutation) []apigen.Mutation { return ms[:len(ms)-1] }, state.MoveMalformedErr},
		{"the delete before a referrer", func(ms []apigen.Mutation) []apigen.Mutation {
			last := len(ms) - 1
			ms[1], ms[last] = ms[last], ms[1]
			return ms
		}, state.MoveMalformedErr},
		{"a create in place of the clone", at(0, func(m *apigen.Mutation) { m.Header.Kind = pq.Create }), state.MoveMalformedErr},
		{"a clone that states an id", at(0, func(m *apigen.Mutation) { m.Header.EntityID = 999 }), state.MoveMalformedErr},
		{"a clone that states no source", at(0, func(m *apigen.Mutation) { m.Header.SourceID = 0 }), state.MoveMalformedErr},
		{"a clone with no body", at(0, func(m *apigen.Mutation) { m.Body.Payload = apigen.Maybe[apigen.CoreEntity]{} }), state.MoveMalformedErr},
		{"a delete of another entity", at(-1, func(m *apigen.Mutation) { m.Header.EntityID++ }), state.MoveMalformedErr},
		{"a create among the referrers", at(1, func(m *apigen.Mutation) { m.Header.Kind = pq.Create }), state.MoveMalformedErr},
		{"a referrer that is a space", at(1, func(m *apigen.Mutation) {
			*m = writeMutationOf(pq.Update, spaceEntity, nodes.DefaultSpaceID, 2, apigen.CoreEntityValueOneof{Space: &apigen.Space{ID: nodes.DefaultSpaceID, Name: "renamed"}})
		}), state.MoveMalformedErr},
	}
}

// assertStatedMove runs each refused case against the mutations whole
// returns, checks that none wrote, then writes the move whole and checks its
// receipt and the group its event states in the log. It returns the receipt.
func assertStatedMove(t *testing.T, h *Handler, ctx apigen.Context, group apigen.OperationGroup, whole func() []apigen.Mutation, cases []statedCase, touched ...apigen.EntityRef) *apigen.BlockFrame {
	t.Helper()
	before := lastBlockSeq(t, h)
	for _, c := range cases {
		if _, err := h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: group, Mutations: c.change(whole())}); !errors.Is(err, c.want) {
			t.Fatalf("%s: err = %v, want %v", c.name, err, c.want)
		}
	}
	if _, err := h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: whole()}); !errors.Is(err, WriteNotWritableErr) {
		t.Fatalf("the mutations of a move in the group of entity writes: err = %v, want %v", err, WriteNotWritableErr)
	}
	if after := lastBlockSeq(t, h); after != before {
		t.Fatalf("refused moves wrote: block %d, was %d", after, before)
	}

	ms := whole()
	source, _ := ms[0].SourceID()
	frame, err := h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: group, Mutations: ms})
	if err != nil {
		t.Fatalf("the move as the primary derives it: %v", err)
	}
	clone := movedLeaf(frame, ms[0].Type())
	if clone == nil || clone.place.EntityID == source || clone.place.Version != 1 {
		t.Fatalf("the receipt holds the clone %+v, want a new entity at version 1", clone)
	}
	type holder struct {
		t  apigen.CoreEntityType
		id uint64
	}
	held := map[holder]bool{}
	for _, leaf := range leavesOfFrame(frame) {
		held[holder{leaf.place.EntityType, leaf.place.EntityID}] = true
	}
	for _, ref := range touched {
		if !held[holder{ref.EntityType, ref.EntityID}] {
			t.Fatalf("the receipt holds %v, want %v %d among them", held, ref.EntityType, ref.EntityID)
		}
	}
	if held[holder{ms[0].Type(), source}] || len(held) != len(touched)+1 {
		t.Fatalf("the receipt holds %v, want the clone and the %d referrers and not the source", held, len(touched))
	}

	blocks, err := h.Queries.Blocks(t.Context(), before, lastBlockSeq(t, h))
	if err != nil || len(blocks) != 1 || len(blocks[0].Core.Value.Events) == 0 {
		t.Fatalf("blocks of the move: %+v, %v", blocks, err)
	}
	event := blocks[0].Core.Value.Events[0]
	if event.Header.OperationGroupID != group || len(event.Mutations) != len(ms) {
		t.Fatalf("the event of the move states group %v with %d mutations, want %v with %d", event.Header.OperationGroupID, len(event.Mutations), group, len(ms))
	}
	if err := h.Queries.VerifyLog(t.Context()); err != nil {
		t.Fatal(err)
	}
	return frame
}

func TestAStatedDeploymentMoveIsTheMoveThePrimaryDerives(t *testing.T) {
	h, _ := newAuthTestHandler(t)
	ctx := apigen.Context{Ctx: context.Background()}
	team, other := mustSpace(t, h, "team"), mustSpace(t, h, "other")
	global := nodes.DefaultSpaceID
	ensureTestNode(h.Store, "node1", "node1")

	sourceSpec := remoteDeploymentSpec("db", virtualNetworking())
	source := createTestDeployment(h.Store, "node1", team.ID, "db", &sourceSpec)
	clientSpec := remoteDeploymentSpec("client", virtualNetworking())
	clientSpec.Workload.Value.Container.Runtime.EnvVars = map[string]apigen.EnvVar{"DB_ADDR": addressEnv(source.Deployment.ID, team.ID)}
	client := createTestDeployment(h.Store, "node1", team.ID, "client", &clientSpec)
	policy, err := h.networkPoliciesCreate(ctx, &apigen.NetworkPolicy{
		Action: apigen.NetworkPolicyAction_NETWORK_POLICY_ACTION_ALLOW, Source: spacePeer(other.ID), Destination: deploymentPeer(source.Deployment.ID),
	})
	if err != nil {
		t.Fatalf("create network policy: %v", err)
	}
	// The mutations are the clone, the update of the client, the update of
	// the policy and the delete of the source.
	listedDeployments, listedPolicies := moveReferrers(t, h, ctx, deploymentType, source.Deployment.ID, global)
	whole := func() []apigen.Mutation {
		return h.deploymentMoveMutations(&deploymentMoveRequest{
			DeploymentID: source.Deployment.ID, SpaceID: global, ReferencingDeployments: listedDeployments, ReferencingNetworkPolicies: listedPolicies,
		})
	}
	if ms := whole(); len(ms) != 4 || ms[1].EntityID() != client.Deployment.ID || ms[2].Type() != networkPolicyEntity {
		t.Fatalf("the stated move = %+v, want the clone, the client, the policy and the delete", ms)
	}
	deployment := func(m *apigen.Mutation) *apigen.Deployment { return m.Entity().Value.Deployment }

	cases := append(malformedMoves(),
		statedCase{"a referring deployment left out", without(1), ReferencingDeploymentsChangedErr},
		statedCase{"a referring policy left out", without(2), deployrules.ReferencingPoliciesChangedErr},
		statedCase{"a clone with another name", at(0, func(m *apigen.Mutation) { deployment(m).Name = "renamed" }), state.MoveMutationsDifferErr},
		statedCase{"a clone on a volume of its own", at(0, func(m *apigen.Mutation) { deployment(m).VolumeID = apigen.Maybe[uint64]{} }), state.MoveMutationsDifferErr},
		statedCase{"a clone with another image", at(0, func(m *apigen.Mutation) {
			deployment(m).Spec.Container().Source.Value.RemoteImage.Image = "other"
		}), state.MoveMutationsDifferErr},
		statedCase{"a referrer that still names the source", at(1, func(m *apigen.Mutation) {
			deployment(m).Spec.Container().Runtime.EnvVars["DB_ADDR"] = addressEnv(source.Deployment.ID, team.ID)
		}), state.MoveMutationsDifferErr},
		statedCase{"a referrer with a change of its own", at(1, func(m *apigen.Mutation) {
			deployment(m).Spec.Container().Runtime.EnvVars["EXTRA"] = addressEnv(apigen.PlaceholderID(0), global)
		}), state.MoveMutationsDifferErr},
		statedCase{"a referrer that names the clone in the space of the source", at(1, func(m *apigen.Mutation) {
			deployment(m).Spec.Container().Runtime.EnvVars["DB_ADDR"] = addressEnv(apigen.PlaceholderID(0), team.ID)
		}), state.MoveMutationsDifferErr},
		statedCase{"a policy that still names the source", at(2, func(m *apigen.Mutation) {
			m.Entity().Value.NetworkPolicy.Destination = deploymentPeer(source.Deployment.ID)
		}), state.MoveMutationsDifferErr},
		statedCase{"a policy with a change of its own", at(2, func(m *apigen.Mutation) {
			m.Entity().Value.NetworkPolicy.Source = spacePeer(team.ID)
		}), state.MoveMutationsDifferErr},
		statedCase{"a delete with a body", func(ms []apigen.Mutation) []apigen.Mutation {
			ms[3].Body.Payload = ms[0].Body.Payload
			return ms
		}, state.MoveMutationsDifferErr},
		statedCase{"a clone at version 2", at(0, versionMoved(1)), WriteVersionConflictErr},
		statedCase{"a referring deployment at the version it is at", at(1, versionMoved(-1)), WriteVersionConflictErr},
		statedCase{"a referring deployment two versions on", at(1, versionMoved(1)), WriteVersionConflictErr},
		statedCase{"a referring policy at the version it is at", at(2, versionMoved(-1)), WriteVersionConflictErr},
		statedCase{"the source at the version it is at", at(3, versionMoved(-1)), WriteVersionConflictErr},
		statedCase{"the source two versions on", at(3, versionMoved(1)), WriteVersionConflictErr},
	)
	plain, err := h.plainValuesCreate(ctx, team.ID, 0, "level", "info")
	if err != nil {
		t.Fatal(err)
	}
	if _, err := h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: deploymentMoves, Mutations: h.plainValueMoveMutations(&plainValueMoveRequest{
		PlainValueID: plain.PlainValueID, SpaceID: optID(global),
	})}); !errors.Is(err, state.MoveMalformedErr) {
		t.Fatalf("the move of a plain value in the group of deployment moves: err = %v, want %v", err, state.MoveMalformedErr)
	}

	frame := assertStatedMove(t, h, ctx, deploymentMoves, whole, cases,
		entityRef(deploymentType, client.Deployment.ID), entityRef(policyType, policy.NetworkPolicyID))
	clone := deploymentOfLeaf(movedLeaf(frame, deploymentEntity))
	if clone.Deployment.SpaceID != global || clone.Deployment.VolumeID.Value != source.Deployment.ID {
		t.Fatalf("the clone = space %d on volume %+v, want space %d on the volume of the source", clone.Deployment.SpaceID, clone.Deployment.VolumeID, global)
	}
	if address := h.deploymentByID(client.Deployment.ID).Deployment.Spec.Container().Runtime.EnvVars["DB_ADDR"].Value.Address; address.DeploymentID != clone.Deployment.ID || address.SpaceID != global {
		t.Fatalf("the address of the client = %+v, want the clone %d in space %d: no placeholder is stored", address, clone.Deployment.ID, global)
	}
	stored, err := h.Queries.GetNetworkPolicy(ctx, policy.NetworkPolicyID)
	if err != nil || stored.Value.Destination.Target.Value.Deployment.DeploymentID != clone.Deployment.ID {
		t.Fatalf("the policy after the move = %+v, %v, want the clone %d as its destination", stored, err, clone.Deployment.ID)
	}
}

func TestAStatedValueMoveIsTheMoveThePrimaryDerives(t *testing.T) {
	h, user := newAssetTestHandler(t)
	ctx := testCtx(user)
	team := mustSpace(t, h, "team")
	global := nodes.DefaultSpaceID
	shelf := mustCreateDir(t, h, user, global, 0, "shelf")

	plain, err := h.plainValuesCreate(ctx, team.ID, 0, "level", "info")
	if err != nil {
		t.Fatalf("plain value create: %v", err)
	}
	asset, err := createTestAsset(h, ctx, "config.yaml", team.ID, 0, []byte("a: 1"))
	if err != nil {
		t.Fatalf("createTestAsset: %v", err)
	}
	spec := remoteDeploymentSpec("registry/web", virtualNetworking())
	spec.Workload.Value.Container.Runtime.EnvVars = map[string]apigen.EnvVar{"LEVEL": plainValueEnv(apigen.ValueRef{ID: plain.PlainValueID, Version: 1})}
	spec.Workload.Value.Container.Runtime.AssetMounts = []apigen.AssetMount{{
		Asset: assetRefOf(apigen.ValueRef{ID: asset.AssetID, Version: 1}), ContainerPath: "/etc/app.conf", Permission: apigen.FilePermission_FILE_PERMISSION_READ_ONLY,
	}}
	web := createTestDeployment(h.Store, "node1", team.ID, "web", &spec)
	runtime := func(m *apigen.Mutation) *apigen.ContainerRuntime {
		return &m.Entity().Value.Deployment.Spec.Container().Runtime
	}
	versions := []statedCase{
		{"a clone at version 2", at(0, versionMoved(1)), WriteVersionConflictErr},
		{"a referrer at the version it is at", at(1, versionMoved(-1)), WriteVersionConflictErr},
		{"a referrer two versions on", at(1, versionMoved(1)), WriteVersionConflictErr},
		{"the source at the version it is at", at(2, versionMoved(-1)), WriteVersionConflictErr},
		{"the source two versions on", at(2, versionMoved(1)), WriteVersionConflictErr},
		{"a referrer left out", without(1), ReferencingDeploymentsChangedErr},
		{"a delete with a body", func(ms []apigen.Mutation) []apigen.Mutation {
			ms[2].Body.Payload = ms[0].Body.Payload
			return ms
		}, state.MoveMutationsDifferErr},
	}

	plainMove := func() []apigen.Mutation {
		return h.plainValueMoveMutations(&plainValueMoveRequest{
			PlainValueID: plain.PlainValueID, VaultDirectoryID: optID(shelf.ID), SpaceID: optID(global),
			ReferencingDeployments: previewOf(t, h, ctx, plainValueType, plain.PlainValueID, global).ReferencingDeployments,
		})
	}
	if ms := plainMove(); len(ms) != 3 || ms[1].EntityID() != web.Deployment.ID {
		t.Fatalf("the stated move = %+v, want the clone, the referrer and the delete", ms)
	}
	if _, err := h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: assetMoves, Mutations: plainMove()}); !errors.Is(err, state.MoveMalformedErr) {
		t.Fatalf("the move of a plain value in the group of asset moves: err = %v, want %v", err, state.MoveMalformedErr)
	}
	level := func(m *apigen.Mutation) *apigen.PlainValueRef {
		return &runtime(m).EnvVars["LEVEL"].Value.PlainValue.PlainValue
	}
	frame := assertStatedMove(t, h, ctx, plainValueMoves, plainMove, slices.Concat(malformedMoves(), versions, []statedCase{
		{"a clone with another key", at(0, func(m *apigen.Mutation) { m.Entity().Value.PlainValue.Fs.Key = "renamed" }), state.MoveMutationsDifferErr},
		{"a clone with another value", at(0, func(m *apigen.Mutation) { m.Entity().Value.PlainValue.Value = "debug" }), state.MoveMutationsDifferErr},
		{"a referrer that still pins the source", at(1, func(m *apigen.Mutation) { level(m).PlainValueID = plain.PlainValueID }), state.MoveMutationsDifferErr},
		{"a referrer that pins another version of the clone", at(1, func(m *apigen.Mutation) { level(m).Version = 7 }), state.MoveMutationsDifferErr},
		{"a referrer with a change of its own", at(1, func(m *apigen.Mutation) { runtime(m).User = "1000" }), state.MoveMutationsDifferErr},
	}), entityRef(deploymentType, web.Deployment.ID))
	movedPlain := configOf(frame)
	if movedPlain.SpaceID() != global || idOf(movedPlain.Value.Fs.DirectoryID) != shelf.ID || movedPlain.Value.Value != "info" {
		t.Fatalf("the clone = %+v, want the value in directory %d of space %d", movedPlain.Value, shelf.ID, global)
	}
	if pin := h.deploymentByID(web.Deployment.ID).Deployment.Spec.Container().Runtime.EnvVars["LEVEL"].Value.PlainValue.PlainValue; pin.PlainValueID != movedPlain.PlainValueID || pin.Version != 1 {
		t.Fatalf("the pin of the referrer = %+v, want the clone %d at version 1: no placeholder is stored", pin, movedPlain.PlainValueID)
	}

	assetMove := func() []apigen.Mutation {
		return h.assetMoveMutations(&assetMoveRequest{
			AssetID: asset.AssetID, SpaceID: optID(global),
			ReferencingDeployments: previewOf(t, h, ctx, assetType, asset.AssetID, global).ReferencingDeployments,
		})
	}
	if _, err := h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: plainValueMoves, Mutations: assetMove()}); !errors.Is(err, state.MoveMalformedErr) {
		t.Fatalf("the move of an asset in the group of plain value moves: err = %v, want %v", err, state.MoveMalformedErr)
	}
	mount := func(m *apigen.Mutation) *apigen.AssetRef { return &runtime(m).AssetMounts[0].Asset }
	frame = assertStatedMove(t, h, ctx, assetMoves, assetMove, slices.Concat(malformedMoves(), versions, []statedCase{
		{"a clone with another key", at(0, func(m *apigen.Mutation) { m.Entity().Value.Asset.Fs.Key = "renamed" }), state.MoveMutationsDifferErr},
		{"a clone that names other content", at(0, func(m *apigen.Mutation) { m.Entity().Value.Asset.StorageKey += "x" }), state.MoveMutationsDifferErr},
		{"a clone of another size", at(0, func(m *apigen.Mutation) { m.Entity().Value.Asset.SizeBytes++ }), state.MoveMutationsDifferErr},
		{"a referrer that still mounts the source", at(1, func(m *apigen.Mutation) { mount(m).AssetID = asset.AssetID }), state.MoveMutationsDifferErr},
	}), entityRef(deploymentType, web.Deployment.ID))
	movedAsset := assetOf(frame)
	if movedAsset.SpaceID() != global || movedAsset.Value.StorageKey != asset.Value.StorageKey {
		t.Fatalf("the clone = %+v, want the content of the source in space %d", movedAsset.Value, global)
	}
	if got := h.deploymentByID(web.Deployment.ID).Deployment.Spec.Container().Runtime.AssetMounts[0].Asset; got.AssetID != movedAsset.AssetID || got.Version != 1 {
		t.Fatalf("the mount of the referrer = %+v, want the clone %d at version 1: no placeholder is stored", got, movedAsset.AssetID)
	}
}

func TestAStatedSecretMoveStatesNoValueAndThePrimarySealsTheClone(t *testing.T) {
	h, user := newAuthTestHandler(t)
	ctx := testCtx(user)
	team := mustSpace(t, h, "team")
	global := nodes.DefaultSpaceID
	shelf := mustCreateDir(t, h, user, global, 0, "shelf")

	secret, err := h.secretsCreate(ctx, &secretCreateRequest{Key: "token", Value: []byte("hunter2"), SpaceID: team.ID})
	if err != nil {
		t.Fatalf("secret create: %v", err)
	}
	spec := remoteDeploymentSpec("registry/web", virtualNetworking())
	spec.Workload.Value.Container.Runtime.EnvVars = map[string]apigen.EnvVar{"TOKEN": secretEnv(apigen.ValueRef{ID: secret.SecretID, Version: 1})}
	web := createTestDeployment(h.Store, "node1", team.ID, "web", &spec)

	move := func() []apigen.Mutation {
		return h.secretMoveMutations(&secretMoveRequest{
			SecretID: secret.SecretID, VaultDirectoryID: optID(shelf.ID), SpaceID: optID(global),
			ReferencingDeployments: previewOf(t, h, ctx, secretType, secret.SecretID, global).ReferencingDeployments,
		})
	}
	if ms := move(); len(ms) != 3 || ms[1].EntityID() != web.Deployment.ID {
		t.Fatalf("the stated move = %+v, want the clone, the referrer and the delete", ms)
	}
	if _, err := h.postWrite(ctx, &apigen.WriteRequest{OperationGroupID: plainValueMoves, Mutations: move()}); !errors.Is(err, state.MoveMalformedErr) {
		t.Fatalf("the move of a secret in the group of plain value moves: err = %v, want %v", err, state.MoveMalformedErr)
	}
	pin := func(m *apigen.Mutation) *apigen.SecretRef {
		return &m.Entity().Value.Deployment.Spec.Container().Runtime.EnvVars["TOKEN"].Value.Secret.Secret
	}
	frame := assertStatedMove(t, h, ctx, secretMoves, move, slices.Concat(malformedMoves(), []statedCase{
		{"a clone with another key", at(0, func(m *apigen.Mutation) { m.Entity().Value.Secret.Fs.Key = "renamed" }), state.MoveMutationsDifferErr},
		{"a clone that states a value", at(0, func(m *apigen.Mutation) { m.Entity().Value.Secret.Value = []byte("other") }), state.MoveMutationsDifferErr},
		{"a clone that states a sealed value", at(0, func(m *apigen.Mutation) {
			m.Entity().Value.Secret.Sealed = apigen.Some(apigen.SealedSecret{SmkVersion: 1, Ciphertext: []byte{1}, Nonce: []byte{1}})
		}), state.MoveMutationsDifferErr},
		{"a referrer that still pins the source", at(1, func(m *apigen.Mutation) { pin(m).SecretID = secret.SecretID }), state.MoveMutationsDifferErr},
		{"a referrer left out", without(1), ReferencingDeploymentsChangedErr},
	}), entityRef(deploymentType, web.Deployment.ID))
	moved := secretOf(frame)
	if moved.SpaceID() != global || idOf(moved.Value.Fs.DirectoryID) != shelf.ID || moved.Value.Fs.Key != "token" {
		t.Fatalf("the clone = %+v, want the secret in directory %d of space %d", moved.Value, shelf.ID, global)
	}
	if revealed, err := h.PostV1SecretsReveal(ctx, &apigen.SecretRevealRequest{SecretID: moved.SecretID, Version: 1}); err != nil || string(revealed.Value) != "hunter2" {
		t.Fatalf("the value of the clone = %q, %v, want the value of the source: the primary seals it again for the id of the clone", revealedValue(revealed), err)
	}
	if got := h.deploymentByID(web.Deployment.ID).Deployment.Spec.Container().Runtime.EnvVars["TOKEN"].Value.Secret.Secret; got.SecretID != moved.SecretID || got.Version != 1 {
		t.Fatalf("the pin of the referrer = %+v, want the clone %d at version 1: no placeholder is stored", got, moved.SecretID)
	}
}

func revealedValue(r *apigen.SecretRevealResponse) string {
	if r == nil {
		return ""
	}
	return string(r.Value)
}
