package state_test

import (
	"context"
	"errors"
	"fmt"
	"net/netip"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes/nodestest"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func placeText(p apigen.Path) string {
	var b strings.Builder
	for _, s := range p.Steps {
		switch s.Kind {
		case apigen.PathStepKind_PATH_STEP_KIND_FIELD:
			fmt.Fprintf(&b, ".%d", s.N)
		case apigen.PathStepKind_PATH_STEP_KIND_INDEX:
			fmt.Fprintf(&b, "[%d]", s.N)
		case apigen.PathStepKind_PATH_STEP_KIND_MAP_KEY:
			fmt.Fprintf(&b, "{%s}", s.Key)
		case apigen.PathStepKind_PATH_STEP_KIND_ALTERNATIVE:
			fmt.Fprintf(&b, "|%d", s.N)
		}
	}
	return b.String()
}

func placesText(paths []apigen.Path) string {
	out := make([]string, len(paths))
	for i := range paths {
		out[i] = placeText(paths[i])
	}
	return strings.Join(out, " ")
}

func breaks(l apigen.Law, places ...string) string {
	return strings.TrimSpace("law " + l.String() + " " + strings.Join(places, " "))
}

func noAccess(verb apigen.AuthzVerb, kind apigen.AuthzEntityKind, places ...string) string {
	return strings.TrimSpace(fmt.Sprintf("access %d on %d %s", verb, kind, strings.Join(places, " ")))
}

func againstGroup(rule apigen.GroupRule) string { return fmt.Sprintf("group %d", rule) }

// classOf is the class of an error of a rule with what the class names: the
// law and its places, the group rule, or the permission and its places.
func classOf(err error) string {
	var (
		law    *apigen.LawError
		group  *apigen.GroupError
		access *apigen.AccessError
	)
	switch {
	case errors.As(err, &group):
		return againstGroup(group.Rule)
	case errors.As(err, &access):
		return strings.TrimSpace(fmt.Sprintf("access %d on %d %s", access.Verb, access.Kind, placesText(access.Paths)))
	case errors.As(err, &law):
		return strings.TrimSpace("law " + law.Law.String() + " " + placesText(law.Paths))
	}
	return "no class"
}

// rejected runs a write that is refused and returns the class of its
// rejection with what the class names, each refusal on a line.
func rejected(t *testing.T, w *writes, ms ...apigen.Mutation) string {
	t.Helper()
	_, err := w.run(w.Engine.Self(), ms)
	var refusal *state.OperationError
	if !errors.As(err, &refusal) {
		t.Fatalf("write error = %v, want a refusal", err)
	}
	rejection, ok := refusal.Rejection()
	if !ok {
		t.Fatalf("the refusal has no class: %v", err)
	}
	var lines []string
	switch r := rejection.Rejection.Value; {
	case r.Group != nil:
		lines = append(lines, againstGroup(r.Group.Rule))
	case r.Access != nil:
		for _, item := range r.Access.Items {
			lines = append(lines, strings.TrimSpace(fmt.Sprintf("access %d on %d %s", item.Verb, item.Kind, placesText(item.Paths))))
		}
	case r.Laws != nil:
		for _, m := range r.Laws.Mutations {
			for _, v := range m.Violations {
				lines = append(lines, strings.TrimSpace("law "+v.Law.Law().String()+" "+placesText(v.Paths)))
			}
		}
	case r.Stale != nil:
		lines = append(lines, "stale")
	case r.Malformed != nil:
		lines = append(lines, "malformed")
	}
	return strings.Join(lines, "\n")
}

func wantClass(t *testing.T, name, got, want string) {
	t.Helper()
	if got != want {
		t.Errorf("%s: rejection = %q, want %q", name, got, want)
	}
}

func addressEnv(deploymentID, spaceID uint64) map[string]apigen.EnvVar {
	return map[string]apigen.EnvVar{"DB": {Value: apigen.EnvVarValueOneof{Address: &apigen.AddressEnv{DeploymentID: deploymentID, SpaceID: spaceID}}}}
}

func httpsIngress(hostname string, challenge apigen.AcmeChallenge) apigen.Ingress {
	return apigen.Ingress{Hostname: hostname, Config: apigen.IngressConfig{Value: apigen.IngressConfigValueOneof{Https: &apigen.HttpsConfig{
		ContainerPort: 8080, PathPrefix: "/", BackendProtocol: apigen.HttpBackendProtocol_HTTP_BACKEND_PROTOCOL_HTTP1,
		CertSource: apigen.Some(apigen.CertSource{Value: apigen.CertSourceValueOneof{Acme: &apigen.AcmeCertSource{Challenge: challenge}}}),
	}}}}
}

func TestARefusedDeploymentWriteStatesItsClass(t *testing.T) {
	const (
		view     = apigen.AuthzVerb_AUTHZ_VERB_VIEW
		create   = apigen.AuthzVerb_AUTHZ_VERB_CREATE
		kDep     = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT
		kNode    = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_NODE
		kSecret  = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_SECRET
		tcp      = apigen.PortForwardProtocol_PORT_FORWARD_PROTOCOL_TCP
		http01   = apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01
		tlsAlpn  = apigen.AcmeChallenge_ACME_CHALLENGE_TLS_ALPN_01
		readOnly = apigen.FilePermission_FILE_PERMISSION_READ_ONLY
	)
	w, store := open(t)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	with := func(name string, change func(d *apigen.Deployment)) apigen.Mutation {
		d := stopped(name, node.ID)
		change(d)
		return createDeployment(d)
	}

	wantClass(t, "a create with a volume id", rejected(t, w, with("web", func(d *apigen.Deployment) { d.VolumeID = apigen.Some[uint64](7) })),
		againstGroup(apigen.GroupRule_GROUP_RULE_VOLUME_ID_STATED))
	wantClass(t, "a create in space 0", rejected(t, w, with("web", func(d *apigen.Deployment) { d.SpaceID = 0 })),
		breaks(apigen.LawDeploymentNotInSpaceZero, ".3"))
	wantClass(t, "a create on a node that does not exist", rejected(t, w, createDeployment(stopped("web", 999))),
		noAccess(view, kNode, ".5.2|1.1[0]"))
	wantClass(t, "a create on node 0", rejected(t, w, createDeployment(stopped("web", 0))),
		noAccess(view, kNode, ".5.2|1.1[0]"))
	wantClass(t, "an address of deployment 0", rejected(t, w, with("web", func(d *apigen.Deployment) {
		d.Spec.Container().Runtime.EnvVars = addressEnv(0, nodes.DefaultSpaceID)
	})), noAccess(view, kDep, ".4.1|1.2.2{DB}|5.1"))
	wantClass(t, "an address of a deployment that does not exist", rejected(t, w, with("web", func(d *apigen.Deployment) {
		d.Spec.Container().Runtime.EnvVars = addressEnv(999, nodes.DefaultSpaceID)
	})), noAccess(view, kDep, ".4.1|1.2.2{DB}|5.1"))
	wantClass(t, "a mount of a deployment that does not exist", rejected(t, w, with("web", func(d *apigen.Deployment) {
		d.Spec.Container().Runtime.CrossDeploymentMounts = []apigen.CrossDeploymentMount{{DeploymentID: 999, ContainerPath: "/peer", Permission: readOnly}}
	})), noAccess(view, kDep, ".4.1|1.2.6[0].1"))
	wantClass(t, "a pin of a secret that does not exist", rejected(t, w, with("web", func(d *apigen.Deployment) {
		d.Spec.Container().Runtime.EnvVars = map[string]apigen.EnvVar{"S": {Value: apigen.EnvVarValueOneof{Secret: &apigen.SecretEnv{Secret: apigen.SecretRef{SecretID: 999, Version: 1}}}}}
	})), noAccess(view, kSecret, ".4.1|1.2.2{S}|2.1.1"))
	wantClass(t, "a listen selector of another node than the placement", rejected(t, w, with("web", func(d *apigen.Deployment) {
		route := httpsIngress("web.example.test", http01)
		route.Listen = []apigen.IngressListen{{Node: apigen.Some(apigen.IngressNode{Value: apigen.IngressNodeValueOneof{Specific: &apigen.SpecificNode{NodeID: 999}}})}}
		d.Spec.Networking.Ingress = []apigen.Ingress{route}
	})), breaks(apigen.LawDeploymentListenNodeIsOwnNode, ".4.2.3[0].2[0].1|2.1"))
	wantClass(t, "an internal name of another space", rejected(t, w, with("web", func(d *apigen.Deployment) {
		d.Spec.Container().Runtime.IssuedTlsMount = apigen.Some(apigen.IssuedTLSMount{ContainerPath: "/tls", ExtraNames: []string{"web.example.test", "api.space-9.internal"}})
	})), breaks(apigen.LawDeploymentIssuedNamesInOwnZone, ".4.1|1.2.11.2[1]"))
	wantClass(t, "two ACME challenges of one hostname", rejected(t, w, with("web", func(d *apigen.Deployment) {
		second := httpsIngress("web.example.test", tlsAlpn)
		second.Config.Value.Https.PathPrefix = "/api"
		d.Spec.Networking.Ingress = []apigen.Ingress{httpsIngress("web.example.test", http01), second}
	})), breaks(apigen.LawNetworkingConfigAcmeMethodPerHostname, ".4.2.3[0]", ".4.2.3[1]"))

	applied := mustRun(t, w,
		with("db", func(d *apigen.Deployment) {
			d.Spec.Networking.PortForwarding = []apigen.PortForward{{Protocol: tcp, HostPort: 15432, ContainerPort: 5432}}
			d.Spec.Networking.Ingress = []apigen.Ingress{httpsIngress("db.example.test", http01)}
		}),
		with("host", func(d *apigen.Deployment) { d.Spec.Networking.Mode = apigen.NetworkingMode_NETWORKING_MODE_HOST }),
		with("bare", func(d *apigen.Deployment) { d.Spec.Container().Runtime.DefaultVolume.Disabled = true }),
		createDeployment(stopped("web", node.ID)))
	db, host, bare, web := created(applied, 0), created(applied, 1), created(applied, 2), created(applied, 3)
	second := created(mustRun(t, w, space(pq.Create, 0, 1, "second")), 0)
	update := func(change func(d *apigen.Deployment)) apigen.Mutation {
		return updateDeployment(t, w, web, func(r *apigen.DeploymentRecord) { change(&r.Deployment) })
	}

	wantClass(t, "a second deployment of the name", rejected(t, w, createDeployment(stopped("web", node.ID))),
		breaks(apigen.LawDeploymentAndSchedulingDeploymentIdentity, ".2"))
	wantClass(t, "a change of the space", rejected(t, w, update(func(d *apigen.Deployment) { d.SpaceID = second })),
		breaks(apigen.LawDeploymentFixedAfterCreation, ".3"))
	wantClass(t, "a change of the volume", rejected(t, w, update(func(d *apigen.Deployment) { d.VolumeID = apigen.Some[uint64](9) })),
		breaks(apigen.LawDeploymentFixedAfterCreation, ".6"))
	wantClass(t, "a change of the name", rejected(t, w, update(func(d *apigen.Deployment) { d.Name = "other" })),
		breaks(apigen.LawDeploymentFixedAfterCreation, ".2"))
	wantClass(t, "a change of the node", rejected(t, w, update(func(d *apigen.Deployment) { d.Scheduling = apigen.DedicatedScheduling(false, node.ID+1) })),
		breaks(apigen.LawDedicatedNodesSchedulingFixedAfterCreation, ".5.2|1.1"))
	wantClass(t, "a restart of a stopped deployment", rejected(t, w, update(func(d *apigen.Deployment) { d.Scheduling.RestartGeneration++ })),
		breaks(apigen.LawSchedulingRestartNeedsRunning, ".5.3"))
	wantClass(t, "a start with no version", rejected(t, w, update(func(d *apigen.Deployment) { d.Scheduling.Running = true })),
		breaks(apigen.LawDeploymentRunningNeedsVersion, ".4.1|1.3"))

	wantClass(t, "an address of itself", rejected(t, w, update(func(d *apigen.Deployment) {
		d.Spec.Container().Runtime.EnvVars = addressEnv(web, nodes.DefaultSpaceID)
	})), breaks(apigen.LawDeploymentAddressRefsResolve, ".4.1|1.2.2{DB}|5.1"))
	wantClass(t, "an address of a deployment in host mode", rejected(t, w, update(func(d *apigen.Deployment) {
		d.Spec.Container().Runtime.EnvVars = addressEnv(host, nodes.DefaultSpaceID)
	})), breaks(apigen.LawDeploymentAddressRefsResolve, ".4.1|1.2.2{DB}|5.1"))
	wantClass(t, "an address with another space than its deployment", rejected(t, w, update(func(d *apigen.Deployment) {
		d.Spec.Container().Runtime.EnvVars = addressEnv(db, second)
	})), breaks(apigen.LawDeploymentAddressRefsResolve, ".4.1|1.2.2{DB}|5.2"))
	wantClass(t, "a mount of its own volume", rejected(t, w, update(func(d *apigen.Deployment) {
		d.Spec.Container().Runtime.CrossDeploymentMounts = []apigen.CrossDeploymentMount{{DeploymentID: web, ContainerPath: "/peer", Permission: readOnly}}
	})), breaks(apigen.LawDeploymentCrossDeploymentMountsResolve, ".4.1|1.2.6[0].1"))
	wantClass(t, "a mount of a deployment with no default volume", rejected(t, w, update(func(d *apigen.Deployment) {
		d.Spec.Container().Runtime.CrossDeploymentMounts = []apigen.CrossDeploymentMount{{DeploymentID: bare, ContainerPath: "/peer", Permission: readOnly}}
	})), breaks(apigen.LawDeploymentCrossDeploymentMountsResolve, ".4.1|1.2.6[0].1"))
	wantClass(t, "a host port another deployment forwards", rejected(t, w, update(func(d *apigen.Deployment) {
		d.Spec.Networking.PortForwarding = []apigen.PortForward{
			{Protocol: tcp, HostPort: 18080, ContainerPort: 80}, {Protocol: tcp, HostPort: 15432, ContainerPort: 5432}}
	})), breaks(apigen.LawDeploymentHostPortForwardedOnce, ".4.2.2[1]"))
	wantClass(t, "a route another deployment claims", rejected(t, w, update(func(d *apigen.Deployment) {
		d.Spec.Networking.Ingress = []apigen.Ingress{httpsIngress("web.example.test", http01), httpsIngress("db.example.test", http01)}
	})), breaks(apigen.LawDeploymentRouteClaimedOnce, ".4.2.3[1]"))
	wantClass(t, "a forward of the port of ingress", rejected(t, w, update(func(d *apigen.Deployment) {
		d.Spec.Networking.PortForwarding = []apigen.PortForward{{Protocol: tcp, HostPort: 443, ContainerPort: 8443}}
	})), breaks(apigen.LawDeploymentForwardAndIngressPortsDisjoint, ".4.2.2[0]"))
	wantClass(t, "another ACME challenge than the cluster states for the hostname", rejected(t, w, update(func(d *apigen.Deployment) {
		route := httpsIngress("db.example.test", tlsAlpn)
		route.Config.Value.Https.PathPrefix = "/web"
		d.Spec.Networking.Ingress = []apigen.Ingress{route}
	})), breaks(apigen.LawDeploymentAcmeMethodPerHostnameInCluster, ".4.2.3[0]"))

	mustRun(t, w, update(func(d *apigen.Deployment) { d.Spec.Container().Runtime.EnvVars = addressEnv(db, nodes.DefaultSpaceID) }))
	wantClass(t, "a delete of a deployment whose address another names", rejected(t, w, deleteDeployment(w, db)),
		breaks(apigen.LawAddressEnvDeploymentIdExists))
	wantClass(t, "leaving virtual mode while an address names the deployment", rejected(t, w, updateDeployment(t, w, db, func(r *apigen.DeploymentRecord) {
		r.Deployment.Spec.Networking = apigen.NetworkingConfig{Mode: apigen.NetworkingMode_NETWORKING_MODE_HOST}
	})), breaks(apigen.LawDeploymentAddressRefsResolve, ".4.2.1"))

	mustRun(t, w, updateDeployment(t, w, web, func(r *apigen.DeploymentRecord) {
		if err := r.SetWorkloadState("1.29", true); err != nil {
			t.Fatal(err)
		}
	}))
	wantClass(t, "a restart that moves the generation by two", rejected(t, w, update(func(d *apigen.Deployment) { d.Scheduling.RestartGeneration += 2 })),
		breaks(apigen.LawSchedulingRestartMovesByOne, ".5.3"))
	wantClass(t, "a version kept on a stopped deployment whose image changed", rejected(t, w, update(func(d *apigen.Deployment) {
		d.Scheduling.Running = false
		d.Spec.Container().Source.Value.RemoteImage.Image = "caddy"
	})), breaks(apigen.LawDeploymentVersionClearedOnSourceChange, ".4.1|1.3"))
	wantClass(t, "a delete of a running deployment", rejected(t, w, deleteDeployment(w, web)),
		againstGroup(apigen.GroupRule_GROUP_RULE_DEPLOYMENT_NOT_STOPPED))
	wantClass(t, "a delete of a deployment that does not exist", rejected(t, w, mutation(pq.Delete, deploymentT, 999, 2, apigen.CoreEntityValueOneof{})),
		noAccess(view, kDep))

	squatter := statetest.MustCreateStoppedDeploymentHoldingVolume(store, apigen.Context{Ctx: context.Background()}, nodes.DefaultSpaceID, "squatter", node.ID, web+2, specOf("nginx"))
	wantClass(t, "a create whose id is the volume of "+squatter.Deployment.Name, rejected(t, w, createDeployment(stopped("collides", node.ID))),
		breaks(apigen.LawDeploymentVolumeHeldOnce))
}

// holds is an author that holds every permission but the verbs named.
type holds struct{ lacks []apigen.AuthzVerb }

func (h holds) Can(verb apigen.AuthzVerb, _ apigen.AuthzEntityKind, _, _ uint64) bool {
	for _, lacked := range h.lacks {
		if lacked == verb {
			return false
		}
	}
	return true
}
func (holds) SpaceVisible(uint64) bool { return true }
func (holds) NodeVisible(uint64) bool  { return true }

func TestTheHostAccessOfASpecIsRefusedByItsVerbAtThePartThatClaimsIt(t *testing.T) {
	const kDep = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_DEPLOYMENT
	mounts := remoteSpec("nginx")
	mounts.Container().Runtime.Mounts = []apigen.HostMount{{HostPath: "/srv/a", ContainerPath: "/a"}, {HostPath: "/srv/b", ContainerPath: "/b"}}
	hostMode := remoteSpec("nginx")
	hostMode.Networking.Mode = apigen.NetworkingMode_NETWORKING_MODE_HOST
	ports := remoteSpec("nginx")
	ports.Networking.PortForwarding = []apigen.PortForward{{HostPort: 8080, ContainerPort: 80}, {HostPort: 25, ContainerPort: 25}}
	ports.Networking.Ingress = []apigen.Ingress{{Hostname: "tls.example.test", Config: apigen.IngressConfig{Value: apigen.IngressConfigValueOneof{
		TlsPassthrough: &apigen.TlsPassthroughConfig{HostPort: apigen.Some[uint32](993), ContainerPort: 993}}}}}
	plain := remoteSpec("nginx")
	cases := []struct {
		name            string
		verb            apigen.AuthzVerb
		saved, proposed *apigen.DeploymentSpec
		want            string
	}{
		{"host mounts", apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_MOUNTS, nil, &mounts, noAccess(apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_MOUNTS, kDep, ".4.1|1.2.7[0]", ".4.1|1.2.7[1]")},
		{"the host network", apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_NETWORK, nil, &hostMode, noAccess(apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_NETWORK, kDep, ".4.2.1")},
		{"privileged ports", apigen.AuthzVerb_AUTHZ_VERB_USE_PRIVILEGED_PORTS, nil, &ports, noAccess(apigen.AuthzVerb_AUTHZ_VERB_USE_PRIVILEGED_PORTS, kDep, ".4.2.2[1].2", ".4.2.3[0].3|1.1")},
		{"host mounts that the write removes", apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_MOUNTS, &mounts, &plain, noAccess(apigen.AuthzVerb_AUTHZ_VERB_USE_HOST_MOUNTS, kDep)},
	}
	for _, c := range cases {
		err := state.SpecAccess(holds{lacks: []apigen.AuthzVerb{c.verb}}, c.saved, c.proposed, nodes.DefaultSpaceID, 1)
		if !errors.Is(err, state.ErrDenied) {
			t.Errorf("%s: error = %v, want state.ErrDenied", c.name, err)
		}
		wantClass(t, c.name, classOf(err), c.want)
	}
	if err := state.SpecAccess(holds{}, nil, &mounts, nodes.DefaultSpaceID, 1); err != nil {
		t.Fatalf("an author that holds every permission: %v", err)
	}
}

func TestARefusedPinOfADeploymentStatesItsClass(t *testing.T) {
	const (
		view        = apigen.AuthzVerb_AUTHZ_VERB_VIEW
		kPlainValue = apigen.AuthzEntityKind_AUTHZ_ENTITY_KIND_PLAIN_VALUE
	)
	w, store := open(t)
	node := nodestest.EnsureNode(store, "primary", "primary", netip.MustParseAddr("10.0.0.1"), "")
	other := created(mustRun(t, w, space(pq.Create, 0, 1, "other")), 0)
	here := created(mustRun(t, w, plainValue(pq.Create, 0, 1, 0, "level", "info")), 0)
	elsewhere := created(mustRun(t, w, mutation(pq.Create, plainValueT, 0, 1, apigen.CoreEntityValueOneof{
		PlainValue: &apigen.PlainValue{SpaceID: other, Fs: apigen.PlainValueFs{Key: "level"}, Value: "debug"}})), 0)

	wantClass(t, "a pin of a version the value does not have", rejected(t, w, createDeployment(pinning("web", node.ID, here, 9))),
		breaks(apigen.LawPlainValueRefVersionExists, ".4.1|1.2.2{SETTING}|3.1.2"))
	wantClass(t, "a pin of a value that does not exist", rejected(t, w, createDeployment(pinning("web", node.ID, 999, 1))),
		noAccess(view, kPlainValue, ".4.1|1.2.2{SETTING}|3.1.1"))
	wantClass(t, "a pin of a value of another space", rejected(t, w, createDeployment(pinning("web", node.ID, elsewhere, 1))),
		breaks(apigen.LawDeploymentPinnedValuesInReach, ".4.1|1.2.2{SETTING}|3.1.1"))

	pinned := pinning("web", node.ID, here, 1)
	err := state.ViewOfAddedRefs(context.Background(), store.Queries(), holds{lacks: []apigen.AuthzVerb{view}}, nil, &pinned.Spec)
	if !errors.Is(err, state.ErrDenied) {
		t.Fatalf("a reference added by an author that cannot view the value = %v, want state.ErrDenied", err)
	}
	wantClass(t, "a reference added to a value the author cannot view", classOf(err), noAccess(view, kPlainValue, ".4.1|1.2.2{SETTING}|3.1.1"))
	if err := state.ViewOfAddedRefs(context.Background(), store.Queries(), holds{lacks: []apigen.AuthzVerb{view}}, &pinned.Spec, &pinned.Spec); err != nil {
		t.Fatalf("a reference the saved spec holds: %v", err)
	}
}
