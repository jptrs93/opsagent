package migrate

import (
	"bytes"
	"context"
	"database/sql"
	"errors"
	"fmt"

	dm "github.com/jptrs93/opsagent/backend/apigen2"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	log "github.com/jptrs93/opsagent/backend/storage/primarydb2"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/state"
)

// The worker snapshot is an independent witness to the deployment versions
// in use. Leave its projection and local ciphertext in their original store.
func (c *converter) checkWorker(ctx context.Context, db *sql.DB, path string) error {
	s := state.Open(path)
	defer s.Close()
	id, ok := s.NodeID()
	if !ok {
		return errors.New("no enrolled worker")
	}
	tree, ok, err := s.StoredProjectionTree(id)
	if err != nil {
		return err
	}
	if !ok {
		return errors.New("no stored worker projection")
	}
	node, err := projection.NodeOf(tree.Tree, id)
	if err != nil {
		return err
	}
	if node == nil {
		return errors.New("projection lacks its node")
	}
	held, err := log.Lookup(ctx, db, dm.TypeNode, id, node.Version)
	if err != nil {
		return fmt.Errorf("node %d version %d: %w", id, node.Version, err)
	}
	if held.(*dm.Node).Reported.Identifier != node.Node.Reported.Identifier {
		return errors.New("node identity mismatch")
	}
	assigned, err := projection.Assigned(tree.Tree, id)
	if err != nil {
		return err
	}
	for _, a := range assigned {
		ref := a.Instance.Deployment
		actual, err := log.Lookup(ctx, db, dm.TypeDeployment, ref.DeploymentID, ref.Version)
		if err != nil {
			return fmt.Errorf("deployment %d v%d: %w", ref.DeploymentID, ref.Version, err)
		}
		want, err := c.deployment(&a.Config.Deployment)
		if err != nil {
			return err
		}
		expected, err := dm.Encode(want)
		if err != nil {
			return err
		}
		data, err := dm.Encode(actual)
		if err != nil {
			return err
		}
		if !bytes.Equal(data, expected) {
			return fmt.Errorf("different deployment %d v%d", ref.DeploymentID, ref.Version)
		}
		c.Assignments++
	}
	for _, r := range s.ListLocalRuntimeInputs() {
		var t dm.EntityType
		switch r.Kind {
		case state.LocalRuntimeInputKindSecret:
			t = dm.TypeSecret
		case state.LocalRuntimeInputKindPlainValue:
			t = dm.TypePlainValue
		default:
			return fmt.Errorf("unknown runtime input %d", r.Kind)
		}
		v := c.pin(t, uint64(r.RefID), uint32(r.RefVersion))
		if c.pinError != nil {
			return c.pinError
		}
		if _, err := log.Lookup(ctx, db, t, uint64(r.RefID), v); err != nil {
			return err
		}
		c.SealedInputs++
	}
	c.Workers++
	return c.pinError
}
