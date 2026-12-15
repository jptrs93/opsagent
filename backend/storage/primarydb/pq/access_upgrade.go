package pq

import (
	"bytes"
	"context"
	"fmt"
	"log/slog"
	"os"
	"path/filepath"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	old "github.com/jptrs93/opsagent/backend/storage/primarydb/pq/internal/format7"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

// The installer runs before the previous primary is stopped. Validate the
// new engine and its keys against a migrated snapshot, leaving that primary
// on its original format until the new binary starts.
func ValidateAccessUpgrade(ctx context.Context, path string, validate func(string) error) error {
	q, version, err := openForAccessUpgrade(ctx, path)
	if err != nil {
		return err
	}
	defer q.Close()
	if version == DataModelFormatVersion {
		return validate(path)
	}
	dir, err := os.MkdirTemp(filepath.Dir(path), ".access-check-*")
	if err != nil {
		return err
	}
	defer os.RemoveAll(dir)
	snapshot := filepath.Join(dir, "primary.db")
	if _, err := q.db.ExecContext(ctx, "VACUUM INTO ?", snapshot); err != nil {
		return err
	}
	check, _, err := openForAccessUpgrade(ctx, snapshot)
	if err != nil {
		return err
	}
	defer check.Close()
	if err := check.upgradeAccess(ctx); err != nil {
		return err
	}
	return validate(snapshot)
}

func openForAccessUpgrade(ctx context.Context, path string) (*Queries, int, error) {
	db := sqlitedb.MustOpenWriter(path)
	db.SetMaxOpenConns(1)
	var version int
	if err := db.QueryRowContext(ctx, "SELECT version FROM format_version WHERE id=1").Scan(&version); err != nil {
		db.Close()
		return nil, 0, err
	}
	if version != 7 && version != DataModelFormatVersion {
		db.Close()
		return nil, 0, fmt.Errorf("cannot upgrade primary database format %d to %d", version, DataModelFormatVersion)
	}
	return &Queries{db: &conn{raw: db, root: db, failure: &failure{}}}, version, nil
}

// UpgradeAccess runs before the primary opens the state engine. SQLite commits
// the rewritten history, reduced tables and format marker in one transaction.
// VACUUM INTO includes committed WAL pages and leaves a format-7 recovery copy.
func UpgradeAccess(ctx context.Context, path string) error {
	q, version, err := openForAccessUpgrade(ctx, path)
	if err != nil {
		return err
	}
	defer q.Close()
	if version == DataModelFormatVersion {
		return nil
	}
	copy, err := os.CreateTemp(filepath.Dir(path), filepath.Base(path)+".format7-*")
	if err != nil {
		return err
	}
	defer copy.Close()
	if _, err = q.db.ExecContext(ctx, "VACUUM INTO ?", copy.Name()); err != nil {
		return err
	}
	if err = copy.Sync(); err != nil {
		return err
	}
	dir, err := os.Open(filepath.Dir(path))
	if err != nil {
		return err
	}
	defer dir.Close()
	if err = dir.Sync(); err != nil {
		return err
	}
	slog.InfoContext(ctx, "upgrading access history", "recovery_copy", copy.Name())
	return q.upgradeAccess(ctx)
}

func (q *Queries) upgradeAccess(ctx context.Context) error {
	return q.Tx(ctx, func(tx *Queries) error {
		if err := tx.VerifyLog(ctx); err != nil {
			return fmt.Errorf("verifying format 7: %w", err)
		}
		if err := tx.convertAccess(ctx); err != nil {
			return err
		}
		if err := tx.RebuildFromLog(ctx); err != nil {
			return err
		}
		if err := tx.removeCustomGrants(ctx); err != nil {
			return err
		}
		if err := tx.VerifyLog(ctx); err != nil {
			return err
		}
		_, err := tx.db.ExecContext(ctx, "UPDATE format_version SET version=? WHERE id=1", DataModelFormatVersion)
		return err
	})
}

func adminOffer(source old.AuthzGrantSource) bool {
	t := source.Value.Template
	return t != nil && t.TemplateID == authz.ClusterAdminTemplateID && len(t.Args) == 0
}

func adminSource() apigen.AuthzGrantSource {
	return apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Template: &apigen.AuthzTemplateGrant{TemplateID: authz.ClusterAdminTemplateID}}}
}

// Old rules cannot be mapped in general. Retain the historical mutation and
// its identity with an inert definition until its delete or the cleanup block.
func convertAccessEntity(field int, data []byte, templates []*apigen.AuthzGrantTemplate) ([]byte, error) {
	switch apigen.CoreEntityType(field) {
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE:
		t, err := old.DecodeAuthzGrantTemplate(data)
		if err != nil {
			return nil, err
		}
		for _, builtin := range templates {
			if t.ID == builtin.ID {
				return builtin.Encode(), nil
			}
		}
		var rule apigen.AuthzTemplateRule
		rule.Effect = authz.Allow(false)
		rule.Kind.Value.User = authz.DefaultUserVisibilityRule().Kind.Value.User
		replacement := apigen.AuthzGrantTemplate{ID: t.ID, Name: t.Name, Spec: apigen.AuthzGrantTemplateSpec{Rules: []apigen.AuthzTemplateRule{rule}}}
		return replacement.Encode(), nil
	case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT:
		g, err := old.DecodeAuthzGrant(data)
		if err != nil {
			return nil, err
		}
		if g.Builtin == old.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_USER_VISIBILITY {
			builtin := authz.BuiltinGrants()[0]
			builtin.ID = g.ID
			return builtin.Encode(), nil
		}
		users, err := apigen.DecodeAuthzUserSelector(g.Users.Encode())
		if err != nil {
			return nil, err
		}
		grant := apigen.AuthzGrant{ID: g.ID, Users: *users, Disabled: g.Disabled, Name: apigen.Maybe[string]{Present: g.Name.Present, Value: g.Name.Value}}
		if adminOffer(g.Grant) {
			grant.Grant = adminSource()
		} else {
			grant.Disabled = true
			grant.Grant = authz.Direct(authz.DefaultUserVisibilityRule())
		}
		return grant.Encode(), nil
	case apigen.CoreEntityType_CORE_ENTITY_USER_INVITE:
		i, err := old.DecodeUserInvite(data)
		if err != nil {
			return nil, err
		}
		invite := apigen.UserInvite{
			ID: i.ID, Label: i.Label, Uses: i.Uses, LinkKey: i.LinkKey, ExpiresAt: i.ExpiresAt,
			MaxUses:   apigen.Maybe[uint32]{Present: i.MaxUses.Present, Value: i.MaxUses.Value},
			RevokedAt: apigen.Maybe[time.Time]{Present: i.RevokedAt.Present, Value: i.RevokedAt.Value},
		}
		for _, offer := range i.Grants {
			if adminOffer(offer) {
				invite.Grants = append(invite.Grants, adminSource())
			}
		}
		return invite.Encode(), nil
	default:
		return nil, fmt.Errorf("unexpected access payload field %d", field)
	}
}

func (q *Queries) convertAccess(ctx context.Context) error {
	templates := authz.BuiltinTemplates()
	last, err := q.LastBlockSeq(ctx)
	if err != nil {
		return err
	}
	hash := EmptySeal().Core.Hash
	var size int64
	for after := int64(0); after < last; {
		end := min(after+logPageBlocks, last)
		blocks, err := q.storedBlocks(ctx, after, end)
		if err != nil {
			return err
		}
		for _, block := range blocks {
			for _, event := range block.events[StreamCore] {
				for index, m := range event.mutations {
					if m.header.Kind == Delete {
						continue
					}
					switch m.header.EntityType {
					case apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, apigen.CoreEntityType_CORE_ENTITY_USER_INVITE:
					default:
						continue
					}
					var payload []byte
					err := eachField(m.payload, func(field int, _ uint64, data []byte) error {
						if field != int(m.header.EntityType) {
							return fmt.Errorf("wrong payload field %d for type %d", field, m.header.EntityType)
						}
						updated, err := convertAccessEntity(field, data, templates)
						if err != nil {
							return err
						}
						payload = appendBytesField(payload, field, updated)
						return nil
					})
					if err != nil {
						return fmt.Errorf("block %d event %d: %w", block.seq, event.writeSeq, err)
					}
					if !bytes.Equal(payload, m.payload) {
						if _, err = q.db.ExecContext(ctx, "UPDATE core_write_event_mutations SET payload=? WHERE write_seq=? AND idx=?", payload, event.writeSeq, index); err != nil {
							return err
						}
						event.mutations[index].payload = payload
					}
				}
			}
			if len(block.events[StreamCore]) > 0 {
				hash = streamHash(hash, StreamCore, block)
			}
			block.seal.Core.Hash = hash
			if _, err = q.db.ExecContext(ctx, "UPDATE blocks SET core_hash=? WHERE block_seq=?", hash, block.seq); err != nil {
				return err
			}
			size += blockBytes(block)
		}
		after = end
	}
	_, err = q.db.ExecContext(ctx, "UPDATE log_size SET bytes=? WHERE id=1", size)
	return err
}

func (q *Queries) removeCustomGrants(ctx context.Context) error {
	grants, err := q.ListAuthzGrants(ctx)
	if err != nil {
		return err
	}
	var changes []Mutation
	for _, row := range grants {
		g, err := AuthzGrantEntity(row)
		if err != nil {
			return err
		}
		if g.Builtin == apigen.AuthzGrantBuiltin_AUTHZ_GRANT_BUILTIN_NONE && g.Grant.Value.Template == nil {
			changes = append(changes, DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, g.ID))
		}
	}
	templates, err := q.ListAuthzGrantTemplates(ctx)
	if err != nil {
		return err
	}
	for _, t := range templates {
		if !t.Builtin {
			changes = append(changes, DeleteMutation(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, t.ID))
		}
	}
	if len(changes) == 0 {
		return nil
	}
	last, err := q.LastBlock(ctx)
	if err != nil {
		return err
	}
	primary, err := q.PrimaryNodeIdentifier(ctx)
	if err != nil {
		return err
	}
	node, err := q.GetNodeIDByIdentifier(ctx, primary)
	if err != nil {
		return err
	}
	now := max(last.Time, time.Now().UnixMilli())
	w := q.OpenBlock(last, now)
	w.Begin(apigen.NodeAuthor(node).Header(now))
	if _, err = w.apply(ctx, changes); err != nil {
		return err
	}
	if err = w.end(ctx); err != nil {
		return err
	}
	_, err = w.Seal(ctx)
	return err
}
