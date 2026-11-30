package webuihandler

import (
	"crypto/tls"
	"errors"
	"fmt"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/deployments"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/pki"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/values"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"net"
	"net/http"
	"net/netip"
	"strconv"
	"strings"

	"github.com/jptrs93/goutil/ptru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/assets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/util/certu"
)

func (h *Handler) PostV1ClusterSettingsGet(ctx apigen.Context) (*apigen.ClusterSettings, error) {
	if err := h.requireAccess(ctx, vView, eCluster, 0, 0); err != nil {
		return nil, err
	}
	return ptru.To(h.SystemConfig.Snapshot().Settings), nil
}

func (h *Handler) PostV1ClusterSettingsUpdate(ctx apigen.Context, req *apigen.ClusterSettings) (*apigen.ClusterSettings, error) {
	if err := h.requireAccess(ctx, vUpdate, eCluster, 0, 0); err != nil {
		return nil, err
	}
	stored, resolved, err := validateSettings(req, func(ref *apigen.PlainValueRef) (string, bool, error) {
		if ref == nil {
			return "", false, nil
		}
		if !ref.Valid() {
			return "", false, nil
		}
		cfg, ok := values.GetPlainValueVersion(h.Store.Queries(), ref.Ref())
		if !ok {
			return "", false, nil
		}
		value := cfg.Value
		return value, ok, nil
	})
	if err != nil {
		return nil, apigen.NewApiErr(err.Error(), "settings_invalid", http.StatusBadRequest)
	}
	for _, ref := range settingsSecretRefs(stored) {
		if err := h.validateSecretRef(ref); err != nil {
			return nil, err
		}
	}
	resolved.HttpsWeb.TlsCertPem = stored.HttpsWeb.TlsCertPem
	if err := h.validateWebTLSCert(resolved); err != nil {
		if errors.Is(err, secrets.ErrLocked) {
			return nil, SecretsLockedErr
		}
		if errors.Is(err, secrets.ErrNotFound) {
			return nil, SecretNotFoundErr
		}
		return nil, apigen.NewApiErr(err.Error(), "settings_invalid", http.StatusBadRequest)
	}
	prepared, err := h.WebUI.Prepare(resolved)
	if err != nil {
		return nil, apigen.NewApiErr(err.Error(), "settings_invalid", http.StatusBadRequest)
	}
	validate := func(q *pq.Queries) error {
		if err := deployments.ValidateIngressAgainstSettings(ctx, q, h.NodeID, resolved); err != nil {
			return apigen.NewApiErr(err.Error(), "settings_invalid", http.StatusBadRequest)
		}
		return nil
	}
	if err := h.SystemConfig.UpdateSettings(*stored, ctx.AttributionUserID(), validate); err != nil {
		prepared.Release()
		var apiErr *apigen.ApiErr
		if errors.As(err, &apiErr) {
			return nil, err
		}
		if errors.Is(err, assets.ErrAssetS3ConfigChangeRequiresLocal) {
			return nil, apigen.NewApiErr(
				"Disable Backup and wait for large assets to migrate locally before changing the large asset S3 configuration",
				"settings_invalid",
				http.StatusBadRequest,
			)
		}
		return nil, err
	}
	return stored, nil
}

func validateSettings(req *apigen.ClusterSettings, resolveRef func(*apigen.PlainValueRef) (string, bool, error)) (*apigen.ClusterSettings, *apigen.ClusterSettings, error) {
	if req == nil {
		return nil, nil, fmt.Errorf("settings are required")
	}
	stored := systemconfig.NormalizeSettings(*req)
	resolved := *req
	resolved = stored
	if err := resolveStringInPlace(&stored.HttpsWeb.Listen, &resolved.HttpsWeb.Listen, "https_web.listen", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveStringInPlace(&stored.HttpWeb.Listen, &resolved.HttpWeb.Listen, "http_web.listen", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveBoolInPlace(&stored.HttpsWeb.Enabled, &resolved.HttpsWeb.Enabled, "https_web.enabled", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveBoolInPlace(&stored.HttpWeb.Enabled, &resolved.HttpWeb.Enabled, "http_web.enabled", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveBoolInPlace(&stored.HttpsWeb.TlsSelfManaged, &resolved.HttpsWeb.TlsSelfManaged, "https_web.tls_self_managed", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveStringInPlace(&stored.HttpsWeb.AcmeHosts, &resolved.HttpsWeb.AcmeHosts, "https_web.acme_hosts", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveStringInPlace(&stored.HttpsWeb.AcmeEmail, &resolved.HttpsWeb.AcmeEmail, "https_web.acme_email", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveStringInPlace(&stored.Cluster.Listen, &resolved.Cluster.Listen, "cluster.listen", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveStringInPlace(&stored.Cluster.EnrollmentListen, &resolved.Cluster.EnrollmentListen, "cluster.enrollment_listen", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveBoolInPlace(&stored.Auth.PasswordLoginEnabled, &resolved.Auth.PasswordLoginEnabled, "auth.password_login_enabled", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveBoolInPlace(&stored.Auth.RequirePasskey, &resolved.Auth.RequirePasskey, "auth.require_passkey", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveBoolInPlace(&stored.Backup.Enabled, &resolved.Backup.Enabled, "backup.enabled", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveStringInPlace(&stored.Backup.S3AccessKeyID, &resolved.Backup.S3AccessKeyID, "backup.s3_access_key_id", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveStringInPlace(&stored.Backup.S3Bucket, &resolved.Backup.S3Bucket, "backup.s3_bucket", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveStringInPlace(&stored.Backup.S3Path, &resolved.Backup.S3Path, "backup.s3_path", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveStringInPlace(&stored.Backup.S3Region, &resolved.Backup.S3Region, "backup.s3_region", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveStringInPlace(&stored.Backup.S3Endpoint, &resolved.Backup.S3Endpoint, "backup.s3_endpoint", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveBoolInPlace(&stored.LargeAssets.UseSeparateS3, &resolved.LargeAssets.UseSeparateS3, "large_assets.use_separate_s3", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveStringInPlace(&stored.LargeAssets.S3AccessKeyID, &resolved.LargeAssets.S3AccessKeyID, "large_assets.s3_access_key_id", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveStringInPlace(&stored.LargeAssets.S3Bucket, &resolved.LargeAssets.S3Bucket, "large_assets.s3_bucket", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveStringInPlace(&stored.LargeAssets.S3Path, &resolved.LargeAssets.S3Path, "large_assets.s3_path", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveStringInPlace(&stored.LargeAssets.S3Region, &resolved.LargeAssets.S3Region, "large_assets.s3_region", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := resolveStringInPlace(&stored.LargeAssets.S3Endpoint, &resolved.LargeAssets.S3Endpoint, "large_assets.s3_endpoint", resolveRef); err != nil {
		return nil, nil, err
	}
	if err := validateResolvedSettings(&resolved); err != nil {
		return nil, nil, err
	}
	return &stored, &resolved, nil
}

func resolveStringInPlace(stored, resolved *apigen.StringSetting, field string, resolveRef func(*apigen.PlainValueRef) (string, bool, error)) error {
	if stored == nil || resolved == nil {
		return fmt.Errorf("%s is required", field)
	}
	ref := stored.Value.Value.PlainValueRef
	if ref == nil || !ref.Valid() {
		return nil
	}
	value, ok, err := resolveRef(ref)
	if err != nil {
		return err
	}
	if !ok {
		return fmt.Errorf("%s plain value ref was not found", field)
	}
	resolved.Value.Value = apigen.StringSettingValueValueOneof{Literal: &value}
	return nil
}

func resolveBoolInPlace(stored, resolved *apigen.BoolSetting, field string, resolveRef func(*apigen.PlainValueRef) (string, bool, error)) error {
	if stored == nil || resolved == nil {
		return fmt.Errorf("%s is required", field)
	}
	ref := stored.Value.Value.PlainValueRef
	if ref == nil || !ref.Valid() {
		return nil
	}
	value, ok, err := resolveRef(ref)
	if err != nil {
		return err
	}
	if !ok {
		return fmt.Errorf("%s plain value ref was not found", field)
	}
	parsed, err := strconv.ParseBool(strings.TrimSpace(value))
	if err != nil {
		return fmt.Errorf("%s referenced plain value must be true or false", field)
	}
	resolved.Value.Value = apigen.BoolSettingValueValueOneof{Literal: &parsed}
	return nil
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

func validateResolvedSettings(settings *apigen.ClusterSettings) error {
	httpEnabled := literalBool(settings.HttpWeb.Enabled)
	httpsEnabled := literalBool(settings.HttpsWeb.Enabled)
	httpListen := literalString(settings.HttpWeb.Listen)
	httpsListen := literalString(settings.HttpsWeb.Listen)
	if !httpEnabled && !httpsEnabled {
		return fmt.Errorf("at least one of http_web.enabled or https_web.enabled must be true")
	}
	if httpEnabled {
		if err := validateListenValue("http_web.listen", httpListen); err != nil {
			return err
		}
	}
	if httpsEnabled {
		if err := validateListenValue("https_web.listen", httpsListen); err != nil {
			return err
		}
	}
	if httpEnabled && httpsEnabled && strings.TrimSpace(httpListen) == strings.TrimSpace(httpsListen) {
		return fmt.Errorf("http_web.listen and https_web.listen must differ when both servers are enabled")
	}
	if err := validateListenValue("cluster.listen", literalString(settings.Cluster.Listen)); err != nil {
		return err
	}
	if err := validateListenValue("cluster.enrollment_listen", literalString(settings.Cluster.EnrollmentListen)); err != nil {
		return err
	}
	return nil
}

func validateListenValue(field, value string) error {
	value = strings.TrimSpace(value)
	if value == "" {
		return fmt.Errorf("%s is required", field)
	}
	host, port, err := net.SplitHostPort(value)
	if err != nil || port == "" {
		return fmt.Errorf("%s must be a listen address like :8080", field)
	}
	if addr, err := netip.ParseAddr(host); err == nil && addr.Is4In6() {
		return fmt.Errorf("%s must use the plain IPv4 form, not %q", field, host)
	}
	return nil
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

func settingsSecretRefs(settings *apigen.ClusterSettings) []apigen.Maybe[apigen.SecretRef] {
	return []apigen.Maybe[apigen.SecretRef]{
		settings.HttpsWeb.TlsCertPem,
		settings.Repo.GithubToken,
		settings.Backup.S3SecretAccessKey,
		settings.LargeAssets.S3SecretAccessKey,
	}
}

func (h *Handler) validateSecretRef(ref apigen.Maybe[apigen.SecretRef]) error {
	if !ref.Present || !ref.Value.Valid() {
		return nil
	}
	if _, ok := h.Secrets.MetaByRef(ref.Value.Ref()); !ok {
		return SecretNotFoundErr
	}
	return nil
}
