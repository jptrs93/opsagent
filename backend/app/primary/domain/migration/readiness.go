// Package migration reports what a cluster holds of the preparation for the
// migration to the next storage format. docs/engineering/go-migration-preparation.md
// states the preparation.
package migration

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"maps"
	"net"
	"net/netip"
	"slices"
	"strings"

	"github.com/go-webauthn/webauthn/protocol/webauthncose"
	"github.com/go-webauthn/webauthn/webauthn"
	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/lib/clustersettings"
	"github.com/jptrs93/opsagent/backend/lib/founding"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

var memberStatuses = []int64{
	int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL),
	int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_UNHEALTHY),
	int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_DRAINING),
	int64(apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_MISSING),
}

// Readiness is the preparation of the cluster and what storage keeps of the
// next format.
func Readiness(store *state.Engine, cfg *systemconfig.Service, storage *Storage) *apigen.MigrationReadiness {
	out := readiness(store, cfg)
	out.Storage = apigen.Some(storage.Progress().Wire())
	return out
}

func readiness(store *state.Engine, cfg *systemconfig.Service) *apigen.MigrationReadiness {
	ctx := context.Background()
	q := store.Queries()
	out := &apigen.MigrationReadiness{}
	_, out.RootPrepared = secrets.Founding(q)
	out.Ready = out.RootPrepared
	keys := erru.Must(q.ListMigrationNodeKeys(ctx))
	for _, n := range erru.Must(q.ListNodeRows(ctx, memberStatuses)) {
		if n.Event.NodeID == store.Self().ID {
			continue
		}
		_, stated := keys[n.Event.NodeID]
		out.Nodes = append(out.Nodes, apigen.MigrationNode{NodeID: n.Event.NodeID, Name: n.Event.Value.Operator.Name, KeyStated: stated})
		out.Ready = out.Ready && stated
	}
	versions := erru.Must(q.ListViewDeploymentVersions(ctx))
	out.Blockers = slices.Concat(passkeyBlockers(erru.Must(q.ListUsers(ctx))), settingBlockers(cfg), listenerBlockers(versions))
	out.SharedHostnames = sharedHostnames(erru.Must(q.ListActiveDeployments(ctx)))
	out.SettingSecrets = settingSecrets(ctx, q, cfg)
	out.Ready = out.Ready && len(out.Blockers) == 0
	return out
}

func es256(c apigen.WebAuthnCredential) bool {
	var credential webauthn.Credential
	if json.Unmarshal(c.Data, &credential) != nil {
		return false
	}
	return ES256(&credential)
}

// ES256 reports whether the passkey is one the next storage format holds.
func ES256(credential *webauthn.Credential) bool {
	key, err := webauthncose.ParsePublicKey(credential.PublicKey)
	if err != nil {
		return false
	}
	ec, ok := key.(webauthncose.EC2PublicKeyData)
	return ok && ec.Algorithm == int64(webauthncose.AlgES256) && ec.Curve == int64(webauthncose.P256)
}

func passkeyBlockers(users []apigen.User) []apigen.MigrationBlocker {
	var out []apigen.MigrationBlocker
	for _, u := range users {
		if !slices.ContainsFunc(u.Authentication.Credentials, func(c apigen.WebAuthnCredential) bool { return !es256(c) }) {
			continue
		}
		out = append(out, apigen.MigrationBlocker{Kind: apigen.MigrationBlockerKind_MIGRATION_BLOCKER_KIND_PASSKEY_ALGORITHM, ID: u.ID, Name: u.Name.Value})
	}
	return out
}

func bindsAnAddress(listen string) bool {
	host, _, err := net.SplitHostPort(listen)
	if err != nil {
		return false
	}
	if host == "" {
		return true
	}
	_, err = netip.ParseAddr(host)
	return err == nil
}

// ErrSettings refuses cluster settings the next storage format cannot hold.
var ErrSettings = errors.New("the next storage format cannot hold these settings")

// CheckSettings is the rule on a change of the cluster settings: resolved,
// the settings a change leaves with each value in place of its reference,
// must have a form in the next storage format.
func CheckSettings(resolved *apigen.ClusterSettings) error {
	https := clustersettings.LiteralBool(resolved.HttpsWeb.Enabled)
	if https && clustersettings.LiteralBool(resolved.HttpWeb.Enabled) {
		return fmt.Errorf("%w: the Web UI is served over HTTP or over HTTPS, and not over both", ErrSettings)
	}
	web, name := resolved.HttpWeb.Listen, "http_web.listen"
	if https {
		web, name = resolved.HttpsWeb.Listen, "https_web.listen"
	}
	if !bindsAnAddress(clustersettings.LiteralString(web)) {
		return fmt.Errorf("%w: %s takes an IP address or a port alone, and not a host name", ErrSettings, name)
	}
	if !bindsAnAddress(clustersettings.LiteralString(resolved.Cluster.Listen)) {
		return fmt.Errorf("%w: cluster.listen takes an IP address or a port alone, and not a host name", ErrSettings)
	}
	return nil
}

func settingBlockers(cfg *systemconfig.Service) []apigen.MigrationBlocker {
	s := cfg.Snapshot().Settings
	https := cfg.MustLoadBoolSetting(s.HttpsWeb.Enabled)
	var out []apigen.MigrationBlocker
	if https && cfg.MustLoadBoolSetting(s.HttpWeb.Enabled) {
		out = append(out, apigen.MigrationBlocker{Kind: apigen.MigrationBlockerKind_MIGRATION_BLOCKER_KIND_HTTP_BESIDE_HTTPS, Name: "http_web.enabled"})
	}
	web, name := s.HttpWeb.Listen, "http_web.listen"
	if https {
		web, name = s.HttpsWeb.Listen, "https_web.listen"
	}
	for _, l := range []struct {
		name    string
		setting apigen.StringSetting
	}{{name, web}, {"cluster.listen", s.Cluster.Listen}} {
		if !bindsAnAddress(cfg.MustLoadStringSetting(l.setting)) {
			out = append(out, apigen.MigrationBlocker{Kind: apigen.MigrationBlockerKind_MIGRATION_BLOCKER_KIND_LISTEN_HOSTNAME, Name: l.name})
		}
	}
	return out
}

func listensOnAnyNode(d *apigen.Deployment) bool {
	for _, i := range d.Spec.Networking.Ingress {
		for _, l := range i.Listen {
			if l.Node.Present && l.Node.Value.Value.Any != nil {
				return true
			}
		}
	}
	return false
}

func listenerBlockers(versions []*apigen.DeploymentRecord) []apigen.MigrationBlocker {
	var out []apigen.MigrationBlocker
	for _, v := range versions {
		d := &v.Deployment
		if !listensOnAnyNode(d) || slices.ContainsFunc(out, func(b apigen.MigrationBlocker) bool { return b.ID == d.ID }) {
			continue
		}
		out = append(out, apigen.MigrationBlocker{Kind: apigen.MigrationBlockerKind_MIGRATION_BLOCKER_KIND_ANY_NODE_LISTENER, ID: d.ID, Name: d.Name})
	}
	return out
}

// settingSecrets lists the settings that pin a secret of a space. The
// primary of the next format opens the secret of a setting with its master,
// which seals a system secret alone.
func settingSecrets(ctx context.Context, q *pq.Queries, cfg *systemconfig.Service) []apigen.MigrationSettingSecret {
	s := cfg.Snapshot().Settings
	pins := []struct {
		setting string
		ref     apigen.Maybe[apigen.SecretRef]
		read    bool
	}{
		{"https_web.tls_cert_pem", s.HttpsWeb.TlsCertPem, cfg.MustLoadBoolSetting(s.HttpsWeb.Enabled)},
		{"repo.github_token", s.Repo.GithubToken, true},
		{"backup.s3_secret_access_key", s.Backup.S3SecretAccessKey, cfg.MustLoadBoolSetting(s.Backup.Enabled)},
		{"large_assets.s3_secret_access_key", s.LargeAssets.S3SecretAccessKey, cfg.MustLoadBoolSetting(s.LargeAssets.UseSeparateS3)},
	}
	var out []apigen.MigrationSettingSecret
	for _, p := range pins {
		if !p.read || !p.ref.Present {
			continue
		}
		secret := erru.Must(q.GetSecretRowByID(ctx, p.ref.Value.SecretID))
		if secret.SpaceID == laws.SystemSpaceID {
			continue
		}
		space := erru.Must(q.GetSpace(ctx, secret.SpaceID))
		out = append(out, apigen.MigrationSettingSecret{Setting: p.setting, Secret: secret.Key, Space: space.Name})
	}
	return out
}

// sharedHostnames reads latest, the latest version of each deployment.
func sharedHostnames(latest []*apigen.DeploymentRecord) []apigen.MigrationSharedHostname {
	by := map[string][]string{}
	for _, v := range latest {
		seen := map[string]bool{}
		for _, i := range v.Deployment.Spec.Networking.Ingress {
			host := strings.ToLower(i.Hostname)
			if !seen[host] {
				seen[host] = true
				by[host] = append(by[host], v.Deployment.Name)
			}
		}
	}
	var out []apigen.MigrationSharedHostname
	for _, host := range slices.Sorted(maps.Keys(by)) {
		if len(by[host]) > 1 {
			slices.Sort(by[host])
			out = append(out, apigen.MigrationSharedHostname{Hostname: host, Deployments: by[host]})
		}
	}
	return out
}

type Public struct {
	Nonce                 []byte            `json:"nonce"`
	RootCommitment        []byte            `json:"root_commitment"`
	RootSigningPublicKey  []byte            `json:"root_signing_public_key"`
	NodeSigningPublicKeys map[uint64][]byte `json:"node_signing_public_keys"`
	TenantID              []byte            `json:"tenant_id"`
	Root                  founding.Root     `json:"root"`
	RecoverySlots         []founding.Slot   `json:"recovery_slots"`
}

func PublicFounding(q *pq.Queries) (Public, bool) {
	p, held := secrets.Founding(q)
	if !held {
		return Public{}, false
	}
	keys := erru.Must(q.ListMigrationNodeKeys(context.Background()))
	keys[p.LeaderNodeID] = p.LeaderSigningPublicKey
	return Public{
		Nonce:                 p.Nonce,
		RootCommitment:        p.Root.Commitment(),
		RootSigningPublicKey:  p.RootSigningPublicKey,
		NodeSigningPublicKeys: keys,
		TenantID:              p.TenantID,
		Root:                  p.Root,
		RecoverySlots:         p.RecoverySlots,
	}, true
}
