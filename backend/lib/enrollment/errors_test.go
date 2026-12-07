package enrollment

import (
	"errors"
	"fmt"
	"net/http"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func TestEvictedMatchesWireDecodedAndWrappedErrors(t *testing.T) {
	decoded, err := apigen.DecodeApiErr(NodeEvictedErr.Encode())
	if err != nil {
		t.Fatal(err)
	}
	if decoded.InternalErr != "" {
		t.Fatal("internal code unexpectedly crossed the wire")
	}
	if !Evicted(decoded) {
		t.Fatal("decoded eviction was not recognised")
	}
	if !Evicted(fmt.Errorf("stream: %w", NodeEvictedErr)) {
		t.Fatal("wrapped eviction was not recognised")
	}
	if Evicted(errors.New("connection reset")) {
		t.Fatal("transport error treated as an eviction")
	}
	conflict := apigen.NewApiErr("The request changed", "enrollment_request_changed", http.StatusConflict)
	decoded, err = apigen.DecodeApiErr(conflict.Encode())
	if err != nil {
		t.Fatal(err)
	}
	if Evicted(decoded) || Evicted(conflict) {
		t.Fatal("a conflict treated as an eviction")
	}
}
