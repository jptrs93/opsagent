package webuihandler

import (
	"errors"
	"log/slog"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/migration"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
)

func (h *Handler) GetV1MigrationReadiness(ctx apigen.Context) (*apigen.MigrationReadiness, error) {
	if err := h.requireAdmin(ctx); err != nil {
		return nil, err
	}
	return migration.Readiness(h.Store, h.SystemConfig, h.Migration), nil
}

func (h *Handler) PostV1MigrationPrepare(ctx apigen.Context, req *apigen.MigrationPrepareRequest) (*apigen.MigrationReadiness, error) {
	if err := requireHuman(ctx); err != nil {
		return nil, err
	}
	if err := h.requireAdmin(ctx); err != nil {
		return nil, err
	}
	if err := h.Secrets.PrepareMigration(req.RootKey); err != nil {
		switch {
		case errors.Is(err, secrets.ErrNoRootKey):
			return nil, NoRootKeyErr
		case errors.Is(err, secrets.ErrInvalidRootKey):
			return nil, InvalidRootKeyErr
		default:
			return nil, mapSecretErr(err)
		}
	}
	slog.InfoContext(ctx, "prepared the founding material of the migration with the root key")
	if h.Migration.Progress().Migrated {
		h.Migration.Refound(ctx)
	}
	return migration.Readiness(h.Store, h.SystemConfig, h.Migration), nil
}
