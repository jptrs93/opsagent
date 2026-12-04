package write

import (
	"bytes"
	"context"
	"database/sql"
	"errors"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// plainValueAt is the value of a plain value version: one the tables hold,
// or the one the write makes.
func (v *View) plainValueAt(ref *apigen.PlainValueRef) (string, bool, error) {
	if ref == nil || !ref.Valid() {
		return "", false, nil
	}
	for _, staged := range v.staged() {
		if staged.Type == plainValueT && staged.Ref == ref.Ref() {
			return v.changes[holderOf(plainValueT, ref.PlainValueID)].After.Value.PlainValue.Value, true, nil
		}
	}
	version, ok := values.GetPlainValueVersion(v.q, ref.Ref())
	return version.Value, ok, nil
}

// The cluster settings are one entity, written whole. The network prefix of
// the cluster is fixed. The listeners the settings name are bound before
// the write, by its caller.
func systemConfigType(w *Writer) *Type {
	resolved := func(v *View, c *Change) (*apigen.ClusterSettings, error) {
		_, resolved, err := systemconfig.Validate(&c.After.Value.SystemConfig.Settings, v.plainValueAt)
		if err != nil {
			return nil, systemconfig.InvalidErr(err)
		}
		return resolved, nil
	}
	return &Type{
		Kinds: []apigen.MutationKind{pq.Update},
		Of: func(e *apigen.CoreEntity) (uint64, bool) {
			if e.Value.SystemConfig == nil {
				return 0, false
			}
			return uint64(e.Value.SystemConfig.ID), true
		},
		Read: func(ctx context.Context, q *pq.Queries, id uint64) (*apigen.CoreEntity, error) {
			if id != pq.SystemConfigEntityID {
				return nil, nil
			}
			revision, err := q.GetSystemConfig(ctx)
			if errors.Is(err, sql.ErrNoRows) {
				return nil, nil
			}
			if err != nil {
				return nil, err
			}
			config, err := apigen.DecodeSystemConfig(revision.ConfigBlob)
			if err != nil {
				return nil, err
			}
			return &apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{SystemConfig: config}}, nil
		},
		Shape: func(*apigen.CoreEntity) error { return nil },
		Authorize: func(_ *View, a Access, _ *Change) error {
			if !a.Can(update, kCluster, 0, 0) {
				return ErrDenied
			}
			return nil
		},
		Change: func(v *View, c *Change) error {
			before, after := c.Before.Value.SystemConfig, c.After.Value.SystemConfig
			if !bytes.Equal(before.NetworkUlaPrefix, after.NetworkUlaPrefix) {
				return ErrFixed
			}
			if _, err := resolved(v, c); err != nil {
				return err
			}
			if w.SettingsChange != nil {
				return w.SettingsChange(before.Settings, after.Settings)
			}
			return nil
		},
		Context: func(v *View, c *Change) error {
			for _, ref := range c.After.Value.SystemConfig.Settings.SecretRefs() {
				if !ref.Ref.Present || !ref.Ref.Value.Valid() {
					continue
				}
				secret := v.Entity(secretT, ref.Ref.Value.SecretID)
				if secret == nil {
					return secrets.ErrNotFound
				}
				if _, err := v.q.GetSecretVersion(v.ctx, ref.Ref.Value.Ref()); errors.Is(err, sql.ErrNoRows) {
					return secrets.ErrNotFound
				} else if err != nil {
					return err
				}
				if s := secret.Value.Secret; secrets.IsInternal(s.SpaceID, s.Fs.Key) {
					return secrets.ErrReservedName
				}
			}
			settings, err := resolved(v, c)
			if err != nil {
				return err
			}
			if err := deployments.ValidateIngressAgainstSettings(v.live(), w.Deployments.PrimaryNodeID, settings); err != nil {
				return systemconfig.InvalidErr(err)
			}
			return nil
		},
	}
}
