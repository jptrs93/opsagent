package clustersettings

import (
	"errors"
	"fmt"
	"net"
	"net/http"
	"net/netip"
	"strconv"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// InvalidErr is the refusal of settings that break a rule. A refusal that
// states a law or an access keeps it.
func InvalidErr(err error) error {
	refusal := apigen.NewApiErr(err.Error(), "settings_invalid", http.StatusBadRequest)
	var (
		law    *apigen.LawError
		access *apigen.AccessError
	)
	switch {
	case errors.As(err, &law):
		return &apigen.LawError{Law: law.Law, Paths: law.Paths, Cause: refusal}
	case errors.As(err, &access):
		return &apigen.AccessError{Verb: access.Verb, Kind: access.Kind, Paths: access.Paths, Cause: refusal}
	}
	return refusal
}

// ErrNoPlainValue is what a resolver of plain value versions returns for a
// plain value that does not exist.
var ErrNoPlainValue = errors.New("the plain value does not exist")

func place(group, setting uint64) apigen.At { return apigen.At{}.F(2).F(group).F(setting) }

// settingAt is the place of a setting in the system config, by the name a
// refusal gives it.
var settingAt = map[string]apigen.At{
	"http_web.enabled":              place(1, 1),
	"http_web.listen":               place(1, 2),
	"https_web.enabled":             place(2, 1),
	"https_web.listen":              place(2, 2),
	"https_web.tls_self_managed":    place(2, 3),
	"https_web.acme_hosts":          place(2, 5),
	"https_web.acme_email":          place(2, 6),
	"cluster.listen":                place(3, 1),
	"backup.enabled":                place(5, 1),
	"backup.s3_access_key_id":       place(5, 2),
	"backup.s3_bucket":              place(5, 4),
	"backup.s3_path":                place(5, 5),
	"backup.s3_region":              place(5, 6),
	"backup.s3_endpoint":            place(5, 7),
	"large_assets.use_separate_s3":  place(6, 1),
	"large_assets.s3_access_key_id": place(6, 2),
	"large_assets.s3_bucket":        place(6, 4),
	"large_assets.s3_path":          place(6, 5),
	"large_assets.s3_region":        place(6, 6),
	"large_assets.s3_endpoint":      place(6, 7),
	"auth.password_login_enabled":   place(7, 1),
	"auth.require_passkey":          place(7, 2),
}

// resolve is the value of the plain value version that the setting named
// field takes its value from.
func resolve(ref *apigen.PlainValueRef, field string, resolveRef func(*apigen.PlainValueRef) (string, bool, error)) (string, error) {
	value, ok, err := resolveRef(ref)
	at := settingAt[field].F(1).Alt(2)
	notFound := fmt.Errorf("%s plain value ref was not found", field)
	switch {
	case errors.Is(err, ErrNoPlainValue):
		return "", apigen.NoAccess(apigen.AuthzVerb_AUTHZ_VERB_VIEW, apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_PLAIN_VALUE, notFound, at.F(1))
	case err != nil:
		return "", err
	case !ok:
		return "", apigen.Breaks(apigen.LawPlainValueRefVersionExists, notFound, at)
	}
	return value, nil
}

func LiteralString(s apigen.StringSetting) string {
	if s.Value.Value.Literal == nil {
		return ""
	}
	return *s.Value.Value.Literal
}

func LiteralBool(s apigen.BoolSetting) bool {
	return s.Value.Value.Literal != nil && *s.Value.Value.Literal
}

// Validate is the rules of the cluster settings. resolveRef gives the value
// of a plain value version a setting names. It returns the settings with
// their defaults stated, and those settings with each named plain value
// replaced by its value. A refusal names its place in the system config.
func Validate(req *apigen.ClusterSettings, resolveRef func(*apigen.PlainValueRef) (string, bool, error)) (*apigen.ClusterSettings, *apigen.ClusterSettings, error) {
	if req == nil {
		return nil, nil, fmt.Errorf("settings are required")
	}
	stored := NormalizeSettings(*req)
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
	if err := ValidateResolved(&resolved); err != nil {
		return nil, nil, err
	}
	return &stored, &resolved, nil
}

func resolveStringInPlace(stored, resolved *apigen.StringSetting, field string, resolveRef func(*apigen.PlainValueRef) (string, bool, error)) error {
	if stored == nil || resolved == nil {
		return fmt.Errorf("%s is required", field)
	}
	ref := stored.Value.Value.PlainValueRef
	if ref == nil {
		return nil
	}
	value, err := resolve(ref, field, resolveRef)
	if err != nil {
		return err
	}
	resolved.Value.Value = apigen.StringSettingValueValueOneof{Literal: &value}
	return nil
}

func resolveBoolInPlace(stored, resolved *apigen.BoolSetting, field string, resolveRef func(*apigen.PlainValueRef) (string, bool, error)) error {
	if stored == nil || resolved == nil {
		return fmt.Errorf("%s is required", field)
	}
	ref := stored.Value.Value.PlainValueRef
	if ref == nil {
		return nil
	}
	value, err := resolve(ref, field, resolveRef)
	if err != nil {
		return err
	}
	parsed, err := strconv.ParseBool(strings.TrimSpace(value))
	if err != nil {
		return apigen.Breaks(apigen.LawBoolSettingReferencedValueIsBool, fmt.Errorf("%s referenced plain value must be true or false", field), settingAt[field])
	}
	resolved.Value.Value = apigen.BoolSettingValueValueOneof{Literal: &parsed}
	return nil
}

// ValidateResolved is the rules of the settings once every plain value a
// setting names is replaced by its value.
func ValidateResolved(settings *apigen.ClusterSettings) error {
	httpEnabled := LiteralBool(settings.HttpWeb.Enabled)
	httpsEnabled := LiteralBool(settings.HttpsWeb.Enabled)
	httpListen := LiteralString(settings.HttpWeb.Listen)
	httpsListen := LiteralString(settings.HttpsWeb.Listen)
	if !httpEnabled && !httpsEnabled {
		return apigen.Breaks(apigen.LawClusterSettingsAWebListenerEnabled, fmt.Errorf("at least one of http_web.enabled or https_web.enabled must be true"))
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
		return apigen.Breaks(apigen.LawClusterSettingsWebListenersDiffer, fmt.Errorf("http_web.listen and https_web.listen must differ when both servers are enabled"))
	}
	if err := validateListenValue("cluster.listen", LiteralString(settings.Cluster.Listen)); err != nil {
		return err
	}
	return nil
}

func validateListenValue(field, value string) error {
	invalid := func(format string, args ...any) error {
		return apigen.Breaks(apigen.LawClusterSettingsListenAddressesValid, fmt.Errorf(format, args...), settingAt[field])
	}
	value = strings.TrimSpace(value)
	if value == "" {
		return invalid("%s is required", field)
	}
	host, port, err := net.SplitHostPort(value)
	if err != nil || port == "" {
		return invalid("%s must be a listen address like :8080", field)
	}
	if addr, err := netip.ParseAddr(host); err == nil && addr.Is4In6() {
		return invalid("%s must use the plain IPv4 form, not %q", field, host)
	}
	return nil
}

func NormalizeSettings(settings apigen.ClusterSettings) apigen.ClusterSettings {
	apigen.FillClusterSettingDefaults(&settings)
	return settings
}
