package webuihandler

import (
	"crypto/tls"
	"errors"
	"fmt"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/assets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/pki"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/migration"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/lib/clustersettings"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/util/certu"
)

const systemConfigEntity = apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG

// prepareSettingsWrite is what a write of the cluster settings needs before
// the write and beside the state: the rules on the change that the asset
// store and the storage of both settings state, a
// web TLS certificate that parses, and the listeners the settings name,
// bound. Each is a rule of the group that the caller of the engine checks.
// It does nothing for a write that names no settings, and nothing for
// settings the engine refuses: an author with no permission on the cluster,
// and settings that break their laws. release gives back the listeners of a
// write that was refused. The caller holds the asset operation lock.
func (h *Handler) prepareSettingsWrite(ctx apigen.Context, op state.Operation) (release func(), err error) {
	nothing := func() {}
	var settings *apigen.ClusterSettings
	at := 0
	for i := range op.Mutations {
		m := &op.Mutations[i]
		if e := m.Entity(); m.Type() == systemConfigEntity && e != nil && e.Value.SystemConfig != nil {
			settings, at = &e.Value.SystemConfig.Settings, i
		}
	}
	if settings == nil || !h.canAccess(ctx, vUpdate, eCluster, 0, 0) {
		return nothing, nil
	}
	_, resolved, err := clustersettings.Validate(settings, h.plainValueResolver(ctx, op.Mutations))
	if err != nil {
		return nothing, nil
	}
	refuse := func(rule apigen.GroupRule, cause error) (func(), error) {
		return nil, admissionRefusal(op, at, rule, cause)
	}
	if err := h.SystemConfig.CheckSettingsChange(h.SystemConfig.Snapshot().Settings, *settings); err != nil {
		switch {
		case errors.Is(err, assets.ErrAssetS3ConfigChangeRequiresLocal):
			return refuse(apigen.GroupRule_GROUP_RULE_SETTINGS_LARGE_ASSETS_NOT_LOCAL, clustersettings.InvalidErr(errors.New("Disable Backup and wait for large assets to migrate locally before changing the large asset S3 configuration")))
		case errors.Is(err, secrets.ErrLocked):
			return refuse(apigen.GroupRule_GROUP_RULE_SECRETS_LOCKED, mapSecretErr(err))
		}
		return nil, mapSecretErr(err)
	}
	if err := migration.CheckSettings(resolved); err != nil {
		return refuse(apigen.GroupRule_GROUP_RULE_SETTINGS_LISTENERS, clustersettings.InvalidErr(err))
	}
	resolved.HttpsWeb.TlsCertPem = settings.HttpsWeb.TlsCertPem
	if err := h.validateWebTLSCert(resolved); err != nil {
		switch {
		case errors.Is(err, secrets.ErrLocked):
			return refuse(apigen.GroupRule_GROUP_RULE_SECRETS_LOCKED, SecretsLockedErr)
		case errors.Is(err, laws.ErrSecretNotFound):
			return nothing, nil
		}
		return refuse(apigen.GroupRule_GROUP_RULE_SETTINGS_WEB_CERTIFICATE, clustersettings.InvalidErr(err))
	}
	prepared, err := h.WebUI.Prepare(resolved)
	if err != nil {
		return refuse(apigen.GroupRule_GROUP_RULE_SETTINGS_LISTENERS, clustersettings.InvalidErr(err))
	}
	return prepared.Release, nil
}

// plainValueResolver gives the value of a plain value version a setting
// names: one the tables hold, or the one a mutation of the write makes.
func (h *Handler) plainValueResolver(ctx apigen.Context, mutations []apigen.Mutation) func(*apigen.PlainValueRef) (string, bool, error) {
	return func(ref *apigen.PlainValueRef) (string, bool, error) {
		if ref == nil || !ref.Valid() {
			return "", false, nil
		}
		for i := range mutations {
			e := mutations[i].Entity()
			if mutations[i].Type() != plainValueEntity || mutations[i].EntityID() != ref.PlainValueID || e == nil || e.Value.PlainValue == nil {
				continue
			}
			if existing, ok := values.GetPlainValue(h.Store.Queries(), ref.PlainValueID); ok && existing.Value.Value != e.Value.PlainValue.Value && ref.Version == existing.ValueVersion+1 {
				return e.Value.PlainValue.Value, true, nil
			}
		}
		version, ok := values.GetPlainValueVersion(h.Store.Queries(), ref.Ref())
		return version.Value, ok, nil
	}
}

func literalString(s apigen.StringSetting) string {
	if s.Value.Value.Literal == nil {
		return ""
	}
	return *s.Value.Value.Literal
}

func literalBool(s apigen.BoolSetting) bool {
	return s.Value.Value.Literal != nil && *s.Value.Value.Literal
}

func (h *Handler) validateWebTLSCert(settings *apigen.ClusterSettings) error {
	tlsSelfManaged := literalBool(settings.HttpsWeb.TlsSelfManaged)
	ref := settings.HttpsWeb.TlsCertPem
	if !tlsSelfManaged {
		return nil
	}
	if !ref.Present || !ref.Value.Valid() {
		_, _, err := pki.EnsureWebUILocalTLS(h.Secrets, certu.WebUITLSNames(literalString(settings.HttpsWeb.AcmeHosts), literalString(settings.HttpsWeb.Listen)))
		return err
	}
	bundle, err := h.Secrets.RevealByRef(ref.Value.Ref())
	if err != nil {
		return err
	}
	if _, err := tls.X509KeyPair(bundle, bundle); err != nil {
		return fmt.Errorf("https_web.tls_cert_pem must contain a PEM certificate chain and private key: %w", err)
	}
	return nil
}
