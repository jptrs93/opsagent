package webuihandler

import (
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/write"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// The writes below set up a test through the write of entities. They run its
// rules and take no permission.

type everyPermission struct{}

func (everyPermission) Can(apigen.AuthzVerb, apigen.AuthzEntityKind, uint64, uint64) bool {
	return true
}
func (everyPermission) SpaceVisible(uint64) bool { return true }
func (everyPermission) NodeVisible(uint64) bool  { return true }

func seedWrite(store *state.Engine, author apigen.Author, kind apigen.MutationKind, typ apigen.CoreEntityType, id uint64, v apigen.CoreEntityValueOneof) (apigen.Applied, error) {
	w := write.New(store, &deployments.Service{Store: store})
	version := uint32(1)
	if kind != pq.Create {
		version = w.Version(typ, id)
	}
	applied, err := w.Run(author, everyPermission{}, []apigen.Mutation{writeMutationOf(kind, typ, id, version, v)})
	if err != nil {
		return apigen.Applied{}, err
	}
	return applied[0], nil
}

func seedSpace(store *state.Engine, name string, author apigen.Author) (*apigen.Space, error) {
	a, err := seedWrite(store, author, pq.Create, spaceEntity, 0, apigen.CoreEntityValueOneof{Space: &apigen.Space{Name: name}})
	if err != nil {
		return nil, err
	}
	return a.Mutation.Entity().Value.Space, nil
}

func seedPlainValue(store *state.Engine, key string, spaceID, directoryID uint64, author apigen.Author, value string) (*pq.PlainValueEvent, error) {
	a, err := seedWrite(store, author, pq.Create, plainValueEntity, 0, apigen.CoreEntityValueOneof{PlainValue: &apigen.PlainValue{
		Fs: apigen.PlainValueFs{Key: key, DirectoryID: values.DirectoryRef(directoryID)}, SpaceID: spaceID, Value: value,
	}})
	if err != nil {
		return nil, err
	}
	return &pq.PlainValueEvent{PlainValueID: a.Mutation.EntityID(), Meta: a.Metadata, ValueVersion: 1, Value: *a.Mutation.Entity().Value.PlainValue}, nil
}

func seedGrant(store *state.Engine, g *apigen.AuthzGrant, author apigen.Author) (*apigen.AuthzGrant, error) {
	a, err := seedWrite(store, author, pq.Create, grantEntity, 0, apigen.CoreEntityValueOneof{AuthzGrant: g})
	if err != nil {
		return nil, err
	}
	return a.Mutation.Entity().Value.AuthzGrant, nil
}

func seedGrantUpdate(store *state.Engine, id uint64, g *apigen.AuthzGrant, author apigen.Author) (*apigen.AuthzGrant, error) {
	next := *g
	next.ID = id
	a, err := seedWrite(store, author, pq.Update, grantEntity, id, apigen.CoreEntityValueOneof{AuthzGrant: &next})
	if err != nil {
		return nil, err
	}
	return a.Mutation.Entity().Value.AuthzGrant, nil
}

func seedGrantDelete(store *state.Engine, id uint64, author apigen.Author) error {
	_, err := seedWrite(store, author, pq.Delete, grantEntity, id, apigen.CoreEntityValueOneof{})
	return err
}

func seedGrantTemplate(store *state.Engine, name string, spec *apigen.AuthzGrantTemplateSpec, author apigen.Author) (*apigen.AuthzGrantTemplate, error) {
	a, err := seedWrite(store, author, pq.Create, grantTemplateEntity, 0, apigen.CoreEntityValueOneof{AuthzGrantTemplate: &apigen.AuthzGrantTemplate{Name: name, Spec: *spec}})
	if err != nil {
		return nil, err
	}
	return a.Mutation.Entity().Value.AuthzGrantTemplate, nil
}
