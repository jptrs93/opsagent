package state

import (
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func TestSpecComparisonSurvivesMapEncodingOrder(t *testing.T) {
	store := Open(filepath.Join(t.TempDir(), "primary.db"))
	defer store.Close()
	node := testNode(store, "primary-id")

	envSpec := func() *apigen.DeploymentSpec {
		spec := nonEmptySpec()
		env := make(map[string]apigen.EnvVar)
		for _, key := range []string{"A", "B", "C", "D", "E", "F", "G", "H"} {
			env[key] = apigen.EnvVar{Value: apigen.EnvVarValueOneof{Literal: &apigen.LiteralEnv{Value: "value-" + key}}}
		}
		spec.Container().Runtime.EnvVars = env
		return spec
	}

	cfg := mustCreateDeploymentForNode(store, apigen.Context{}, defaultSpaceID, "envy", node.ID, envSpec())

	updated := updateDeploymentSpec(store, apigen.Context{}, cfg.Deployment.ID, envSpec())
	if updated.Meta.SpecVersion != cfg.Meta.SpecVersion {
		t.Fatalf("same-spec update = v%d specV%d, want no spec bump from specV%d", updated.Meta.Version, updated.Meta.SpecVersion, cfg.Meta.SpecVersion)
	}
}
