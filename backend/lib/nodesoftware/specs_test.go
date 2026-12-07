package nodesoftware

import (
	"testing"
)

func TestTheProxyInstanceIsValidAndFollowsItsRelease(t *testing.T) {
	a := NetproxyInstance(4, "v1.2.3")
	if err := a.Config.Deployment.Spec.Validate(); err != nil {
		t.Fatalf("netproxy spec invalid: %v", err)
	}
	if a.Instance.ID != NetproxyInstanceID || a.Config.Deployment.ID != NetproxyDeploymentID || a.Instance.NodeID != 4 {
		t.Fatalf("instance = %+v", a.Instance)
	}
	if got := a.Config.WorkloadVersion(); got != "v1.2.3" {
		t.Fatalf("workload version = %q", got)
	}
	if a.Config.Version() == 0 || a.Config.Version() != a.Instance.Deployment.Version {
		t.Fatalf("config version = %d, instance names %d", a.Config.Version(), a.Instance.Deployment.Version)
	}
	if b := NetproxyInstance(4, "v1.2.4"); b.Config.Version() == a.Config.Version() {
		t.Fatal("another release has the same config version")
	}
	if c := NetproxyInstance(5, "v1.2.3"); c.Config.Version() != a.Config.Version() {
		t.Fatal("the same release has another config version on another node")
	}
}
