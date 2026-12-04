package pq

import (
	"context"
	"fmt"
	"net/netip"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/domainpolicy"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

// PrimaryNode is what the genesis states of the node of the primary.
type PrimaryNode struct {
	Name        string
	Identifier  string
	Underlay    netip.Addr
	WGPublicKey string
}

// CreateCluster makes the database of a new cluster and writes its genesis,
// block 1: the two spaces, the built-in node access policies, the default
// space domain policy and the node of the primary. The root key is the
// author.
func CreateCluster(dbPath string, primary PrimaryNode) {
	db := sqlitedb.MustOpenWriter(dbPath)
	defer db.Close()
	if holdsTables(db) {
		panic(fmt.Sprintf("create database: %s already holds a database", dbPath))
	}
	sqlitedb.ApplySchema(db, schemaFiles, "sql/schema*.sql")
	sqlitedb.ApplyMigrations(db, migrations)
	markFormatVersion(db)
	ctx := context.Background()
	now := time.Now()
	genesis := []Mutation{
		SpaceMutation(Create, apigen.Space{ID: 0, Name: "_system"}),
		SpaceMutation(Create, apigen.Space{ID: 1, Name: "global"}),
	}
	for i, policy := range nodeaccess.Builtins() {
		genesis = append(genesis, NodeAccessPolicyMutation(Create, uint64(i+1), policy))
	}
	genesis = append(genesis,
		SpaceDomainPolicyMutation(Create, 1, domainpolicy.Default()),
		NodeMutation(Create, &apigen.Node{
			ID:     1,
			Status: apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL,
			Operator: apigen.NodeOperator{
				Name:         primary.Name,
				Roles:        []apigen.NodeRole{apigen.NodeRole_NODE_ROLE_PRIMARY},
				EnrolledTime: apigen.TimeOf(time.UnixMilli(now.UnixMilli())),
			},
			Reported: apigen.NodeReported{
				Identifier:      primary.Identifier,
				UnderlayAddress: apigen.AddrOf(primary.Underlay),
				WgPublicKey:     primary.WGPublicKey,
				HostAddresses:   []apigen.IpAddress{},
			},
		}))
	q := &Queries{db: &conn{raw: db, root: db, failure: &failure{}}}
	last, seal, err := q.LastSeal(ctx)
	if err != nil {
		panic(fmt.Errorf("write log genesis: %w", err))
	}
	err = q.Tx(ctx, func(tx *Queries) error {
		w := tx.OpenBlock(last, seal)
		w.Begin(apigen.RootKeyAuthor().Header(now.UnixMilli()))
		if _, err := w.apply(ctx, genesis); err != nil {
			return err
		}
		if err := w.end(ctx); err != nil {
			return err
		}
		_, err := w.Seal(ctx)
		return err
	})
	if err != nil {
		panic(fmt.Errorf("write log genesis: %w", err))
	}
}
