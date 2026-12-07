package deployrules

import (
	"net/http"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/domainpolicy"
	"github.com/jptrs93/opsagent/backend/lib/ingressplan"
	"github.com/jptrs93/opsagent/backend/lib/network"
)

var IngressDomainNotAllowedErr = apigen.NewApiErr("This space may not publish that hostname", "ingress_domain_not_allowed", http.StatusForbidden)

// IngressDomainsAllowed refuses a deployment whose space the policies do not
// allow one of its ingress hostnames.
func IngressDomainsAllowed(policies []apigen.SpaceDomainPolicy, spaceName string, dep *apigen.Deployment) error {
	for _, hostname := range domainpolicy.Hostnames(&dep.Spec) {
		decision := domainpolicy.Decide(policies, dep.SpaceID, hostname)
		if decision.Allowed {
			continue
		}
		e := IngressDomainNotAllowedErr
		e.DisplayErr = "networking.ingress: " + domainpolicy.Refusal(spaceName, hostname, decision)
		var at []apigen.At
		for i := range dep.Spec.Networking.Ingress {
			if dep.Spec.Networking.Ingress[i].Hostname == hostname {
				at = append(at, apigen.At{}.F(4).F(2).F(3).I(i).F(1))
			}
		}
		return apigen.Breaks(apigen.LawDeploymentAndSchedulingPublishedHostnamesAllowed, e, at...)
	}
	return nil
}

func ReservationsFromSettings(primaryNodeID uint64, settings *apigen.ClusterSettings, str func(apigen.StringSetting) string, boolean func(apigen.BoolSetting) bool) []ingressplan.Reservation {
	out := ingressplan.WebUIReservations(primaryNodeID,
		boolean(settings.HttpsWeb.Enabled), str(settings.HttpsWeb.Listen),
		boolean(settings.HttpWeb.Enabled), str(settings.HttpWeb.Listen))
	return append(out, ingressplan.ClusterReservations(primaryNodeID,
		str(settings.Cluster.Listen), uint32(network.DefaultWGListenPort))...)
}

func literalString(v apigen.StringSetting) string {
	if l := v.Value.Value.Literal; l != nil {
		return *l
	}
	return ""
}

func literalBool(v apigen.BoolSetting) bool {
	if l := v.Value.Value.Literal; l != nil {
		return *l
	}
	return false
}

// LiteralReservations is the listeners the platform holds under settings
// whose every value is a literal, which resolved settings are.
func LiteralReservations(primaryNodeID uint64, resolved *apigen.ClusterSettings) []ingressplan.Reservation {
	return ReservationsFromSettings(primaryNodeID, resolved, literalString, literalBool)
}
