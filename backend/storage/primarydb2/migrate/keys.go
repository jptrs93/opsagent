package migrate

import (
	old "github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/founding"
)

// Keys is what a conversion needs to seal the secrets in the form of the
// new log. A conversion with no keys keeps each secret as the source sealed
// it, which the Rust primary cannot open; it serves a rehearsal on a copy.
type Keys struct {
	Master        founding.Master
	Root          founding.Root
	RecoverySlots []founding.Slot
	// Open returns the value of a secret version of the source.
	Open func(*old.Secret) ([]byte, error)
	// Dir is the data directory of the Rust primary: master.key and custody/.
	Dir string
}
