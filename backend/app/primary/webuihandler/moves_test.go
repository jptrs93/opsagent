package webuihandler

import (
	"context"
	"errors"
	"slices"
	"strings"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/networkpolicies"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

const (
	deploymentType = apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT
	secretType     = apigen.CoreEntityType_CORE_ENTITY_SECRET
	plainValueType = apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE
	assetType      = apigen.CoreEntityType_CORE_ENTITY_ASSET
	policyType     = apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY
)

func mustSpace(t *testing.T, h *Handler, name string) *apigen.Space {
	t.Helper()
	space, err := nodes.CreateSpace(h.Store, name, h.Store.Self())
	if err != nil {
		t.Fatalf("CreateSpace: %v", err)
	}
	return space
}

// watchCommits returns a function that answers the next commit the store
// publishes.
func watchCommits(t *testing.T, h *Handler) func() *apigen.Block {
	t.Helper()
	sub, unsubscribe := state.SubscribeBlocks(h.Store)
	t.Cleanup(unsubscribe)
	return func() *apigen.Block {
		t.Helper()
		select {
		case block := <-sub:
			return block
		case <-time.After(3 * time.Second):
			t.Fatal("no commit was published")
			return nil
		}
	}
}

func entityRef(t apigen.CoreEntityType, id uint64) apigen.EntityRef {
	return apigen.EntityRef{EntityType: t, EntityID: id}
}

// assertMoveCommit checks the one commit of a move, as it was published and
// as the log holds it: the clone made from its source, an update of each
// rewritten referrer, and the delete of the source. The projection tree and
// a rebuild from the log must agree with the tables after it.
func assertMoveCommit(t *testing.T, h *Handler, block *apigen.Block, typ apigen.CoreEntityType, source, clone uint64, rewritten ...apigen.EntityRef) {
	t.Helper()
	statetest.AssertBlockMatchesLog(t, h.Store, block)
	logged, err := h.Store.Queries().Blocks(context.Background(), block.BlockSeq-1, block.BlockSeq)
	if err != nil || len(logged) != 1 {
		t.Fatalf("the log holds %d blocks for block %d: %v", len(logged), block.BlockSeq, err)
	}
	for which, b := range map[string]*apigen.Block{"published": block, "logged": logged[0]} {
		ms := slices.Collect(b.Mutations())
		if len(ms) != len(rewritten)+2 {
			t.Fatalf("%s: the move wrote %d mutations, want the clone, %d rewrites and the delete: %+v", which, len(ms), len(rewritten), ms)
		}
		first, last := ms[0], ms[len(ms)-1]
		if from, ok := first.SourceID(); first.Kind() != apigen.MutationKind_MUTATION_KIND_CLONE || !ok || from != source || first.Type() != typ || first.EntityID() != clone {
			t.Fatalf("%s: first mutation = %+v, want the clone %d made from %d", which, first, clone, source)
		}
		if last.Kind() != apigen.MutationKind_MUTATION_KIND_DELETE || last.Type() != typ || last.EntityID() != source {
			t.Fatalf("%s: last mutation = %+v, want the delete of %d", which, last, source)
		}
		for i, ref := range rewritten {
			if m := ms[i+1]; m.Kind() != apigen.MutationKind_MUTATION_KIND_UPDATE || m.Type() != ref.EntityType || m.EntityID() != ref.EntityID {
				t.Fatalf("%s: mutation %d = %+v, want the update of %v %d", which, i+1, m, ref.EntityType, ref.EntityID)
			}
		}
	}
	statetest.AssertRebuildReproducesSnapshot(t, h.Store.Queries())
}

func previewOf(t *testing.T, h *Handler, ctx apigen.Context, typ apigen.CoreEntityType, id, spaceID uint64) *apigen.MovePreview {
	t.Helper()
	preview, err := h.PostV1MovesPreview(ctx, &apigen.MovePreviewRequest{EntityType: typ, EntityID: id, SpaceID: spaceID})
	if err != nil {
		t.Fatalf("move preview: %v", err)
	}
	return preview
}

func sameSeqs(a, b []apigen.DeploymentExpectedBlockSeq) bool {
	return slices.EqualFunc(a, b, func(x, y apigen.DeploymentExpectedBlockSeq) bool {
		return x.DeploymentID == y.DeploymentID && x.ExpectedBlockSeq == y.ExpectedBlockSeq
	})
}

func refusalCodes(preview *apigen.MovePreview) []string {
	codes := []string{}
	for _, refusal := range preview.Refusals {
		codes = append(codes, refusal.Code)
	}
	return codes
}

func refusedWith(t *testing.T, preview *apigen.MovePreview, want apigen.ApiErr, entities ...uint64) {
	t.Helper()
	for _, refusal := range preview.Refusals {
		if refusal.Code != want.InternalErr {
			continue
		}
		got := []uint64{}
		for _, entity := range refusal.Entities {
			got = append(got, entity.EntityID)
		}
		if !slices.Equal(got, append([]uint64{}, entities...)) {
			t.Fatalf("refusal %s names %v, want %v", refusal.Code, got, entities)
		}
		return
	}
	t.Fatalf("refusals = %v, want %s", refusalCodes(preview), want.InternalErr)
}

func liveLeaf(t *testing.T, h *Handler, nodeID uint64) []apigen.LiveDeployment {
	t.Helper()
	leaf, ok := h.Store.Projection().Tree().Leaf(projection.Path{projection.BranchNodeExclusive, nodeID, projection.NodeLive})
	if !ok {
		return nil
	}
	list, err := apigen.DecodeNodeDeployments(leaf)
	if err != nil {
		t.Fatalf("decode live leaf: %v", err)
	}
	return list.Live
}

func holds(live []apigen.LiveDeployment, deploymentID, volumeID uint64) bool {
	return slices.ContainsFunc(live, func(l apigen.LiveDeployment) bool { return l.DeploymentID == deploymentID && l.VolumeID == volumeID })
}

func TestDeploymentMoveIsACloneTheRewritesAndTheDeleteInOneCommit(t *testing.T) {
	h, _ := newAuthTestHandler(t)
	ctx := apigen.Context{Ctx: context.Background()}
	team, other := mustSpace(t, h, "team"), mustSpace(t, h, "other")
	global := nodes.DefaultSpaceID
	node := ensureTestNode(h.Store, "node1", "node1")

	sourceSpec := remoteDeploymentSpec("db", virtualNetworking())
	source := createTestDeployment(h.Store, "node1", team.ID, "db", &sourceSpec)
	clientSpec := remoteDeploymentSpec("client", virtualNetworking())
	clientSpec.Workload.Value.Container.Runtime.EnvVars = map[string]apigen.EnvVar{"DB_ADDR": addressEnv(source.Deployment.ID, team.ID)}
	client := createTestDeployment(h.Store, "node1", team.ID, "client", &clientSpec)
	mounterSpec := crossMountSpec("backup", source.Deployment.ID)
	mounter := createTestDeployment(h.Store, "node1", team.ID, "backup", &mounterSpec)
	policy, err := h.networkPoliciesCreate(ctx, &apigen.NetworkPolicyCreateRequest{
		Action: apigen.NetworkPolicyAction_NETWORK_POLICY_ACTION_ALLOW, Source: spacePeer(other.ID), Destination: deploymentPeer(source.Deployment.ID),
	})
	if err != nil {
		t.Fatalf("create network policy: %v", err)
	}

	if got := liveLeaf(t, h, node.ID); !holds(got, source.Deployment.ID, source.Deployment.ID) {
		t.Fatalf("live leaf before the move = %+v, want the source on its own volume", got)
	}

	preview := previewOf(t, h, ctx, deploymentType, source.Deployment.ID, global)
	if len(preview.Refusals) != 0 {
		t.Fatalf("preview refusals = %+v", preview.Refusals)
	}
	wantDeployments := []apigen.DeploymentExpectedBlockSeq{
		{DeploymentID: client.Deployment.ID, ExpectedBlockSeq: client.BlockSeq()},
		{DeploymentID: mounter.Deployment.ID, ExpectedBlockSeq: mounter.BlockSeq()},
	}
	if !sameSeqs(preview.ReferencingDeployments, wantDeployments) {
		t.Fatalf("preview deployments = %+v, want %+v", preview.ReferencingDeployments, wantDeployments)
	}
	if len(preview.ReferencingNetworkPolicies) != 1 || preview.ReferencingNetworkPolicies[0].NetworkPolicyID != policy.NetworkPolicyID || preview.ReferencingNetworkPolicies[0].ExpectedBlockSeq != policy.Meta.BlockSeq() {
		t.Fatalf("preview policies = %+v, want policy %d at block %d", preview.ReferencingNetworkPolicies, policy.NetworkPolicyID, policy.Meta.BlockSeq())
	}
	before := lastBlockSeq(t, h)
	if again := previewOf(t, h, ctx, deploymentType, source.Deployment.ID, global); !sameSeqs(again.ReferencingDeployments, wantDeployments) || lastBlockSeq(t, h) != before {
		t.Fatalf("a second preview answered %+v at block %d, want the same referrers and no write past block %d", again.ReferencingDeployments, lastBlockSeq(t, h), before)
	}
	afterPreviews, err := h.deploymentsCreate(ctx, &apigen.DeploymentCreateRequest{
		Name: "after-preview", SpaceID: global, Scheduling: apigen.DedicatedScheduling(false, node.ID), Spec: remoteDeploymentSpec("nginx", virtualNetworking()),
	})
	if err != nil || afterPreviews.Deployment.ID != mounter.Deployment.ID+1 {
		t.Fatalf("a create after two previews = %+v, %v, want the id after %d: a preview takes no id", afterPreviews, err, mounter.Deployment.ID)
	}
	before = lastBlockSeq(t, h)

	for name, req := range map[string]*apigen.DeploymentMoveRequest{
		"no list":        {DeploymentID: source.Deployment.ID, SpaceID: global},
		"a missing item": {DeploymentID: source.Deployment.ID, SpaceID: global, ReferencingDeployments: wantDeployments[:1], ReferencingNetworkPolicies: preview.ReferencingNetworkPolicies},
		"a stale block": {DeploymentID: source.Deployment.ID, SpaceID: global, ReferencingNetworkPolicies: preview.ReferencingNetworkPolicies, ReferencingDeployments: []apigen.DeploymentExpectedBlockSeq{
			{DeploymentID: client.Deployment.ID, ExpectedBlockSeq: client.BlockSeq() - 1}, wantDeployments[1],
		}},
	} {
		if _, err := h.deploymentsMove(ctx, req); !errors.Is(err, ReferencingDeploymentsChangedErr) {
			t.Fatalf("%s: err = %v, want %v", name, err, ReferencingDeploymentsChangedErr)
		}
	}
	if _, err := h.deploymentsMove(ctx, &apigen.DeploymentMoveRequest{DeploymentID: source.Deployment.ID, SpaceID: global, ReferencingDeployments: wantDeployments}); !errors.Is(err, deployments.ReferencingPoliciesChangedErr) {
		t.Fatalf("no policy list: err = %v, want %v", err, deployments.ReferencingPoliciesChangedErr)
	}
	if after := lastBlockSeq(t, h); after != before {
		t.Fatalf("a refused move wrote: block %d, was %d", after, before)
	}

	next := watchCommits(t, h)
	moved, err := h.deploymentsMove(ctx, &apigen.DeploymentMoveRequest{
		DeploymentID: source.Deployment.ID, ExpectedBlockSeq: source.BlockSeq(), SpaceID: global,
		ReferencingDeployments: preview.ReferencingDeployments, ReferencingNetworkPolicies: preview.ReferencingNetworkPolicies,
	})
	if err != nil {
		t.Fatalf("move: %v", err)
	}
	update := next()
	clone := moved.Deployment.ID
	if clone != afterPreviews.Deployment.ID+1 {
		t.Fatalf("the clone is deployment %d, want the id after %d: a refused move takes no id", clone, afterPreviews.Deployment.ID)
	}
	assertMoveCommit(t, h, update, deploymentType, source.Deployment.ID, clone,
		entityRef(deploymentType, client.Deployment.ID), entityRef(deploymentType, mounter.Deployment.ID), entityRef(policyType, policy.NetworkPolicyID))
	if clone == source.Deployment.ID || moved.Deployment.SpaceID != global || moved.Deployment.Name != "db" || moved.Version() != 1 {
		t.Fatalf("receipt = deployment %d %q in space %d at v%d, want a new id in space %d at v1", clone, moved.Deployment.Name, moved.Deployment.SpaceID, moved.Version(), global)
	}
	if !moved.Deployment.VolumeID.Present || moved.Deployment.VolumeID.Value != source.Deployment.ID {
		t.Fatalf("the clone holds volume %+v, want the source's volume %d", moved.Deployment.VolumeID, source.Deployment.ID)
	}
	if old := h.deploymentByID(source.Deployment.ID); old != nil {
		t.Fatalf("the source is still live after the move: %+v", old.Deployment)
	}

	rewritten := h.deploymentByID(client.Deployment.ID)
	if address := rewritten.Deployment.Spec.Container().Runtime.EnvVars["DB_ADDR"].Value.Address; address == nil || address.DeploymentID != clone || address.SpaceID != global {
		t.Fatalf("address after the move = %+v, want deployment %d in space %d", address, clone, global)
	}
	if rewritten.Version() != client.Version()+1 {
		t.Fatalf("rewritten referrer = v%d, want v%d", rewritten.Version(), client.Version()+1)
	}
	if mounts := h.deploymentByID(mounter.Deployment.ID).Deployment.Spec.Container().Runtime.CrossDeploymentMounts; len(mounts) != 1 || mounts[0].DeploymentID != clone {
		t.Fatalf("mounts after the move = %+v, want the clone %d", mounts, clone)
	}
	stored, err := h.Queries.GetNetworkPolicy(ctx, policy.NetworkPolicyID)
	if err != nil {
		t.Fatal(err)
	}
	if peer := stored.Value.Destination.Target.Value.Deployment; peer == nil || peer.DeploymentID != clone || stored.Value.Source.Target.Value.Space == nil {
		t.Fatalf("policy after the move = %+v, want the clone %d as its destination", stored.Value, clone)
	}

	live := liveLeaf(t, h, node.ID)
	if slices.ContainsFunc(live, func(l apigen.LiveDeployment) bool { return l.DeploymentID == source.Deployment.ID }) || !holds(live, clone, source.Deployment.ID) {
		t.Fatalf("live leaf after the move = %+v, want the pair of clone %d and volume %d and no pair of the source", live, clone, source.Deployment.ID)
	}

	second := previewOf(t, h, ctx, deploymentType, clone, other.ID)
	refusedWith(t, second, values.MoveReferencesOutsideSpaceErr, client.Deployment.ID, mounter.Deployment.ID)
	refusedWith(t, second, networkpolicies.RedundantErr, policy.NetworkPolicyID)
}

func TestASecondMoveKeepsTheFirstHoldersVolume(t *testing.T) {
	h, _ := newAuthTestHandler(t)
	ctx := apigen.Context{Ctx: context.Background()}
	team, other := mustSpace(t, h, "team"), mustSpace(t, h, "other")
	node := ensureTestNode(h.Store, "node1", "node1")
	spec := remoteDeploymentSpec("db", hostNetworking())
	source := createTestDeployment(h.Store, "node1", nodes.DefaultSpaceID, "db", &spec)

	first, err := h.deploymentsMove(ctx, &apigen.DeploymentMoveRequest{DeploymentID: source.Deployment.ID, SpaceID: team.ID})
	if err != nil {
		t.Fatalf("first move: %v", err)
	}
	second, err := h.deploymentsMove(ctx, &apigen.DeploymentMoveRequest{DeploymentID: first.Deployment.ID, SpaceID: other.ID})
	if err != nil {
		t.Fatalf("second move: %v", err)
	}
	if second.Deployment.ID == first.Deployment.ID || second.Deployment.VolumeID.Value != source.Deployment.ID || second.Deployment.ResolvedVolumeID() != source.Deployment.ID {
		t.Fatalf("second clone %d holds volume %+v, want the first holder's volume %d", second.Deployment.ID, second.Deployment.VolumeID, source.Deployment.ID)
	}
	if live := liveLeaf(t, h, node.ID); len(live) != 1 || !holds(live, second.Deployment.ID, source.Deployment.ID) {
		t.Fatalf("live leaf = %+v, want the second clone alone on volume %d", live, source.Deployment.ID)
	}
	if err := h.Store.CheckProjection(ctx); err != nil {
		t.Fatal(err)
	}
}

func TestDeploymentMoveRefusals(t *testing.T) {
	h, _ := newAuthTestHandler(t)
	ctx := apigen.Context{Ctx: context.Background()}
	team := mustSpace(t, h, "team")
	node := ensureTestNode(h.Store, "node1", "node1")
	spec := remoteDeploymentSpec("web", hostNetworking())
	stopped := createTestDeployment(h.Store, "node1", nodes.DefaultSpaceID, "web", &spec)
	running := statetest.MustCreateDeploymentForNode(h.Store, ctx, nodes.DefaultSpaceID, "running", node.ID, &spec)
	placed := createTestDeployment(h.Store, "node1", nodes.DefaultSpaceID, "placed", &spec)
	statetest.CreateInstance(h.Store, placed.Deployment.ID, placed.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	createTestDeployment(h.Store, "node1", team.ID, "web", &spec)
	system := createTestDeployment(h.Store, "node1", 0, "system", &spec)
	before := lastBlockSeq(t, h)

	for _, c := range []struct {
		name  string
		id    uint64
		space uint64
		want  apigen.ApiErr
	}{
		{"a running deployment", running.Deployment.ID, team.ID, deployments.MoveNotStoppedErr},
		{"a stopped deployment with a live instance", placed.Deployment.ID, team.ID, deployments.MoveNotStoppedErr},
		{"a name taken in the destination", stopped.Deployment.ID, team.ID, deployments.DuplicateErr},
		{"the space it is in", stopped.Deployment.ID, nodes.DefaultSpaceID, values.MoveSameSpaceErr},
		{"the system space", stopped.Deployment.ID, 0, deployments.MoveSystemSpaceErr},
		{"a space that does not exist", stopped.Deployment.ID, 999, values.MoveSpaceNotFoundErr},
		{"out of the system space", system.Deployment.ID, team.ID, deployments.MoveSystemDeploymentErr},
	} {
		if _, err := h.deploymentsMove(ctx, &apigen.DeploymentMoveRequest{DeploymentID: c.id, SpaceID: c.space}); !errors.Is(err, c.want) {
			t.Fatalf("%s: move err = %v, want %v", c.name, err, c.want)
		}
		refusedWith(t, previewOf(t, h, ctx, deploymentType, c.id, c.space), c.want)
	}
	if _, err := h.deploymentsMove(ctx, &apigen.DeploymentMoveRequest{DeploymentID: 999, SpaceID: team.ID}); !errors.Is(err, deployments.NotFoundErr) {
		t.Fatalf("an unknown deployment: err = %v, want %v", err, deployments.NotFoundErr)
	}
	if _, err := h.PostV1MovesPreview(ctx, &apigen.MovePreviewRequest{EntityType: deploymentType, EntityID: 999, SpaceID: team.ID}); !errors.Is(err, deployments.NotFoundErr) {
		t.Fatalf("a preview of an unknown deployment: err = %v, want %v", err, deployments.NotFoundErr)
	}
	if _, err := h.PostV1MovesPreview(ctx, &apigen.MovePreviewRequest{EntityType: policyType, EntityID: 1, SpaceID: team.ID}); !errors.Is(err, MovePreviewTypeErr) {
		t.Fatalf("a preview of a network policy: err = %v, want %v", err, MovePreviewTypeErr)
	}
	if _, err := h.deploymentsMove(ctx, &apigen.DeploymentMoveRequest{DeploymentID: stopped.Deployment.ID, ExpectedBlockSeq: stopped.BlockSeq() - 1, SpaceID: team.ID}); err == nil || !strings.Contains(err.Error(), "changed since it was loaded") {
		t.Fatalf("a stale expected block: err = %v", err)
	}
	if after := lastBlockSeq(t, h); after != before {
		t.Fatalf("refused moves wrote: block %d, was %d", after, before)
	}

	if _, err := h.deploymentsUpdate(ctx, &apigen.DeploymentUpdateRequest{
		DeploymentID: stopped.Deployment.ID, Update: apigen.DeploymentUpdateRequestUpdateOneof{VersionOnly: &apigen.VersionOnlyUpdate{TargetVersion: "1.30"}},
	}); err != nil {
		t.Fatalf("an update after refused moves: %v", err)
	}
}

func TestMovePermissions(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	admin, spaceop, viewer := enforceCtx(1, false), enforceCtx(2, false), enforceCtx(3, false)
	node := ensureTestNode(h.Store, "primary", "primary")
	global := nodes.DefaultSpaceID
	third := mustSpace(t, h, "third")

	secret, err := h.secretsCreate(admin, &apigen.SecretCreateRequest{Key: "token", Value: []byte("v"), SpaceID: staging.ID})
	if err != nil {
		t.Fatal(err)
	}
	pinning := remoteDeploymentSpec("nginx", virtualNetworking())
	pinning.Workload.Value.Container.Runtime.EnvVars = map[string]apigen.EnvVar{"TOKEN": secretEnv(apigen.ValueRef{ID: secret.SecretID, Version: 1})}
	referrer, err := h.deploymentsCreate(admin, &apigen.DeploymentCreateRequest{
		Name: "web", SpaceID: staging.ID, Scheduling: apigen.DedicatedScheduling(false, node.ID), Spec: pinning,
	})
	if err != nil {
		t.Fatal(err)
	}
	list := []apigen.DeploymentExpectedBlockSeq{{DeploymentID: referrer.Deployment.ID, ExpectedBlockSeq: referrer.BlockSeq()}}
	moveTo := func(ctx apigen.Context, spaceID uint64) error {
		t.Helper()
		before := lastBlockSeq(t, h)
		_, err := h.secretsMove(ctx, &apigen.SecretMoveRequest{SecretID: secret.SecretID, SpaceID: apigen.Some(spaceID), ReferencingDeployments: list})
		if after := lastBlockSeq(t, h); err != nil && after != before {
			t.Fatalf("a refused move wrote: block %d, was %d", after, before)
		} else if err == nil && after != before+1 {
			t.Fatalf("the move wrote %d commits, want 1", after-before)
		}
		return err
	}
	move := func(ctx apigen.Context) error {
		t.Helper()
		return moveTo(ctx, global)
	}

	if err := move(viewer); !errors.Is(err, SecretNotFoundErr) {
		t.Fatalf("a caller who cannot see the secret: err = %v, want %v", err, SecretNotFoundErr)
	}
	if _, err := h.PostV1MovesPreview(viewer, &apigen.MovePreviewRequest{EntityType: secretType, EntityID: secret.SecretID, SpaceID: global}); !errors.Is(err, SecretNotFoundErr) {
		t.Fatalf("a preview by a caller who cannot see the secret: err = %v, want %v", err, SecretNotFoundErr)
	}

	grant := func(kind apigen.AuthzEntityKind, spaceID uint64, verbs ...apigen.AuthzVerb) {
		t.Helper()
		if _, err := h.Authz.CreateGrant(ruleGrant(2, &apigen.AuthzRule{
			Effect:   allowEffect(false),
			Selector: apigen.AuthzSelector{Permissions: exactVerbs(verbs...), Spaces: exactSpaces(spaceID), EntityTypes: exactEntityTypes(kind), EntityRefs: allEntityRefs()},
		}), h.Store.Self()); err != nil {
			t.Fatalf("grant: %v", err)
		}
	}
	// spaceop administers the global space. In staging it may see the secret
	// and update it, which the old move asked for and the new one does not.
	grant(eSecret, staging.ID, vView, vUpdate)
	if err := move(spaceop); !errors.Is(err, MoveDeleteDeniedErr) {
		t.Fatalf("update without delete on the secret: err = %v, want %v", err, MoveDeleteDeniedErr)
	}
	preview := previewOf(t, h, spaceop, secretType, secret.SecretID, global)
	refusedWith(t, preview, MoveDeleteDeniedErr)
	refusedWith(t, preview, MoveReferrerUpdateDeniedErr, referrer.Deployment.ID)
	if !sameSeqs(preview.ReferencingDeployments, list) {
		t.Fatalf("preview referrers = %+v, want %+v", preview.ReferencingDeployments, list)
	}

	grant(eSecret, staging.ID, vDelete)
	if err := move(spaceop); !errors.Is(err, MoveReferrerUpdateDeniedErr) || !strings.Contains(displayOf(err), `"web"`) {
		t.Fatalf("no update on the referrer: err = %v (%q), want %v naming the deployment", err, displayOf(err), MoveReferrerUpdateDeniedErr)
	}
	grant(eDeployment, staging.ID, vView)
	if err := move(spaceop); !errors.Is(err, MoveReferrerUpdateDeniedErr) {
		t.Fatalf("view without update on the referrer: err = %v, want %v", err, MoveReferrerUpdateDeniedErr)
	}

	if err := moveTo(spaceop, third.ID); !errors.Is(err, MoveCreateDeniedErr) {
		t.Fatalf("no create in the destination: err = %v, want %v", err, MoveCreateDeniedErr)
	}

	grant(eDeployment, staging.ID, vUpdate)
	if refusals := previewOf(t, h, spaceop, secretType, secret.SecretID, global).Refusals; len(refusals) != 0 {
		t.Fatalf("preview refusals with every permission = %+v", refusals)
	}
	if err := move(spaceop); err != nil {
		t.Fatalf("move with delete, create and update on the referrer: %v", err)
	}
}

func TestMovePreviewListsTheGrantsThatNameTheObject(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	admin, spaceop := enforceCtx(1, false), enforceCtx(2, false)
	node := ensureTestNode(h.Store, "primary", "primary")
	created, err := h.deploymentsCreate(admin, &apigen.DeploymentCreateRequest{
		Name: "web", SpaceID: nodes.DefaultSpaceID, Scheduling: apigen.DedicatedScheduling(false, node.ID), Spec: hostAccessSpec(false, false),
	})
	if err != nil {
		t.Fatal(err)
	}
	other, err := h.deploymentsCreate(admin, &apigen.DeploymentCreateRequest{
		Name: "other", SpaceID: nodes.DefaultSpaceID, Scheduling: apigen.DedicatedScheduling(false, node.ID), Spec: hostAccessSpec(false, false),
	})
	if err != nil {
		t.Fatal(err)
	}
	named := func(userID, deploymentID uint64) uint64 {
		t.Helper()
		grant, err := h.Authz.CreateGrant(ruleGrant(userID, &apigen.AuthzRule{
			Effect: allowEffect(false),
			Selector: apigen.AuthzSelector{
				Permissions: exactVerbs(vView), Spaces: exactSpaces(nodes.DefaultSpaceID), EntityTypes: exactEntityTypes(eDeployment), EntityRefs: exactRefs(deploymentRef(deploymentID)),
			},
		}), h.Store.Self())
		if err != nil {
			t.Fatalf("grant: %v", err)
		}
		return grant.ID
	}
	own, theirs := named(2, created.Deployment.ID), named(3, created.Deployment.ID)
	named(2, other.Deployment.ID)

	if got := previewOf(t, h, admin, deploymentType, created.Deployment.ID, staging.ID); !slices.Equal(got.GrantIds, []uint64{own, theirs}) || got.HiddenGrants != 0 {
		t.Fatalf("admin preview grants = %v and %d hidden, want %v and none hidden", got.GrantIds, got.HiddenGrants, []uint64{own, theirs})
	}
	if got := previewOf(t, h, spaceop, deploymentType, created.Deployment.ID, staging.ID); !slices.Equal(got.GrantIds, []uint64{own}) || got.HiddenGrants != 1 {
		t.Fatalf("preview grants for a user without access view = %v and %d hidden, want %v and 1 hidden", got.GrantIds, got.HiddenGrants, []uint64{own})
	}
}

func TestSecretMoveNeedsAnUnlockedStore(t *testing.T) {
	h, user := newAuthTestHandler(t)
	ctx := testCtx(user)
	other := mustSpace(t, h, "other")
	secret, err := h.secretsCreate(ctx, &apigen.SecretCreateRequest{Key: "token", Value: []byte("v"), SpaceID: 1})
	if err != nil {
		t.Fatal(err)
	}
	locked, err := secrets.Open(t.TempDir(), h.Store)
	if err != nil {
		t.Fatal(err)
	}
	if unlocked, _ := locked.Status(); unlocked {
		t.Fatal("a store opened without its machine key is unlocked")
	}
	h.Secrets = locked
	before := lastBlockSeq(t, h)
	if _, err := h.secretsMove(ctx, &apigen.SecretMoveRequest{SecretID: secret.SecretID, SpaceID: optID(other.ID)}); !errors.Is(err, SecretsLockedErr) {
		t.Fatalf("move on a locked store: err = %v, want %v", err, SecretsLockedErr)
	}
	refusedWith(t, previewOf(t, h, ctx, secretType, secret.SecretID, other.ID), SecretsLockedErr)
	if after := lastBlockSeq(t, h); after != before {
		t.Fatalf("a refused move wrote: block %d, was %d", after, before)
	}
	if _, ok := secrets.Get(h.Store.Queries(), secret.SecretID); !ok {
		t.Fatal("a refused move removed the secret")
	}
}
