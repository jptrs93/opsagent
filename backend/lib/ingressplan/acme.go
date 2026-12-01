package ingressplan

import (
	"iter"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// AcmeMethod is the challenge method an ingress route states for its
// hostname. ok is false for a route that is not HTTPS or that supplies its
// certificate. A route that states no certificate source or no method takes
// HTTP-01.
func AcmeMethod(route *apigen.Ingress) (method apigen.AcmeChallenge, ok bool) {
	https := route.Config.Value.Https
	if https == nil {
		return 0, false
	}
	if !https.CertSource.Present {
		return apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, true
	}
	acme := https.CertSource.Value.Value.Acme
	if acme == nil {
		return 0, false
	}
	if acme.Challenge == apigen.AcmeChallenge_ACME_CHALLENGE_TLS_ALPN_01 {
		return acme.Challenge, true
	}
	return apigen.AcmeChallenge_ACME_CHALLENGE_HTTP_01, true
}

// AcmeRoutes yields the hostname and the method of each ACME route of a spec.
func AcmeRoutes(spec *apigen.DeploymentSpec) iter.Seq2[string, apigen.AcmeChallenge] {
	return func(yield func(string, apigen.AcmeChallenge) bool) {
		if spec.Networking.Mode != apigen.NetworkingMode_NETWORKING_MODE_VIRTUAL {
			return
		}
		for i := range spec.Networking.Ingress {
			route := &spec.Networking.Ingress[i]
			if method, ok := AcmeMethod(route); ok && !yield(route.Hostname, method) {
				return
			}
		}
	}
}

func AcmeMethodName(method apigen.AcmeChallenge) string {
	if method == apigen.AcmeChallenge_ACME_CHALLENGE_TLS_ALPN_01 {
		return "TLS-ALPN-01"
	}
	return "HTTP-01"
}
