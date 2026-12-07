package pq

import (
	"context"
	"fmt"
	"net/netip"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	"github.com/jptrs93/opsagent/backend/lib/domainpolicy"
	"github.com/jptrs93/opsagent/backend/lib/nodeaccess"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

// PrimaryNode is what the genesis states of the node of the primary.
type PrimaryNode struct {
	Name         string
	Identifier   string
	Underlay     netip.Addr
	WGPublicKey  string
	Architecture apigen.CpuArchitecture
	Capacity     apigen.NodeCapacity
	// Release is the release the primary runs: its version and the SHA-256
	// of its binary. The node states it as the release of the agent and of
	// the proxy, wanted and running.
	Release apigen.RunningRelease
}

func (p PrimaryNode) software() apigen.NodeSoftware {
	release := apigen.SoftwareRelease{Version: p.Release.Version, Sha256: apigen.Some(p.Release.Sha256)}
	return apigen.NodeSoftware{Agent: release, Net: release}
}

// CreateCluster makes the database of a new cluster and writes its genesis,
// block 1: the two spaces, the built-in node access policies, grant
// templates and grants, the default space domain policy and the node of the
// primary. The root key is the author.
func CreateCluster(dbPath string, primary PrimaryNode) {
	db := sqlitedb.MustOpenWriter(dbPath)
	defer db.Close()
	if holdsTables(db) {
		panic(fmt.Sprintf("create database: %s already holds a database", dbPath))
	}
	sqlitedb.ApplySchema(db, schemaFiles, "sql/schema*.sql")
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
	for _, template := range authz.BuiltinTemplates() {
		genesis = append(genesis, AuthzGrantTemplateMutation(Create, *template))
	}
	for i, grant := range authz.BuiltinGrants() {
		genesis = append(genesis, AuthzGrantMutation(Create, uint64(i+1), grant))
	}
	genesis = append(genesis,
		SpaceDomainPolicyMutation(Create, 1, domainpolicy.Default()),
		NodeMutation(Create, &apigen.Node{
			ID:       1,
			Status:   apigen.NodeLifecycleStatus_NODE_LIFECYCLE_STATUS_MEMBER_NORMAL,
			Software: apigen.Some(primary.software()),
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
				Architecture:    apigen.Some(primary.Architecture),
				Capacity:        apigen.Some(primary.Capacity),
				Agent:           apigen.Some(primary.Release),
			},
		}))
	q := &Queries{db: &conn{raw: db, root: db, failure: &failure{}}}
	last, err := q.LastBlock(ctx)
	if err != nil {
		panic(fmt.Errorf("write log genesis: %w", err))
	}
	err = q.Tx(ctx, func(tx *Queries) error {
		w := tx.OpenBlock(last, now.UnixMilli())
		w.Begin(apigen.RootKeyAuthor(0).Header(now.UnixMilli()))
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
