package state

import (
	"context"
	"database/sql"
	"errors"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/clustersettings"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// plainValueAt is the value of a plain value version: one the tables hold,
// or the one the write makes. A version that is not found is the version
// of a plain value that exists, or of none.
func (v *View) plainValueAt(ref *apigen.PlainValueRef) (string, bool, error) {
	for _, staged := range v.staged() {
		if staged.Type == plainValueT && staged.Ref == ref.Ref() {
			return v.changes[holderOf(plainValueT, ref.PlainValueID)].After.Value.PlainValue.Value, true, nil
		}
	}
	version, err := v.q.GetPlainValueVersion(v.ctx, ref.Ref())
	if errors.Is(err, sql.ErrNoRows) {
		if !v.Exists(plainValueT, ref.PlainValueID) {
			return "", false, clustersettings.ErrNoPlainValue
		}
		return "", false, nil
	}
	return version.Value, err == nil, err
}

// The cluster settings are one entity, written whole. The network prefix of
// the cluster is fixed. The listeners the settings name are bound before
// the write, by its caller, which also refuses a change it cannot serve.
func systemConfigType() *Type {
	resolved := func(v *View, c *Change) (*apigen.ClusterSettings, error) {
		_, resolved, err := clustersettings.Validate(&c.After.Value.SystemConfig.Settings, v.plainValueAt)
		if err != nil {
			return nil, clustersettings.InvalidErr(err)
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
		Authorize: func(_ *View, a Access, _ *Change) error {
			if !a.Can(update, kCluster, 0, 0) {
				return apigen.NoAccess(update, kCluster, ErrDenied)
			}
			return nil
		},
		Normal: func(v *View, c *Change) error {
			_, err := resolved(v, c)
			return err
		},
		Context: func(v *View, c *Change) error {
			for _, pin := range c.After.Value.SystemConfig.Pins() {
				if pin.Type != secretT {
					continue
				}
				secret := v.Entity(secretT, pin.Ref.ID)
				if secret == nil {
					return apigen.NoAccess(view, kSecret, laws.ErrSecretNotFound, pin.At.F(1))
				}
				if _, err := v.q.GetSecretVersion(v.ctx, pin.Ref); errors.Is(err, sql.ErrNoRows) {
					return apigen.Breaks(apigen.LawSecretRefVersionExists, laws.ErrSecretNotFound, pin.At)
				} else if err != nil {
					return err
				}
				if s := secret.Value.Secret; laws.SecretIsInternal(s.SpaceID, s.Fs.Key) {
					return apigen.NoAccess(view, kSecret, laws.ErrSecretReservedName, pin.At.F(1))
				}
			}
			settings, err := resolved(v, c)
			if err != nil {
				return err
			}
			if err := ValidateIngressAgainstSettings(v.live(), v.e.self, settings); err != nil {
				return apigen.Breaks(apigen.LawDeploymentAndSchedulingListenersNotReserved, clustersettings.InvalidErr(err))
			}
			return nil
		},
	}
}
