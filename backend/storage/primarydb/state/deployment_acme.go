package state

import (
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/lib/ingressplan"
)

// validateAcmeMethods refuses a deployment whose ACME routes state a
// challenge method for a hostname that another route of the cluster states
// differently. One certificate serves a hostname, and one attempt obtains it
// with one method.
func validateAcmeMethods(live LiveState, dep *apigen.Deployment) error {
	stated := map[string]apigen.AcmeChallenge{}
	for hostname, method := range ingressplan.AcmeRoutes(&dep.Spec) {
		if other, ok := stated[hostname]; ok && other != method {
			return deployrules.InvalidConfigErrf("networking.ingress: the routes of %s state two ACME challenge methods", hostname)
		}
		stated[hostname] = method
	}
	if len(stated) == 0 {
		return nil
	}
	for _, other := range live.Deployments {
		if other.Deployment.ID == dep.ID {
			continue
		}
		for hostname, method := range ingressplan.AcmeRoutes(&other.Deployment.Spec) {
			if mine, ok := stated[hostname]; ok && mine != method {
				return deployrules.InvalidConfigErrf("networking.ingress: deployment %s obtains the certificate of %s with %s, and every route of a hostname states the same ACME challenge method",
					other.Deployment.Name, hostname, ingressplan.AcmeMethodName(method))
			}
		}
	}
	return nil
}
