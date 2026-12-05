package webuihandler

import (
	"context"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// The writes below set up a test through the write of entities. They run its
// rules as the node of the primary, which holds every permission.

func seedVersion(store *state.Engine, typ apigen.CoreEntityType, id uint64) uint32 {
	md, err := store.Queries().MetadataOf(context.Background(), typ, id)
	if err != nil {
		panic(err)
	}
	if md == nil {
		return 1
	}
	return md.Authorship.Version + 1
}

func seedWrite(store *state.Engine, kind apigen.MutationKind, typ apigen.CoreEntityType, id uint64, v apigen.CoreEntityValueOneof) (apigen.Applied, error) {
	version := uint32(1)
	if kind != pq.Create {
		version = seedVersion(store, typ, id)
	}
	ctx := context.Background()
	receipt, err := store.Submit(ctx, state.Operation{
		Author: store.Self(), Group: apigen.OperationGroup_OPERATION_GROUP_ENTITY_WRITES,
		Mutations: []apigen.Mutation{writeMutationOf(kind, typ, id, version, v)},
	}).Wait(ctx)
	if err != nil {
		return apigen.Applied{}, err
	}
	return receipt.Applied[0], nil
}

func seedSpace(store *state.Engine, name string) (*apigen.Space, error) {
	a, err := seedWrite(store, pq.Create, spaceEntity, 0, apigen.CoreEntityValueOneof{Space: &apigen.Space{Name: name}})
	if err != nil {
		return nil, err
	}
	return a.Mutation.Entity().Value.Space, nil
}

func seedPlainValue(store *state.Engine, key string, spaceID, directoryID uint64, value string) (*pq.PlainValueEvent, error) {
	a, err := seedWrite(store, pq.Create, plainValueEntity, 0, apigen.CoreEntityValueOneof{PlainValue: &apigen.PlainValue{
		Fs: apigen.PlainValueFs{Key: key, DirectoryID: values.DirectoryRef(directoryID)}, SpaceID: spaceID, Value: value,
	}})
	if err != nil {
		return nil, err
	}
	return &pq.PlainValueEvent{PlainValueID: a.Mutation.EntityID(), Meta: a.Metadata, ValueVersion: 1, Value: *a.Mutation.Entity().Value.PlainValue}, nil
}

func seedGrant(store *state.Engine, g *apigen.AuthzGrant) (*apigen.AuthzGrant, error) {
	a, err := seedWrite(store, pq.Create, grantEntity, 0, apigen.CoreEntityValueOneof{AuthzGrant: g})
	if err != nil {
		return nil, err
	}
	return a.Mutation.Entity().Value.AuthzGrant, nil
}

func seedGrantUpdate(store *state.Engine, id uint64, g *apigen.AuthzGrant) (*apigen.AuthzGrant, error) {
	next := *g
	next.ID = id
	a, err := seedWrite(store, pq.Update, grantEntity, id, apigen.CoreEntityValueOneof{AuthzGrant: &next})
	if err != nil {
		return nil, err
	}
	return a.Mutation.Entity().Value.AuthzGrant, nil
}

func seedGrantDelete(store *state.Engine, id uint64) error {
	_, err := seedWrite(store, pq.Delete, grantEntity, id, apigen.CoreEntityValueOneof{})
	return err
}

func seedGrantTemplate(store *state.Engine, name string, spec *apigen.AuthzGrantTemplateSpec) (*apigen.AuthzGrantTemplate, error) {
	a, err := seedWrite(store, pq.Create, grantTemplateEntity, 0, apigen.CoreEntityValueOneof{AuthzGrantTemplate: &apigen.AuthzGrantTemplate{Name: name, Spec: *spec}})
	if err != nil {
		return nil, err
	}
	return a.Mutation.Entity().Value.AuthzGrantTemplate, nil
}
