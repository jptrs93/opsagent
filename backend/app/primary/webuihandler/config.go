package webuihandler

import (
	"crypto/tls"
	"errors"
	"fmt"

	"github.com/jptrs93/opsagent/backend/app/primary/domain/assets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/pki"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/lib/clustersettings"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/util/certu"
)

const systemConfigEntity = apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG

// prepareSettingsWrite is what a write of the cluster settings needs before
// the write and beside the state: the asset operation lock, the rules on
// the change that the asset store and the storage of both settings state, a
// web TLS certificate that parses, and the listeners the settings name,
// bound. It does nothing for a write that names no settings. release gives
// back the listeners of a write that was refused. done ends the preparation
// of every write.
func (h *Handler) prepareSettingsWrite(ctx apigen.Context, mutations []apigen.Mutation) (release, done func(), err error) {
	nothing := func() {}
	var settings *apigen.ClusterSettings
	for i := range mutations {
		if e := mutations[i].Entity(); mutations[i].Type() == systemConfigEntity && e != nil && e.Value.SystemConfig != nil {
			settings = &e.Value.SystemConfig.Settings
		}
	}
	if settings == nil {
		return nothing, nothing, nil
	}
	if err := h.requireAccess(ctx, vUpdate, eCluster, 0, 0); err != nil {
		return nil, nil, err
	}
	unlock := h.SystemConfig.LockAssetOperations()
	_, resolved, err := clustersettings.Validate(settings, h.plainValueResolver(ctx, mutations))
	if err != nil {
		unlock()
		return nil, nil, clustersettings.InvalidErr(err)
	}
	if err := h.SystemConfig.CheckSettingsChange(h.SystemConfig.Snapshot().Settings, *settings); err != nil {
		unlock()
		if errors.Is(err, assets.ErrAssetS3ConfigChangeRequiresLocal) {
			return nil, nil, clustersettings.InvalidErr(errors.New("Disable Backup and wait for large assets to migrate locally before changing the large asset S3 configuration"))
		}
		return nil, nil, mapSecretErr(err)
	}
	resolved.HttpsWeb.TlsCertPem = settings.HttpsWeb.TlsCertPem
	if err := h.validateWebTLSCert(resolved); err != nil {
		unlock()
		if errors.Is(err, secrets.ErrLocked) {
			return nil, nil, SecretsLockedErr
		}
		if errors.Is(err, laws.ErrSecretNotFound) {
			return nil, nil, SecretNotFoundErr
		}
		return nil, nil, clustersettings.InvalidErr(err)
	}
	prepared, err := h.WebUI.Prepare(resolved)
	if err != nil {
		unlock()
		return nil, nil, clustersettings.InvalidErr(err)
	}
	return prepared.Release, unlock, nil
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
