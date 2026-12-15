package pq

import (
	"compress/gzip"
	"context"
	"io"
	"os"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/authz"
	old "github.com/jptrs93/opsagent/backend/storage/primarydb/pq/internal/format7"
	"github.com/jptrs93/opsagent/backend/storage/sqlitedb"
)

// Created by the format-7 Go writer from v0.0.655. After genesis a primary
// creates a custom template, two grants and a mixed invite, then renames
// the cluster_admin grant in a separate block.
func format7Fixture(t *testing.T) string {
	t.Helper()
	path := filepath.Join(t.TempDir(), "primary.db")
	f, err := os.Open("testdata/access-format7.db.gz")
	if err != nil {
		t.Fatal(err)
	}
	defer f.Close()
	z, err := gzip.NewReader(f)
	if err != nil {
		t.Fatal(err)
	}
	defer z.Close()
	b, err := io.ReadAll(z)
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(path, b, 0600); err != nil {
		t.Fatal(err)
	}
	return path
}

func TestAccessUpgrade(t *testing.T) {
	ctx := context.Background()
	path := format7Fixture(t)
	for range 2 {
		if err := UpgradeAccess(ctx, path); err != nil {
			t.Fatal(err)
		}
	}
	copies, err := filepath.Glob(path + ".format7-*")
	if err != nil || len(copies) != 1 || storedFormatForTest(t, copies[0]) != 7 {
		t.Fatalf("recovery copies %v, %v", copies, err)
	}
	q := Open(path)
	defer q.Close()
	if err := q.VerifyLog(ctx); err != nil {
		t.Fatal(err)
	}
	if last, err := q.LastBlockSeq(ctx); err != nil || last != 4 {
		t.Fatalf("last block %d, %v", last, err)
	}
	for range 2 {
		grants, err := q.ListAuthzGrants(ctx)
		if err != nil || len(grants) != 2 {
			t.Fatalf("grants %v, %v", grants, err)
		}
		for _, row := range grants {
			g, err := AuthzGrantEntity(row)
			if err != nil {
				t.Fatal(err)
			}
			if g.ID == 1 {
				if !authz.SameGrantDefinition(&g, &authz.BuiltinGrants()[0]) {
					t.Fatal("wrong built-in grant")
				}
			} else if g.ID != 2 || g.Name.Value != "renamed" || g.Disabled || g.Grant.Value.Template.TemplateID != 1 || !g.Users.AllUsersExcluding.Present {
				t.Fatalf("wrong admin grant %+v", g)
			}
		}
		templates, err := q.ListAuthzGrantTemplates(ctx)
		if err != nil || len(templates) != 2 {
			t.Fatalf("templates %v, %v", templates, err)
		}
		invite, err := q.GetUserInvite(ctx, 1)
		if err != nil || len(invite.Invite.Grants) != 1 || invite.Invite.Grants[0].Value.Template.TemplateID != 1 {
			t.Errorf("invite offers %v, %v", invite.Invite.Grants, err)
		}
		if next, err := q.PeekEntityID(ctx, apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT); err != nil || next != 4 {
			t.Fatalf("next grant %d, %v", next, err)
		}
		rebuildForTest(t, q)
	}
}

func TestAccessUpgradeRollback(t *testing.T) {
	ctx := context.Background()
	path := format7Fixture(t)
	execForTest(t, path, "CREATE TRIGGER stop_upgrade BEFORE UPDATE OF version ON format_version BEGIN SELECT RAISE(ABORT, 'upgrade rollback'); END")
	if err := UpgradeAccess(ctx, path); err == nil {
		t.Fatal("upgrade ignored a failed format change")
	}
	if storedFormatForTest(t, path) != 7 {
		t.Fatal("format changed on failure")
	}
	execForTest(t, path, "DROP TRIGGER stop_upgrade")
	// Retrying requires the original payloads, seals and reduced tables.
	if err := UpgradeAccess(ctx, path); err != nil {
		t.Fatal(err)
	}
	q := Open(path)
	defer q.Close()
	if err := q.VerifyLog(ctx); err != nil {
		t.Fatal(err)
	}
	if last, err := q.LastBlockSeq(ctx); err != nil || last != 4 {
		t.Fatalf("last block after retry %d, %v", last, err)
	}
}

func TestAccessUpgradeIdentifiesAdminByTemplate(t *testing.T) {
	source := &old.AuthzTemplateGrant{TemplateID: authz.ClusterAdminTemplateID}
	grant := old.AuthzGrant{ID: 5, Disabled: true, Name: old.Maybe[string]{Present: true, Value: "cluster_admin"}}
	grant.Users.AllUsersExcluding = old.Maybe[old.UserIdList]{Present: true, Value: old.UserIdList{Values: []uint64{9}}}
	grant.Grant.Value.Template = source
	convert := func() *apigen.AuthzGrant {
		t.Helper()
		encoded, err := convertAccessEntity(int(apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT), grant.Encode(), authz.BuiltinTemplates())
		if err != nil {
			t.Fatal(err)
		}
		g, err := apigen.DecodeAuthzGrant(encoded)
		if err != nil {
			t.Fatal(err)
		}
		return g
	}
	g := convert()
	if !g.Disabled || g.Grant.Value.Template.TemplateID != authz.ClusterAdminTemplateID || !g.Users.AllUsersExcluding.Present || g.Users.AllUsersExcluding.Value.Values[0] != 9 {
		t.Fatalf("changed disabled admin: %+v", g)
	}
	grant.Disabled = false
	source.TemplateID = 3
	g = convert()
	if !g.Disabled || g.Grant.Value.Template != nil {
		t.Fatalf("promoted an unrelated grant named cluster_admin: %+v", g)
	}
}

func TestInstallerChecksSnapshotAndStartupUpgradesLiveLog(t *testing.T) {
	ctx := context.Background()
	path := format7Fixture(t)
	// Leave the old writer open with a committed change in its WAL.
	oldDB := sqlitedb.MustOpenWriter(path)
	defer oldDB.Close()
	if _, err := oldDB.Exec("CREATE TABLE rollout (marker INTEGER)"); err != nil {
		t.Fatal(err)
	}
	check := func(snapshot string) error {
		if snapshot == path {
			t.Fatal("the installer opened the live format-7 database with the new engine")
		}
		q := Open(snapshot)
		defer q.Close()
		if _, err := q.sqlDB().Exec("INSERT INTO rollout VALUES(1)"); err != nil {
			t.Fatal(err)
		}
		return q.VerifyLog(ctx)
	}
	if err := ValidateAccessUpgrade(ctx, path, check); err != nil {
		t.Fatal(err)
	}
	if got := storedFormatForTest(t, path); got != 7 {
		t.Fatalf("installer changed live format to %d", got)
	}
	if _, err := oldDB.Exec("INSERT INTO rollout VALUES(2)"); err != nil {
		t.Fatal(err)
	}
	if err := UpgradeAccess(ctx, path); err != nil {
		t.Fatal(err)
	}
	copies, err := filepath.Glob(path + ".format7-*")
	if err != nil || len(copies) != 1 {
		t.Fatalf("copies: %v, %v", copies, err)
	}
	for _, p := range []string{path, copies[0]} {
		db := sqlitedb.MustOpen(p)
		var value int
		if err := db.QueryRow("SELECT sum(marker) FROM rollout").Scan(&value); err != nil || value != 2 {
			t.Fatalf("snapshot writes or missing WAL data in %s: %d, %v", p, value, err)
		}
		db.Close()
	}
}
