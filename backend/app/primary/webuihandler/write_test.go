package webuihandler

import (
	"errors"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func writeMutationOf(kind apigen.MutationKind, typ apigen.CoreEntityType, id uint64, version uint32, v apigen.CoreEntityValueOneof) apigen.Mutation {
	m := apigen.Mutation{Header: apigen.MutationHeader{EntityType: typ, Kind: kind, EntityID: id, Version: version}}
	if kind != pq.Delete {
		m.Body.Payload = apigen.Some(apigen.CoreEntity{Value: v})
	}
	return m
}

func TestAWriteAnswersWithEveryEntityItTouched(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	admin := enforceCtx(1, false)
	follower := followAs(t, h, admin)

	frame, err := h.postWrite(admin, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{
		writeMutationOf(pq.Create, spaceEntity, 0, 1, apigen.CoreEntityValueOneof{Space: &apigen.Space{Name: "team"}}),
		writeMutationOf(pq.Update, spaceEntity, staging.ID, 2, apigen.CoreEntityValueOneof{Space: &apigen.Space{ID: staging.ID, Name: "stage"}}),
		writeMutationOf(pq.Create, vaultDirectoryEntity, 0, 1, apigen.CoreEntityValueOneof{VaultDirectory: &apigen.VaultDirectory{SpaceID: staging.ID, Key: "certs"}}),
	}})
	if err != nil {
		t.Fatalf("write: %v", err)
	}
	held := foldLeaves(leavesOfFrame(frame))
	spaces, dirs := held[spaceEntity], held[vaultDirectoryEntity]
	if len(spaces) != 2 || spaces[staging.ID].Value.Space.Name != "stage" || len(dirs) != 1 {
		t.Fatalf("receipt holds spaces %+v and directories %+v, want the two spaces and the directory", spaces, dirs)
	}
	if frame.Block.BlockSeq != h.Store.Head().Block.BlockSeq {
		t.Fatalf("receipt is at block %d, the write is block %d", frame.Block.BlockSeq, h.Store.Head().Block.BlockSeq)
	}
	follower.drain()
	follower.assertCurrent("after a write of three mutations")
}

func TestAWriteStatesItsOperationGroupInTheLog(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	admin := enforceCtx(1, false)
	create := []apigen.Mutation{writeMutationOf(pq.Create, spaceEntity, 0, 1, apigen.CoreEntityValueOneof{Space: &apigen.Space{Name: "team"}})}
	if _, err := h.postWrite(admin, &apigen.WriteRequest{Mutations: create}); !errors.Is(err, WriteGroupErr) {
		t.Fatalf("a write that states no group: %v, want %v", err, WriteGroupErr)
	}
	before := h.Store.Head().Block.BlockSeq
	if _, err := h.postWrite(admin, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: create}); err != nil {
		t.Fatalf("write: %v", err)
	}
	blocks, err := h.Queries.Blocks(t.Context(), before, h.Store.Head().Block.BlockSeq)
	if err != nil || len(blocks) != 1 || len(blocks[0].Core.Value.Events) != 1 {
		t.Fatalf("blocks of the write: %+v, %v", blocks, err)
	}
	if got := blocks[0].Core.Value.Events[0].Header.OperationGroupID; got != entityWrites {
		t.Fatalf("the event of the write states group %v, want %v", got, entityWrites)
	}
	if err := h.Queries.VerifyLog(t.Context()); err != nil {
		t.Fatal(err)
	}
}

func TestAWriteIsRefusedWhole(t *testing.T) {
	h, staging := newEnforcementTestHandler(t)
	admin := enforceCtx(1, false)
	before := h.Store.Head().Block.BlockSeq
	rename := func(version uint32, name string) apigen.Mutation {
		return writeMutationOf(pq.Update, spaceEntity, staging.ID, version, apigen.CoreEntityValueOneof{Space: &apigen.Space{ID: staging.ID, Name: name}})
	}
	create := writeMutationOf(pq.Create, spaceEntity, 0, 1, apigen.CoreEntityValueOneof{Space: &apigen.Space{Name: "team"}})

	cases := []struct {
		name string
		ctx  apigen.Context
		ms   []apigen.Mutation
		want error
	}{
		{"a version that is not the next", admin, []apigen.Mutation{create, rename(3, "stage")}, WriteVersionConflictErr},
		{"a name another space of the write takes", admin, []apigen.Mutation{create, rename(2, "team")}, SpaceNameTakenErr},
		{"a seeded space", admin, []apigen.Mutation{create, writeMutationOf(pq.Delete, spaceEntity, nodes.DefaultSpaceID, 2, apigen.CoreEntityValueOneof{})}, InvalidSpaceErr},
		{"an entity type a write does not take", admin, []apigen.Mutation{create, writeMutationOf(pq.Update, apigen.CoreEntityType_CORE_ENTITY_USER, 1, 2, apigen.CoreEntityValueOneof{User: &apigen.User{ID: 1}})}, WriteNotWritableErr},
		{"a space the caller cannot view", enforceCtx(3, false), []apigen.Mutation{rename(2, "stage")}, SpaceNotFoundErr},
		{"a create the caller holds no permission for", enforceCtx(2, false), []apigen.Mutation{create}, AccessDeniedErr},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			if _, err := h.postWrite(tc.ctx, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: tc.ms}); !errors.Is(err, tc.want) {
				t.Fatalf("err = %v, want %v", err, tc.want)
			}
			if after := h.Store.Head().Block.BlockSeq; after != before {
				t.Fatalf("a refused write made block %d", after)
			}
		})
	}
}

// One policy that lets a node run a space is replaced by another in one
// write. The delete alone would strand the deployment placed there, and no
// order of the two mutations has a valid state between them when the names
// are equal.
func TestAWriteIsJudgedByTheStateItLeaves(t *testing.T) {
	h, staging, node := newNodeAccessHandler(t)
	admin := enforceCtx(1, false)
	if err := setNodeAccessPolicyDisabled(h, builtinNodeAccessPolicy(t, h, apigen.NodeAccessBuiltin_NODE_ACCESS_BUILTIN_DEFAULT), true); err != nil {
		t.Fatal(err)
	}
	old := createNodeAccessPolicy(t, h, "staging here", exactNodes(node.ID), nodeAccessRule(false, exactSpaces(staging.ID)))
	if _, err := h.deploymentsCreate(admin, placeRequest(staging.ID, node.ID, "web")); err != nil {
		t.Fatal(err)
	}
	remove := writeMutationOf(pq.Delete, nodeAccessPolicyEntity, old.ID, 2, apigen.CoreEntityValueOneof{})
	replacement := func(spaceID uint64) apigen.Mutation {
		return writeMutationOf(pq.Create, nodeAccessPolicyEntity, 0, 1, apigen.CoreEntityValueOneof{NodeAccessPolicy: &apigen.NodeAccessPolicy{
			Name: "staging here", Nodes: allNodes(), Rule: nodeAccessRule(false, exactSpaces(spaceID)),
		}})
	}

	if _, err := h.postWrite(admin, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{remove}}); !errors.Is(err, laws.NodeAccessPolicyPlacementsInUseErr) {
		t.Fatalf("the delete alone: %v, want PlacementsInUseErr", err)
	}
	if _, err := h.postWrite(admin, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{replacement(staging.ID)}}); !errors.Is(err, laws.NodeAccessPolicyDuplicateNameErr) {
		t.Fatalf("the create alone: %v, want DuplicateNameErr", err)
	}
	if _, err := h.postWrite(admin, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: []apigen.Mutation{remove, replacement(nodes.DefaultSpaceID)}}); !errors.Is(err, laws.NodeAccessPolicyPlacementsInUseErr) {
		t.Fatalf("a replacement that names another space: %v, want PlacementsInUseErr", err)
	}
	for _, ms := range [][]apigen.Mutation{{replacement(staging.ID), remove}} {
		frame, err := h.postWrite(admin, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: ms})
		if err != nil {
			t.Fatalf("the replacement in one write: %v", err)
		}
		if held := foldLeaves(leavesOfFrame(frame))[nodeAccessPolicyEntity]; len(held) != 1 {
			t.Fatalf("receipt holds %d node access policies, want the new one", len(held))
		}
	}
	if err := h.Store.CheckProjection(admin.Ctx); err != nil {
		t.Fatal(err)
	}
}

// A grant names spaces, a template and users that exist, and a write that
// swaps the grant that makes the one cluster admin for another keeps an
// admin while each mutation alone would not.
func TestAWriteOfGrantsReadsTheGrantsTheEngineHolds(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	admin := enforceCtx(1, false)
	grant := func(kind apigen.MutationKind, id uint64, version uint32, g *apigen.AuthzGrant) apigen.Mutation {
		if g != nil {
			g.ID = id
		}
		return writeMutationOf(kind, grantEntity, id, version, apigen.CoreEntityValueOneof{AuthzGrant: g})
	}
	write := func(ms ...apigen.Mutation) error {
		_, err := h.postWrite(admin, &apigen.WriteRequest{OperationGroupID: entityWrites, Mutations: ms})
		return err
	}

	missingSpace := templateGrant(2, authz.SpaceAdminTemplateID, spaceBinding(1, 4000))
	if err := write(grant(pq.Create, 0, 1, missingSpace)); !errors.Is(err, SpaceNotFoundErr) {
		t.Fatalf("a grant that names a space that does not exist: %v, want SpaceNotFoundErr", err)
	}
	missingUser := templateGrant(99, authz.SpaceAdminTemplateID, spaceBinding(1, nodes.DefaultSpaceID))
	if err := write(grant(pq.Create, 0, 1, missingUser)); err == nil {
		t.Fatal("a grant that names a user that does not exist was written")
	}

	var held *apigen.AuthzGrant
	for _, g := range h.Authz.GrantsForUser(1) {
		if g.Builtin == apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_NONE {
			held = g
		}
	}
	version := seedVersion(h.Store, grantEntity, held.ID)
	remove := grant(pq.Delete, held.ID, version, nil)
	if err := write(remove); !errors.Is(err, AccessLastAdminErr) {
		t.Fatalf("the delete of the grant of the one admin: %v, want AccessLastAdminErr", err)
	}
	if err := write(remove, grant(pq.Create, 0, 1, clusterAdminGrant(2))); err != nil {
		t.Fatalf("the grant of the one admin replaced in one write: %v", err)
	}
	if h.Authz.IsAdmin(1) || !h.Authz.IsAdmin(2) {
		t.Fatalf("after the write user 1 admin = %v and user 2 admin = %v, want user 2 alone", h.Authz.IsAdmin(1), h.Authz.IsAdmin(2))
	}
	if err := h.Store.CheckProjection(admin.Ctx); err != nil {
		t.Fatal(err)
	}
}
