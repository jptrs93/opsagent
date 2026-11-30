package webuihandler

import (
	"github.com/jptrs93/opsagent/backend/apigen"
)

func (h *Handler) settingsUseSecretID(ids map[uint64]struct{}) bool {
	return len(h.settingsSecretRefDetails(ids)) > 0
}

func (h *Handler) settingsUsePlainValueID(ids map[uint64]struct{}) bool {
	return len(h.settingsPlainValueRefDetails(ids)) > 0
}

// settingsSecretRefDetails renders "cluster settings (<field>)" lines for
// every settings field pinning a value of one of the secret ids, deduped
// across the live settings and any unfinished asset-migration snapshots.
func (h *Handler) settingsSecretRefDetails(ids map[uint64]struct{}) []string {
	if h.SystemConfig == nil {
		return nil
	}
	var out []string
	seen := map[string]bool{}
	for _, settings := range []apigen.ClusterSettings{h.SystemConfig.Snapshot().Settings} {
		refs := []struct {
			field string
			ref   apigen.Maybe[apigen.SecretRef]
		}{
			{"HTTPS web TLS certificate", settings.HttpsWeb.TlsCertPem},
			{"GitHub token", settings.Repo.GithubToken},
			{"backup S3 secret access key", settings.Backup.S3SecretAccessKey},
			{"large-assets S3 secret access key", settings.LargeAssets.S3SecretAccessKey},
		}
		for _, ref := range refs {
			if !ref.ref.Present || !ref.ref.Value.Valid() {
				continue
			}
			if _, ok := ids[ref.ref.Value.SecretID]; ok && !seen[ref.field] {
				seen[ref.field] = true
				out = append(out, "cluster settings ("+ref.field+")")
			}
		}
	}
	return out
}

// settingsPlainValueRefDetails is settingsSecretRefDetails for plain value references.
func (h *Handler) settingsPlainValueRefDetails(ids map[uint64]struct{}) []string {
	if h.SystemConfig == nil {
		return nil
	}
	var out []string
	seen := map[string]bool{}
	for _, settings := range []apigen.ClusterSettings{h.SystemConfig.Snapshot().Settings} {
		refs := []struct {
			field string
			ref   *apigen.PlainValueRef
		}{
			{"HTTP web enabled", settings.HttpWeb.Enabled.Value.Value.PlainValueRef},
			{"HTTP web listen", settings.HttpWeb.Listen.Value.Value.PlainValueRef},
			{"HTTPS web enabled", settings.HttpsWeb.Enabled.Value.Value.PlainValueRef},
			{"HTTPS web listen", settings.HttpsWeb.Listen.Value.Value.PlainValueRef},
			{"HTTPS web self-managed TLS", settings.HttpsWeb.TlsSelfManaged.Value.Value.PlainValueRef},
			{"HTTPS web ACME hosts", settings.HttpsWeb.AcmeHosts.Value.Value.PlainValueRef},
			{"HTTPS web ACME email", settings.HttpsWeb.AcmeEmail.Value.Value.PlainValueRef},
			{"password login enabled", settings.Auth.PasswordLoginEnabled.Value.Value.PlainValueRef},
			{"require passkey sign-in", settings.Auth.RequirePasskey.Value.Value.PlainValueRef},
			{"cluster listen", settings.Cluster.Listen.Value.Value.PlainValueRef},
			{"cluster enrollment listen", settings.Cluster.EnrollmentListen.Value.Value.PlainValueRef},
			{"backup enabled", settings.Backup.Enabled.Value.Value.PlainValueRef},
			{"backup S3 access key id", settings.Backup.S3AccessKeyID.Value.Value.PlainValueRef},
			{"backup S3 bucket", settings.Backup.S3Bucket.Value.Value.PlainValueRef},
			{"backup S3 path", settings.Backup.S3Path.Value.Value.PlainValueRef},
			{"backup S3 region", settings.Backup.S3Region.Value.Value.PlainValueRef},
			{"backup S3 endpoint", settings.Backup.S3Endpoint.Value.Value.PlainValueRef},
			{"large-assets separate S3", settings.LargeAssets.UseSeparateS3.Value.Value.PlainValueRef},
			{"large-assets S3 access key id", settings.LargeAssets.S3AccessKeyID.Value.Value.PlainValueRef},
			{"large-assets S3 bucket", settings.LargeAssets.S3Bucket.Value.Value.PlainValueRef},
			{"large-assets S3 path", settings.LargeAssets.S3Path.Value.Value.PlainValueRef},
			{"large-assets S3 region", settings.LargeAssets.S3Region.Value.Value.PlainValueRef},
			{"large-assets S3 endpoint", settings.LargeAssets.S3Endpoint.Value.Value.PlainValueRef},
			{"large-assets keep local copy", settings.LargeAssets.KeepLocalCopy.Value.Value.PlainValueRef},
			{"archive logs and metrics", settings.Archive.Enabled.Value.Value.PlainValueRef},
			{"archive S3 path", settings.Archive.S3Path.Value.Value.PlainValueRef},
		}
		for _, ref := range refs {
			if ref.ref == nil || !ref.ref.Valid() {
				continue
			}
			if _, ok := ids[ref.ref.PlainValueID]; ok && !seen[ref.field] {
				seen[ref.field] = true
				out = append(out, "cluster settings ("+ref.field+")")
			}
		}
	}
	return out
}
