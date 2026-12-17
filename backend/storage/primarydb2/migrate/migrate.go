// Package migrate converts a released Go primary snapshot into a separate,
// unsigned SQLite log. Only this package imports the old generated API.
package migrate

import (
	"bytes"
	"context"
	"database/sql"
	"fmt"
	"net/url"
	"os"
	"path/filepath"
	"time"

	old "github.com/jptrs93/opsagent/backend/apigen"
	dm "github.com/jptrs93/opsagent/backend/apigen2"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	log "github.com/jptrs93/opsagent/backend/storage/primarydb2"
)

// Founding contains only public values provisioned for the new chain.
type Founding struct {
	Nonce                 []byte            `json:"nonce"`
	RootCommitment        []byte            `json:"root_commitment"`
	RootSigningPublicKey  []byte            `json:"root_signing_public_key"`
	NodeSigningPublicKeys map[uint64][]byte `json:"node_signing_public_keys"`
}
type Report struct {
	UserKeys, RevokedKeys                         uint64
	TenantID                                      string
	Workers, Assignments, SealedInputs            uint64
	SourceBlocks                                  int64
	Blocks, Mutations                             uint64
	Ingresses, Contents, Archived                 uint64
	ReadSessions, LegacyKeys                      uint64
	RepeatedCredentials, RepeatedAssetPins        uint64
	SkippedDeletes, Unspecified, ExpandedPolicies uint64
	Dropped, StrippedReferences                   uint64
}

type converter struct {
	keys        *Keys
	vault       vault
	founding    Founding
	genesis     *dm.ControlRecord
	leader      *dm.Node
	credentials map[string]dm.UserKey
	active      map[uint64][]string
	Report
	tx                             *sql.Tx
	primary                        uint64
	spaces                         []uint64
	pins                           map[identity]*values
	contents                       map[string]*dm.AssetContent
	publications                   map[uint64]map[string]publication
	hosts                          map[string]uint64
	wanted                         map[uint64]map[string]*dm.Ingress
	settingsVersion, finalSettings uint32
	archives                       map[string]bool
	pinError                       error
	history                        history
	tenant                         [32]byte
	dry                            bool
	sealed                         *dm.Block
	stripped                       uint64
	lastStripped                   source
	live                           bool
}

type identity struct {
	t  dm.EntityType
	id uint64
}

func open(path, mode string) (*sql.DB, error) {
	abs, err := filepath.Abs(path)
	if err != nil {
		return nil, err
	}
	u := url.URL{Scheme: "file", Path: abs, RawQuery: "mode=" + mode + "&_pragma=foreign_keys(1)&_pragma=busy_timeout(5000)"}
	return sql.Open("sqlite", u.String())
}

func snapshot(ctx context.Context, source, dest string) error {
	input, err := open(source, "ro")
	if err != nil {
		return err
	}
	defer input.Close()
	_, err = input.ExecContext(ctx, "VACUUM INTO ?", dest)
	return err
}

// Run creates a private staging directory on the destination volume. The old
// writer opens only the local SQLite backup. A hard link publishes the complete
// result atomically and never replaces an existing file.
func Run(ctx context.Context, source, dest string, founding Founding, workers ...string) (Report, error) {
	dir, err := os.MkdirTemp(filepath.Dir(dest), ".import-*")
	if err != nil {
		return Report{}, err
	}
	defer os.RemoveAll(dir)
	copyPath := filepath.Join(dir, "source.db")
	if err := snapshot(ctx, source, copyPath); err != nil {
		return Report{}, err
	}
	check, err := open(copyPath, "ro")
	if err != nil {
		return Report{}, err
	}
	var version int
	err = check.QueryRowContext(ctx, "SELECT version FROM format_version WHERE id=1").Scan(&version)
	check.Close()
	if err != nil {
		return Report{}, fmt.Errorf("reading format: %w", err)
	}
	if version != 8 {
		return Report{}, fmt.Errorf("expected format 8, got %d", version)
	}
	q := pq.Open(copyPath)
	defer q.Close()
	if err := q.VerifyLog(ctx); err != nil {
		return Report{}, fmt.Errorf("source: %w", err)
	}
	target := filepath.Join(dir, "log.db")
	f, err := os.OpenFile(target, os.O_CREATE|os.O_EXCL|os.O_WRONLY, 0600)
	if err != nil {
		return Report{}, err
	}
	f.Close()
	db, err := open(target, "rw")
	if err != nil {
		return Report{}, err
	}
	defer db.Close()
	tx, err := db.BeginTx(ctx, nil)
	if err != nil {
		return Report{}, err
	}
	defer tx.Rollback()
	c := converter{
		founding: founding, credentials: map[string]dm.UserKey{}, active: map[uint64][]string{},
		tx:           tx,
		pins:         map[identity]*values{},
		contents:     map[string]*dm.AssetContent{},
		publications: map[uint64]map[string]publication{},
		hosts:        map[string]uint64{},
		wanted:       map[uint64]map[string]*dm.Ingress{},
		history:      newHistory(),
	}
	if err := c.convert(ctx, q); err != nil {
		return Report{}, err
	}
	if err := tx.Commit(); err != nil {
		return Report{}, err
	}
	if err := log.Check(ctx, db); err != nil {
		return Report{}, err
	}
	for i, worker := range workers {
		copy := filepath.Join(dir, fmt.Sprintf("worker-%d.db", i))
		if err := snapshot(ctx, worker, copy); err != nil {
			return Report{}, err
		}
		if err := c.checkWorker(ctx, db, copy); err != nil {
			return Report{}, fmt.Errorf("worker %d: %w", i+1, err)
		}
	}
	if err := db.Close(); err != nil {
		return Report{}, err
	}
	if err := os.Link(target, dest); err != nil {
		return Report{}, err
	}
	return c.Report, nil
}

func (c *converter) convert(ctx context.Context, q *pq.Queries) error {
	last, err := q.LastBlockSeq(ctx)
	if err != nil {
		return err
	}
	if err := c.found(ctx, q, last); err != nil {
		return err
	}
	if err := c.scan(ctx, q, 0, last, c.note); err != nil {
		return err
	}
	c.history.settle()
	return c.scan(ctx, q, 0, last, func(b *old.Block) error { return c.block(ctx, b) })
}

// found fixes the genesis and the cut. A resumed session passes no
// transaction and reads the same values without writing them.
func (c *converter) found(ctx context.Context, q *pq.Queries, cut int64) error {
	if c.tx != nil {
		if err := log.Create(ctx, c.tx); err != nil {
			return err
		}
		// These old wraps have no corresponding public recovery or signing keys.
		// Keep them separate until keys can be provisioned on the owning machine.
		if _, err := c.tx.ExecContext(ctx, `CREATE TABLE legacy_keys (
  source_block INTEGER, entity_type INTEGER, entity_id INTEGER, version INTEGER, payload BLOB,
  PRIMARY KEY (entity_type,entity_id,version))`); err != nil {
			return err
		}
	}
	c.SourceBlocks = cut
	primary, err := q.PrimaryNodeIdentifier(ctx)
	if err != nil {
		return err
	}
	c.primary, err = q.GetNodeIDByIdentifier(ctx, primary)
	if err != nil {
		return err
	}
	f := c.founding
	key := f.NodeSigningPublicKeys[c.primary]
	if len(f.Nonce) != 32 || len(f.RootCommitment) != 32 || len(f.RootSigningPublicKey) != 32 || len(key) != 32 || bytes.Equal(f.RootSigningPublicKey, key) {
		return fmt.Errorf("invalid public founding material for primary %d", c.primary)
	}
	c.genesis = &dm.ControlRecord{ID: 1, Statement: dm.ControlStatement{
		Sequence: 1, Parent: dm.ControlStatementParent{ControlGenesis: &dm.ControlGenesis{Nonce: [32]byte(f.Nonce), RootCommitment: [32]byte(f.RootCommitment)}},
		Leader: dm.ControlMember{NodeID: c.primary, SigningPublicKey: key},
		Policy: dm.ControlPolicy{RootSigningPublicKey: f.RootSigningPublicKey, WriteTrust: dm.WriteTrustTrustedPrimary},
	}}
	tenant, err := c.genesis.Statement.Digest()
	if err != nil {
		return err
	}
	c.tenant = tenant
	c.TenantID = fmt.Sprintf("%x", tenant)
	c.archives = map[string]bool{}
	stores, err := q.ListAssetStoreRows(ctx)
	if err != nil {
		return err
	}
	for _, row := range stores {
		if row.RemoteStatus == 1 {
			c.archives[row.ID] = true
		}
	}
	if c.tx == nil {
		return nil
	}
	if _, err = c.tx.ExecContext(ctx, "CREATE TABLE import_info (primary_node INTEGER NOT NULL, source_head INTEGER NOT NULL, tenant_id BLOB NOT NULL)"); err != nil {
		return err
	}
	_, err = c.tx.ExecContext(ctx, "INSERT INTO import_info VALUES (?,?,?)", c.primary, cut, tenant[:])
	return err
}

func (c *converter) scan(ctx context.Context, q *pq.Queries, after, last int64, visit func(*old.Block) error) error {
	for ; after < last; after += 256 {
		blocks, err := q.Blocks(ctx, after, min(last, after+256))
		if err != nil {
			return err
		}
		for _, b := range blocks {
			if err := visit(b); err != nil {
				return fmt.Errorf("source block %d: %w", b.BlockSeq, err)
			}
		}
	}
	return nil
}

// note indexes a block before its conversion. Earlier imports put
// deployments before the values they pin, so the blocks up to the cut are
// all indexed before the first is converted.
func (c *converter) note(b *old.Block) error {
	for _, e := range b.Reported.Value.Events {
		for _, m := range e.Mutations {
			c.history.note(&m)
		}
	}
	for _, e := range b.Core.Value.Events {
		for _, m := range e.Mutations {
			c.history.note(&m)
			c.index(&m)
			if m.Type() == old.CoreEntityType_CORE_ENTITY_NODE && m.EntityID() == c.primary && m.Header.Version == 1 {
				n, _, err := c.entity(&m.Entity().Value)
				if err != nil {
					return err
				}
				c.leader = n.(*dm.Node)
				c.leader.Status = dm.NodeLifecycleStatusMemberActive
			}
		}
	}
	return nil
}

// Pre-group events have no trustworthy operation ID. Preserve zero.
var operations = [...]uint32{
	0, dm.ClientEntityWrites, dm.ClientDeploymentMove, dm.ClientPlainValueMove, dm.ClientAssetMove,
	dm.ClusterInstanceStatuses, dm.ClusterAcmeAttemptFailure, dm.ClusterAcmeAttemptReport, dm.ClusterAcmeAttemptCertificate, dm.ClientEnrollmentRequest,
	dm.ClientSecretValue, dm.ClientSecretPlacement, dm.ClientSecretMove, dm.ClientViewedUpdates, dm.ClientUserApproval, dm.ClusterNodeReport, dm.ClusterNodeStatus, dm.ClusterInstanceSession, dm.ClientRequestAgentSession,
}

func header(h old.EventHeader) (dm.EventHeader, error) {
	if h.OperationGroupID < 0 || int(h.OperationGroupID) >= len(operations) {
		return dm.EventHeader{}, fmt.Errorf("unknown operation group %d", h.OperationGroupID)
	}
	v := dm.EventHeader{
		AuthorKind:  dm.AuthorKind(h.AuthorKind),
		Author:      h.Author,
		AuthorTime:  h.AuthorTime,
		OperationID: operations[h.OperationGroupID],
	}
	if h.Session.Present {
		s := h.Session.Value.Value
		v.Session = &dm.EventHeaderSession{UserSessionId: s.UserSession, AgentSessionId: s.AgentSession, InstanceSessionId: s.InstanceSession}
	}
	return v, nil
}

func (c *converter) block(ctx context.Context, b *old.Block) error {
	out := dm.Block{Seq: c.Blocks + 1, Epoch: 1, Time: b.Time}
	if c.Blocks == 0 {
		if c.leader == nil {
			return fmt.Errorf("primary %d missing from source history", c.primary)
		}
		control := dm.Event{Header: dm.EventHeader{AuthorKind: dm.AuthorKindRootKey, OperationID: dm.SystemApplyControl, AuthorTime: b.Time}, Mutations: []dm.Mutation{create(c.genesis), create(c.leader)}}
		out.Core = []dm.Event{control}
		if c.keys != nil {
			var err error
			if out.Core, err = c.foundCustody(ctx, control, b.Time); err != nil {
				return err
			}
			out.Seq = c.Blocks + 1
		}
	}
	if c.keys != nil {
		if err := c.stage(b); err != nil {
			return err
		}
	}
	for _, stream := range []old.StreamBlock{b.Core.Value, b.Reported.Value} {
		for _, e := range stream.Events {
			h, err := header(e.Header)
			if err != nil {
				return err
			}
			core, reported := dm.Event{Header: h}, dm.Event{Header: h}
			var routes []dm.Mutation
			var minted []dm.Event
			for i := range e.Mutations {
				m := &e.Mutations[i]
				t := m.Type()
				if t == old.CoreEntityType_CORE_ENTITY_NODE && m.EntityID() == c.primary && m.Header.Version == 1 {
					continue
				}
				if t == old.CoreEntityType_CORE_ENTITY_SPACE && m.EntityID() == 0 {
					continue
				}
				if c.history.dropped[source{t, m.EntityID()}] {
					c.Dropped++
					continue
				}
				if t == old.CoreEntityType_CORE_ENTITY_ROOT_KEY || t == old.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT {
					var raw []byte
					if m.Entity() != nil {
						raw = m.Entity().Encode()
					}
					if !c.dry {
						if _, err := c.tx.ExecContext(ctx, "INSERT INTO legacy_keys VALUES (?,?,?,?,?)", b.BlockSeq, t, m.EntityID(), m.Header.Version, raw); err != nil {
							return err
						}
					}
					c.LegacyKeys++
					continue
				}
				// Old compactions left tombstones without a prior asset create.
				if t == old.CoreEntityType_CORE_ENTITY_ASSET && m.Kind() == pq.Delete && m.Header.Version == 1 {
					c.SkippedDeletes++
					continue
				}
				kind := dm.MutationKind(m.Kind())
				if m.Kind() == pq.Clone {
					kind = dm.MutationKindClone
				}
				// Format 8 reserved tag 14.
				typ := dm.EntityType(t)
				if t >= 15 {
					typ--
				}
				change := dm.Mutation{Header: dm.MutationHeader{
					EntityType: uint32(typ),
					EntityID:   m.EntityID(),
					Version:    m.Header.Version,
					Kind:       kind,
					SourceID:   m.Header.SourceID,
				}}
				if m.Kind() != pq.Delete {
					if typ == dm.TypeSystemConfig {
						c.settingsVersion = m.Header.Version
					}
					var content *dm.AssetContent
					change.Value, content, err = c.entity(&m.Entity().Value)
					if err == nil && typ == dm.TypeDeployment {
						err = c.strict(m.EntityID(), m.Header.Version)
					}
					if err != nil {
						return fmt.Errorf("type %d id %d v%d: %w", t, m.EntityID(), m.Header.Version, err)
					}
					if content != nil {
						out.Core = append(out.Core, dm.Event{
							Header: dm.EventHeader{
								AuthorKind:  dm.AuthorKindNode,
								Author:      c.primary,
								AuthorTime:  b.Time,
								OperationID: dm.SystemAttachAssetContent,
							},
							Mutations: []dm.Mutation{create(content)},
						})
					}
				}
				if typ == dm.TypeDeployment {
					var d *old.Deployment
					if m.Entity() != nil {
						d = m.Entity().Value.Deployment
					}
					diff, err := c.ingress(m.EntityID(), d)
					if err != nil {
						return err
					}
					routes = append(routes, diff...)
				}
				if typ == dm.TypeUserSession || typ == dm.TypeAgentSession {
					c.ReadSessions++
				}
				if typ.Reported() {
					reported.Mutations = append(reported.Mutations, change)
				} else {
					core.Mutations = append(core.Mutations, change)
					minted = append(minted, c.keyEvents(change.Header)...)
					if typ == dm.TypeUser {
						var creds []old.WebAuthnCredential
						if m.Kind() != pq.Delete {
							creds = m.Entity().Value.User.Authentication.Credentials
						}
						keys, err := c.passkeys(m.EntityID(), creds, b.Time)
						if err != nil {
							return err
						}
						core.Mutations = append(core.Mutations, keys...)
					}
				}
			}
			if len(core.Mutations) > 0 {
				out.Core = append(out.Core, core)
			}
			out.Core = append(out.Core, minted...)
			// The deployment must exist before a publication can target it.
			if len(routes) > 0 {
				rh := h
				rh.OperationID = dm.ClientEntityWrites
				out.Core = append(out.Core, dm.Event{Header: rh, Mutations: routes})
			}
			if len(reported.Mutations) > 0 {
				out.Reported = append(out.Reported, reported)
			}
		}
	}
	if c.pinError != nil {
		return c.pinError
	}
	if len(out.Core)+len(out.Reported) == 0 {
		return nil
	}
	return c.write(ctx, out, &b.BlockSeq)
}

// write counts a converted block and appends it. The block that founds the
// keys has no source block.
func (c *converter) write(ctx context.Context, out dm.Block, source *int64) error {
	for _, events := range [][]dm.Event{out.Core, out.Reported} {
		for _, e := range events {
			c.Mutations += uint64(len(e.Mutations))
			if e.Header.OperationID == 0 {
				c.Unspecified++
			}
		}
	}
	c.Blocks++
	if c.dry {
		return nil
	}
	if err := log.Append(ctx, c.tx, out, source); err != nil {
		return err
	}
	head, err := log.Last(ctx, c.tx)
	if err != nil {
		return err
	}
	out.Seal = head.BlockSeal
	c.sealed = &out
	return nil
}

func create(v dm.Entity) dm.Mutation {
	return dm.Mutation{
		Header: dm.MutationHeader{EntityType: uint32(v.EntityType()), EntityID: v.EntityID(), Version: 1, Kind: dm.MutationKindCreate},
		Value:  v,
	}
}

func optional[T any](v old.Maybe[T]) *T {
	if !v.Present {
		return nil
	}
	return &v.Value
}

func nonzero[T comparable](v T) *T {
	var zero T
	if v == zero {
		return nil
	}
	return &v
}

func millis(t old.Maybe[time.Time]) *int64 {
	if !t.Present {
		return nil
	}
	v := t.Value.UnixMilli()
	return &v
}
