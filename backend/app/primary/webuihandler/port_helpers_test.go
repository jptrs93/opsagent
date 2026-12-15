package webuihandler

import (
	"context"
	"hash/fnv"
	"net/netip"
	"path/filepath"
	"testing"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func ensureTestNode(store *state.Engine, name, identifier string) *state.Node {
	h := fnv.New32a()
	h.Write([]byte(identifier))
	sum := h.Sum32()
	addr := netip.AddrFrom4([4]byte{10, byte(sum >> 16), byte(sum >> 8), byte(sum)})
	return nodestest.EnsureNode(store, name, identifier, addr, "")
}

// reportHosts states the report of the node with the host addresses.
func reportHosts(store *state.Engine, node *state.Node, hosts ...apigen.IpAddress) *state.Node {
	return nodestest.Report(store, node.ID, func(r *apigen.NodeReported) {
		r.WgPublicKey, r.HostAddresses = statetest.WGKeyOf(node.Identifier), hosts
	})
}

func allowEffect(delegationAllowed bool) apigen.AuthzEffect {
	return apigen.AuthzEffect{Value: apigen.AuthzEffectValueOneof{Allow: &apigen.AuthzAllow{DelegationAllowed: delegationAllowed}}}
}

func denyEffect(delegatedOnly bool) apigen.AuthzEffect {
	return apigen.AuthzEffect{Value: apigen.AuthzEffectValueOneof{Deny: &apigen.AuthzDeny{DelegatedOnly: delegatedOnly}}}
}

func allSpacesExcluding(ids ...uint64) apigen.AuthzSpaceSelector {
	return apigen.AuthzSpaceSelector{AllSpacesExcluding: apigen.Some(apigen.SpaceIdList{Values: ids})}
}

func exactSpaces(ids ...uint64) apigen.AuthzSpaceSelector {
	return apigen.AuthzSpaceSelector{ExactSpaces: apigen.Some(apigen.SpaceIdList{Values: ids})}
}

func scoped(space uint64) apigen.AuthzSpaceScope {
	if space == 0 {
		return apigen.AuthzSpaceScope{AllSpaces: true}
	}
	return apigen.AuthzSpaceScope{ExactSpaces: apigen.Some(apigen.SpaceIdList{Values: []uint64{space}})}
}
func deploymentAccess(space, id uint64, effect apigen.AuthzEffect, verbs ...apigen.AuthzVerb) *apigen.AuthzRule {
	r := &apigen.AuthzRule{Effect: effect}
	d := &apigen.AuthzDeploymentRule{}
	if id != 0 {
		d.Scope.Value.Deployments = &apigen.AuthzDeploymentValues{Values: []uint64{id}}
	} else {
		s := scoped(space)
		d.Scope.Value.Spaces = &s
	}
	for _, v := range verbs {
		switch v {
		case vView:
			d.Permissions = append(d.Permissions, apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_VIEW)
		case vViewLogs:
			d.Permissions = append(d.Permissions, apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_VIEW_LOGS)
		case vUpdate, vCreate:
			d.Permissions = append(d.Permissions, apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_WRITE)
		case hostMountPermission:
			d.Permissions = append(d.Permissions, apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_USE_HOST_MOUNTS)
		case hostNetworkPermission:
			d.Permissions = append(d.Permissions, apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_USE_HOST_NETWORK)
		case privilegedPortsPermission:
			d.Permissions = append(d.Permissions, apigen.AuthzDeploymentPermission_AUTHZ_DEPLOYMENT_PERMISSION_USE_PRIVILEGED_PORTS)
		}
	}
	r.Kind.Value.Deployment = d
	return r
}
func plainViewer(space uint64) *apigen.AuthzRule {
	r := &apigen.AuthzRule{Effect: allowEffect(true)}
	r.Kind.Value.PlainValue = &apigen.AuthzPlainValueRule{Permissions: []apigen.AuthzPlainValuePermission{apigen.AuthzPlainValuePermission_AUTHZ_PLAIN_VALUE_PERMISSION_VIEW}, Spaces: scoped(space)}
	return r
}
func nodeViewer(logs bool) *apigen.AuthzRule {
	r := &apigen.AuthzRule{Effect: allowEffect(true)}
	r.Kind.Value.Node = &apigen.AuthzNodeRule{Permissions: []apigen.AuthzNodePermission{apigen.AuthzNodePermission_AUTHZ_NODE_PERMISSION_VIEW}}
	if logs {
		r.Kind.Value.Node.Permissions = append(r.Kind.Value.Node.Permissions, apigen.AuthzNodePermission_AUTHZ_NODE_PERMISSION_VIEW_LOGS)
	}
	return r
}
func spaceBinding(argID uint32, ids ...uint64) apigen.AuthzArgumentBinding {
	return apigen.AuthzArgumentBinding{
		ArgumentID: argID,
		Values:     apigen.AuthzArgumentValues{Value: apigen.AuthzArgumentValuesValueOneof{Spaces: &apigen.AuthzSpaceValues{Values: ids}}},
	}
}

func templateSource(templateID uint64, args ...apigen.AuthzArgumentBinding) apigen.AuthzGrantSource {
	return apigen.AuthzGrantSource{Value: apigen.AuthzGrantSourceValueOneof{Template: &apigen.AuthzTemplateGrant{TemplateID: templateID, Args: args}}}
}

func templateGrant(userID, templateID uint64, args ...apigen.AuthzArgumentBinding) *apigen.AuthzGrant {
	return &apigen.AuthzGrant{Users: authz.ExactUsers(userID), Grant: templateSource(templateID, args...)}
}

func clusterAdminGrant(userID uint64) *apigen.AuthzGrant {
	return templateGrant(userID, authz.ClusterAdminTemplateID)
}

func ruleGrant(userID uint64, rule *apigen.AuthzRule) *apigen.AuthzGrant {
	return &apigen.AuthzGrant{Users: authz.ExactUsers(userID), Grant: ruleSource(rule)}
}

func ruleSource(rule *apigen.AuthzRule) apigen.AuthzGrantSource {
	return authz.Direct(*rule)
}

func grantForAll(name string, rule *apigen.AuthzRule) *apigen.AuthzGrant {
	return &apigen.AuthzGrant{Name: apigen.Some(name), Users: authz.AllUsersExcluding(), Grant: ruleSource(rule)}
}

func remoteContainer(image string) apigen.Workload {
	return apigen.Workload{Value: apigen.WorkloadValueOneof{Container: &apigen.ContainerSpec{
		Source:          apigen.ContainerSource{Value: apigen.ContainerSourceValueOneof{RemoteImage: &apigen.RemoteImage{Image: image}}},
		UpgradeStrategy: apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE,
	}}}
}

func nixContainer(repo, flake, version string) apigen.Workload {
	return apigen.Workload{Value: apigen.WorkloadValueOneof{Container: &apigen.ContainerSpec{
		Source:          apigen.ContainerSource{Value: apigen.ContainerSourceValueOneof{NixImageBuild: &apigen.NixImageBuild{Repo: repo, Flake: flake}}},
		Version:         version,
		UpgradeStrategy: apigen.ContainerUpgradeStrategy_CONTAINER_UPGRADE_STRATEGY_RECREATE,
	}}}
}

func literalEnv(value string) apigen.EnvVar {
	return apigen.EnvVar{Value: apigen.EnvVarValueOneof{Literal: &apigen.LiteralEnv{Value: value}}}
}

func addressEnv(deploymentID, spaceID uint64) apigen.EnvVar {
	return apigen.EnvVar{Value: apigen.EnvVarValueOneof{Address: &apigen.AddressEnv{DeploymentID: deploymentID, SpaceID: spaceID}}}
}

func secretEnv(ref apigen.ValueRef) apigen.EnvVar {
	return apigen.EnvVar{Value: apigen.EnvVarValueOneof{Secret: &apigen.SecretEnv{Secret: apigen.SecretRef{SecretID: ref.ID, Version: ref.Version}}}}
}

func plainValueEnv(ref apigen.ValueRef) apigen.EnvVar {
	return apigen.EnvVar{Value: apigen.EnvVarValueOneof{PlainValue: &apigen.PlainValueEnv{PlainValue: apigen.PlainValueRef{PlainValueID: ref.ID, Version: ref.Version}}}}
}

func tlsPassthroughIngress(hostname string, containerPort uint32, listen ...apigen.IngressListen) apigen.Ingress {
	return apigen.Ingress{
		Hostname: hostname,
		Listen:   listen,
		Config:   apigen.IngressConfig{Value: apigen.IngressConfigValueOneof{TlsPassthrough: &apigen.TlsPassthroughConfig{ContainerPort: containerPort}}},
	}
}

func mustPrefixes(values ...string) []apigen.IpPrefix {
	out := make([]apigen.IpPrefix, 0, len(values))
	for _, v := range values {
		pfx, err := apigen.ParsePrefix(v)
		if err != nil {
			addr, aerr := netip.ParseAddr(v)
			if aerr != nil {
				panic(err)
			}
			pfx = apigen.PrefixOf(netip.PrefixFrom(addr, addr.BitLen()))
		}
		out = append(out, pfx)
	}
	return out
}

func optID(id uint64) apigen.Maybe[uint64] {
	if id == 0 {
		return apigen.Maybe[uint64]{}
	}
	return apigen.Some(id)
}

func idOf(m apigen.Maybe[uint64]) uint64 {
	if !m.Present {
		return 0
	}
	return m.Value
}

func tlsPassthroughIngressOnPort(hostname string, containerPort, hostPort uint32) apigen.Ingress {
	ing := tlsPassthroughIngress(hostname, containerPort)
	ing.Config.Value.TlsPassthrough.HostPort = apigen.Some(hostPort)
	return ing
}

func httpsIngress(hostname string, containerPort uint32, cert apigen.Maybe[apigen.CertSource]) apigen.Ingress {
	return apigen.Ingress{
		Hostname: hostname,
		Config:   apigen.IngressConfig{Value: apigen.IngressConfigValueOneof{Https: &apigen.HttpsConfig{ContainerPort: containerPort, BackendProtocol: apigen.HttpBackendProtocol_HTTP_BACKEND_PROTOCOL_HTTP1, CertSource: cert}}},
	}
}

func secretCertSource(ref apigen.ValueRef) apigen.Maybe[apigen.CertSource] {
	return apigen.Some(apigen.CertSource{Value: apigen.CertSourceValueOneof{Secret: &apigen.SecretCertSource{Secret: secretRefOf(ref)}}})
}

func secretRefOf(ref apigen.ValueRef) apigen.SecretRef {
	return apigen.SecretRef{SecretID: ref.ID, Version: ref.Version}
}

func assetRefOf(ref apigen.ValueRef) apigen.AssetRef {
	return apigen.AssetRef{AssetID: ref.ID, Version: ref.Version}
}

func mustAddr(s string) apigen.IpAddress {
	return apigen.AddrOf(netip.MustParseAddr(s))
}

func foldEntities(entries []apigen.EntityRow) map[apigen.CoreEntityType]map[uint64]*apigen.CoreEntity {
	ptrs := make([]*apigen.EntityRow, len(entries))
	for i := range entries {
		ptrs[i] = &entries[i]
	}
	return statetest.FoldSnapshot(ptrs)
}

func foldEvents(events []apigen.Block) map[apigen.CoreEntityType]map[uint64]*apigen.CoreEntity {
	ptrs := make([]*apigen.Block, len(events))
	for i := range events {
		ptrs[i] = &events[i]
	}
	return statetest.Fold(ptrs)
}

func testConfigService(t *testing.T, store *state.Engine) *systemconfig.Service {
	t.Helper()
	configService, err := systemconfig.InitializeService(store, *systemconfig.Default(systemconfig.DefaultInitial()))
	if err != nil {
		t.Fatalf("systemconfig.InitializeService: %v", err)
	}
	return configService
}

func liveNodes(q *pq.Queries) state.LiveState {
	return erru.Must(state.ReadLiveState(context.Background(), q))
}

func newNodeSpacesHandler(t *testing.T) (*Handler, *state.Node) {
	t.Helper()
	store := statetest.Open(filepath.Join(t.TempDir(), "primary.db"))
	node := ensureTestNode(store, "primary", "primary")
	return &Handler{SystemConfig: testConfigService(t, store), Store: store, Queries: store.Queries()}, node
}

func ingressAgainstSettings(t *testing.T, q *pq.Queries, primaryNodeID uint64, settings *apigen.ClusterSettings) error {
	t.Helper()
	live, err := state.ReadLiveState(context.Background(), q)
	if err != nil {
		t.Fatal(err)
	}
	return state.ValidateIngressAgainstSettings(live, primaryNodeID, settings)
}
