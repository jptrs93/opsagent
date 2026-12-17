package migrate

import (
	"bytes"
	"compress/gzip"
	"database/sql"
	"errors"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"testing"

	old "github.com/jptrs93/opsagent/backend/apigen"
	dm "github.com/jptrs93/opsagent/backend/apigen2"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	log "github.com/jptrs93/opsagent/backend/storage/primarydb2"
)

// The fixture is the released Go writer's seedBlocksForTest plus a mixed
// session/space event and a reported status. It contains no tenant data.
func fixture(t *testing.T) (string, string) {
	t.Helper()
	dir := t.TempDir()
	file, err := os.Open("testdata/events-format8.db.gz")
	if err != nil {
		t.Fatal(err)
	}
	defer file.Close()
	z, err := gzip.NewReader(file)
	if err != nil {
		t.Fatal(err)
	}
	defer z.Close()
	data, err := io.ReadAll(z)
	if err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(dir, "primary.db")
	if err = os.WriteFile(path, data, 0600); err != nil {
		t.Fatal(err)
	}
	return path, filepath.Join(dir, "parallel.db")
}

func TestConvertAndReplay(t *testing.T) {
	ctx := t.Context()
	src, dst := fixture(t)
	before, err := os.ReadFile(src)
	if err != nil {
		t.Fatal(err)
	}
	r, err := Run(ctx, src, dst, testFounding())
	if err != nil {
		t.Fatal(err)
	}
	if r.SourceBlocks != 6 || r.Blocks != 6 || r.Mutations != 19 || r.Dropped != 2 || r.ReadSessions != 1 {
		t.Fatalf("unexpected import %+v", r)
	}
	after, err := os.ReadFile(src)
	if err != nil || !bytes.Equal(before, after) {
		t.Fatal("source changed", err)
	}
	if _, err = Run(ctx, src, dst, testFounding()); !errors.Is(err, os.ErrExist) {
		t.Fatal("expected no overwrite", err)
	}
	db, err := open(dst, "rw")
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()
	var blocks int
	err = log.Replay(ctx, db, func(b dm.Block) error {
		blocks++
		if b.Seq != 6 {
			return nil
		}
		if len(b.Core) != 1 || len(b.Reported) != 2 {
			return errors.New("incorrect stream split")
		}
		h := b.Reported[0].Header
		if h.OperationID != dm.ClientViewedUpdates || *h.Session.UserSessionId != 4 || b.Reported[1].Header.OperationID != dm.ClusterInstanceStatuses {
			return errors.New("lost operation or session")
		}
		if b.Core[0].Mutations[0].Value.EntityType() != dm.TypeSpace || b.Reported[0].Mutations[0].Value.EntityType() != dm.TypeUserSession {
			return errors.New("misplaced session")
		}
		return nil
	})
	if err != nil || blocks != 6 {
		t.Fatal(blocks, err)
	}
	// Roots independently reproduced by Rust Engine::replay.
	var c, s string
	if err := db.QueryRow("select hex(core_root),hex(reported_root) from blocks where seq=6").Scan(&c, &s); err != nil {
		t.Fatal(err)
	}
	if c != "66689B7B093D13A2EBB00160774D6324DF64AE95C870D364DA496417DD528CD4" || s != "5C693BF207730C33DF2E8ADEEA845C705E7C9173FC4F89D5DE991A81A540D231" {
		t.Fatalf("roots %s %s", c, s)
	}
	if _, err = log.Lookup(ctx, db, dm.TypePlainValue, 1, 1); !errors.Is(err, sql.ErrNoRows) {
		t.Fatal("a value the source deleted is in the new history", err)
	}
	update := create(&dm.Space{ID: 5, Name: "renamed"})
	update.Header.Version = 2
	update.Header.Kind = dm.MutationKindUpdate
	b := dm.Block{
		Seq:  7,
		Time: 8000,
		Core: []dm.Event{{
			Header:    dm.EventHeader{AuthorKind: dm.AuthorKindUser, Author: 7, OperationID: dm.ClientEntityWrites},
			Mutations: []dm.Mutation{update},
		}},
	}
	tx, err := db.BeginTx(ctx, nil)
	if err != nil {
		t.Fatal(err)
	}
	defer tx.Rollback()
	if err = log.Append(ctx, tx, b, nil); err != nil {
		t.Fatal(err)
	}
	if err = tx.Commit(); err != nil {
		t.Fatal(err)
	}
	if err = log.Check(ctx, db); err != nil {
		t.Fatal(err)
	}
	if _, err = db.Exec("update blocks set reported_hash=zeroblob(32) where seq=6"); err != nil {
		t.Fatal(err)
	}
	if err = log.Check(ctx, db); err == nil {
		t.Fatal("corrupted head accepted")
	}
}

func TestUnpublishedOnFailure(t *testing.T) {
	src, dst := fixture(t)
	db, err := open(src, "rw")
	if err != nil {
		t.Fatal(err)
	}
	if _, err = db.Exec("update format_version set version=7"); err != nil {
		t.Fatal(err)
	}
	db.Close()
	if _, err = Run(t.Context(), src, dst, testFounding()); err == nil {
		t.Fatal("accepted wrong format")
	}
	if _, err = os.Stat(dst); !os.IsNotExist(err) {
		t.Fatal("published incomplete file")
	}
}

func TestIngressHistory(t *testing.T) {
	c := converter{publications: map[uint64]map[string]publication{}, hosts: map[string]uint64{}, wanted: map[uint64]map[string]*dm.Ingress{}}
	d := &old.Deployment{ID: 42}
	https := &old.HttpsConfig{ContainerPort: 8080, BackendProtocol: 2}
	i := old.Ingress{Hostname: "Example.org"}
	i.Config.Value.Https = https
	apply := func(d *old.Deployment, id uint64, v uint32, k dm.MutationKind) *dm.Ingress {
		t.Helper()
		ms, err := c.ingress(42, d)
		if err != nil {
			t.Fatal(err)
		}
		if v == 0 && len(ms) == 0 {
			return nil
		}
		if len(ms) != 1 || ms[0].Header.EntityID != id || ms[0].Header.Version != v || ms[0].Header.Kind != k {
			t.Fatalf("unexpected ingress diff %+v", ms)
		}
		if k == dm.MutationKindDelete {
			return nil
		}
		return ms[0].Value.(*dm.Ingress)
	}
	apply(d, 0, 0, 0)
	d.Spec.Networking.Ingress = []old.Ingress{i}
	first := apply(d, 1, 1, dm.MutationKindCreate)
	if first.Hostname != "example.org" || first.Config.HttpsConfig.Routes[0].PathPrefix != "/" {
		t.Fatal("noncanonical hostname or path")
	}
	d.Name = "renamed"
	apply(d, 0, 0, 0)
	https.ContainerPort++
	second := i
	second.Config.Value.Https = &old.HttpsConfig{PathPrefix: "/api", BackendProtocol: 1, ContainerPort: 8082}
	d.Spec.Networking.Ingress = append(d.Spec.Networking.Ingress, second)
	updated := apply(d, 1, 2, dm.MutationKindUpdate)
	if len(updated.Config.HttpsConfig.Routes) != 2 || updated.Config.HttpsConfig.Routes[0].Target.ContainerPort != 8081 {
		t.Fatal("lost route")
	}
	apply(nil, 1, 3, dm.MutationKindDelete)
	apply(d, 2, 1, dm.MutationKindCreate)
}

func TestDependencyOrderAndVersionPins(t *testing.T) {
	c := converter{pins: map[identity]*values{}}
	for i, value := range []string{"one", "one", "two"} {
		v := &old.PlainValue{ID: 9, Value: value, Fs: old.PlainValueFs{Key: fmt.Sprint(i)}}
		m := old.Mutation{
			Header: old.MutationHeader{EntityType: 5, EntityID: 9, Version: uint32(i + 1)},
			Body:   old.MutationBody{Payload: old.Some(old.CoreEntity{Value: old.CoreEntityValueOneof{PlainValue: v}})},
		}
		c.index(&m)
	}
	pin := func(n uint32) old.EnvVar {
		return old.EnvVar{Value: old.EnvVarValueOneof{PlainValue: &old.PlainValueEnv{PlainValue: old.PlainValueRef{PlainValueID: 9, Version: n}}}}
	}
	d := &old.Deployment{ID: 2}
	d.Scheduling.Placement.Value.DedicatedNodes = &old.DedicatedNodesScheduling{Nodes: []uint64{1}}
	d.Spec.Workload.Value.Container = &old.ContainerSpec{Runtime: old.ContainerRuntime{EnvVars: map[string]old.EnvVar{"Z": pin(1), "B": pin(2), "A": pin(2)}}}
	out, err := c.deployment(d)
	if err != nil {
		t.Fatal(err)
	}
	deps := out.Dependencies.PlainValues
	if len(deps) != 2 || deps[0].Version != 3 || deps[1].Version != 1 {
		t.Fatal(deps)
	}
	env := out.Spec.ContainerSpec.Container.Runtime.EnvVars
	if env["B"].PlainValueEnv.PlainValueIndex != 0 || env["Z"].PlainValueEnv.PlainValueIndex != 1 {
		t.Fatal("wrong slots")
	}
}

func TestIngressIntroducedOnDeploymentUpdate(t *testing.T) {
	ctx := t.Context()
	src, dst := fixture(t)
	source := pq.Open(src)
	err := source.Tx(ctx, func(q *pq.Queries) error {
		last, err := q.LastBlock(ctx)
		if err != nil {
			return err
		}
		prior, err := q.GetDeploymentVersion(ctx, 42, 1)
		if err != nil {
			return err
		}
		d := prior.Deployment
		route := old.Ingress{Hostname: "app.example.org"}
		route.Config.Value.Https = &old.HttpsConfig{ContainerPort: 8080, BackendProtocol: 2, PathPrefix: "/"}
		d.Spec.Networking.Ingress = []old.Ingress{route}
		w := q.OpenBlock(last, 9000)
		w.Begin(old.UserAuthor(7).InUserSession(3).Header(9000))
		w.Group(old.OperationGroup_OPERATION_GROUP_ENTITY_WRITES)
		w.Apply(ctx, pq.DeploymentMutation(pq.Update, &d))
		w.End(ctx)
		_, err = w.Seal(ctx)
		return err
	})
	source.Close()
	if err != nil {
		t.Fatal(err)
	}
	report, err := Run(ctx, src, dst, testFounding())
	if err != nil {
		t.Fatal(err)
	}
	if report.Ingresses != 1 {
		t.Fatal(report)
	}
	db, err := open(dst, "ro")
	if err != nil {
		t.Fatal(err)
	}
	defer db.Close()
	err = log.Replay(ctx, db, func(b dm.Block) error {
		if b.Seq != 7 {
			return nil
		}
		if len(b.Core) != 2 || b.Core[0].Mutations[0].Header.Version != 2 {
			return errors.New("missing deployment update")
		}
		ingress := b.Core[1].Mutations[0].Value.(*dm.Ingress)
		if ingress.Config.HttpsConfig.Routes[0].Target.DeploymentID != 42 || *b.Core[1].Header.Session.UserSessionId != 3 {
			return errors.New("lost target or user")
		}
		return nil
	})
	if err != nil {
		t.Fatal(err)
	}
}

func testFounding() Founding {
	return Founding{Nonce: make([]byte, 32), RootCommitment: make([]byte, 32), RootSigningPublicKey: bytes.Repeat([]byte{1}, 32), NodeSigningPublicKeys: map[uint64][]byte{1: bytes.Repeat([]byte{2}, 32), 2: bytes.Repeat([]byte{3}, 32)}}
}
