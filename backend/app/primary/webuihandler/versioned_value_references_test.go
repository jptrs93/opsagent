package webuihandler

import (
	"errors"
	"testing"

	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

func TestVersionedValueSetErrorMapsChangedReferences(t *testing.T) {
	err := versionedValueSetError(state.ErrReferencingDeploymentsChanged)
	if !errors.Is(err, ReferencingDeploymentsChangedErr) {
		t.Fatalf("mapped error = %v", err)
	}
}
