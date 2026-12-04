package primarybootstrap

import (
	"context"
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const machineIDFile = "machine.id"

// MachineID is the identifier of the node of this machine, read from
// machine.id in the data directory.
//
// A data directory that v0.0.640 or an earlier release installed has no such
// file. This release writes it once, from the node that has the primary
// role, and the release after it does not.
func MachineID(dataDir string) (string, error) {
	id, err := readMachineID(dataDir)
	if errors.Is(err, os.ErrNotExist) {
		if err := AdoptPrimaryNode(dataDir); err != nil {
			return "", err
		}
		return readMachineID(dataDir)
	}
	return id, err
}

func readMachineID(dataDir string) (string, error) {
	raw, err := os.ReadFile(filepath.Join(dataDir, machineIDFile))
	if err != nil {
		return "", fmt.Errorf("reading %s: %w", machineIDFile, err)
	}
	return strings.TrimSpace(string(raw)), nil
}

func writeMachineID(dataDir, id string) error {
	if err := os.WriteFile(filepath.Join(dataDir, machineIDFile), []byte(id+"\n"), 0o600); err != nil {
		return fmt.Errorf("writing %s: %w", machineIDFile, err)
	}
	return nil
}

// AdoptPrimaryNode makes this machine the node of the database that has the
// primary role: it writes that node's identifier to machine.id. A restore
// calls it, since a replacement host takes on the node of the database it
// restores.
func AdoptPrimaryNode(dataDir string) error {
	q := pq.Open(filepath.Join(dataDir, "primary.db"))
	identifier, err := q.PrimaryNodeIdentifier(context.Background())
	if closeErr := q.Close(); err == nil {
		err = closeErr
	}
	if err != nil {
		return fmt.Errorf("reading the node of the primary: %w", err)
	}
	return writeMachineID(dataDir, identifier)
}
