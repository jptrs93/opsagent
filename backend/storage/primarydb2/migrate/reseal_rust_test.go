//go:build rustreplay

package migrate

import (
	"bytes"
	"encoding/hex"
	"fmt"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"syscall"
	"testing"
	"time"

	old "github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/custody"
	"github.com/jptrs93/opsagent/backend/storage/blocklog"
	"github.com/jptrs93/opsagent/backend/storage/disklog"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/util/certu"
)

func boolSetting(v bool) old.BoolSetting {
	return old.BoolSetting{Value: old.BoolSettingValue{Value: old.BoolSettingValueValueOneof{Literal: &v}}}
}

func stringSetting(v string) old.StringSetting {
	return old.StringSetting{Value: old.StringSettingValue{Value: old.StringSettingValueValueOneof{Literal: &v}}}
}

func sourceSettings() *old.SystemConfig {
	return &old.SystemConfig{
		NetworkUlaPrefix: []byte{0xfd, 1, 2, 3, 4, 5},
		Settings: old.ClusterSettings{
			HttpWeb:  old.HttpWebSettings{Enabled: boolSetting(true), Listen: stringSetting(":8080")},
			HttpsWeb: old.HttpsWebSettings{Enabled: boolSetting(false), Listen: stringSetting(":8443"), TlsSelfManaged: boolSetting(true), AcmeHosts: stringSetting(""), AcmeEmail: stringSetting("")},
			Cluster:  old.ClusterListenSettings{Listen: stringSetting(":7443")},
			Backup: old.BackupSettings{Enabled: boolSetting(false), S3AccessKeyID: stringSetting(""), S3Bucket: stringSetting(""), S3Path: stringSetting(""),
				S3Region: stringSetting(""), S3Endpoint: stringSetting("")},
			LargeAssets: old.LargeAssetsSettings{UseSeparateS3: boolSetting(false), S3AccessKeyID: stringSetting(""), S3Bucket: stringSetting(""), S3Path: stringSetting(""),
				S3Region: stringSetting(""), S3Endpoint: stringSetting(""), KeepLocalCopy: boolSetting(true)},
			Auth:    old.AuthSettings{PasswordLoginEnabled: boolSetting(false), RequirePasskey: boolSetting(false)},
			Archive: old.ArchiveSettings{Enabled: boolSetting(false), S3Path: stringSetting("")},
		},
	}
}

// The Rust engine recovers the converted log from the log files, unlocks the
// vault from master.key and the machine keyslots as the Rust primary does at
// its start, and opens a secret of each seal.
func TestRustOpensWhatTheConversionSealed(t *testing.T) {
	ctx := t.Context()
	src, _ := fixture(t)
	q := pq.Open(src)
	defer q.Close()
	none := func(*old.Block) error { return nil }
	err := write(t, q, 9000, none,
		pq.SystemConfigMutation(pq.Create, sourceSettings()),
		secret(pq.Create, 11, 40, "token", "first"),
		secret(pq.Create, 12, 0, "internal.cluster.ca.key", "authority"),
		secret(pq.Create, 13, 0, "internal.acme.cert.example.org", "certificate"),
		space(40, "sealed"),
		secret(pq.Update, 11, 40, "token", "second"))
	if err != nil {
		t.Fatal(err)
	}
	s := testSealing(t)
	data := s.keys.Dir
	db := newLog(t, filepath.Join(t.TempDir(), "log.db"))
	session, err := Open(ctx, q, db, s.founding, s.keys)
	if err != nil {
		t.Fatal(err)
	}
	// A block the session follows, and a share no key names.
	if err = write(t, q, 9100, func(b *old.Block) error {
		p, err := session.Prepare(ctx, b)
		if err != nil {
			return err
		}
		if err = p.Rollback(ctx); err != nil {
			return err
		}
		return os.ErrInvalid
	}, space(41, "never")); err != os.ErrInvalid {
		t.Fatal(err)
	}
	var pending *Pending
	err = write(t, q, 9200, func(b *old.Block) (err error) {
		pending, err = session.Prepare(ctx, b)
		return err
	}, space(41, "later"), secret(pq.Create, 14, 41, "token", "third"))
	if err != nil {
		t.Fatal(err)
	}
	if _, err = pending.Commit(); err != nil {
		t.Fatal(err)
	}
	if err = session.Check(ctx); err != nil {
		t.Fatal(err)
	}
	l, err := blocklog.Open(data, blocklog.ChunkBytes)
	if err != nil {
		t.Fatal(err)
	}
	if _, err = disklog.Level(ctx, db, l, blocklog.TenantID(session.Tenant())); err != nil {
		t.Fatal(err)
	}
	l.Close()

	crates, err := filepath.Abs("../../../../rust/crates")
	if err != nil {
		t.Fatal(err)
	}
	source, err := filepath.Abs("testdata/open_sealed.rs")
	if err != nil {
		t.Fatal(err)
	}
	dir := t.TempDir()
	manifest := fmt.Sprintf(`[workspace]
[package]
name="open-sealed"
edition="2024"
version="0.0.0"

[[bin]]
name="open-sealed"
path=%q

[dependencies]
`, source)
	for _, crate := range []string{"auth", "blocklog", "custody", "datamodel", "engine", "matstate"} {
		manifest += fmt.Sprintf("%s={path=%q}\n", crate, filepath.Join(crates, crate))
	}
	if err = os.WriteFile(filepath.Join(dir, "Cargo.toml"), []byte(manifest), 0o600); err != nil {
		t.Fatal(err)
	}
	// The versions the workspace builds with, so that Cargo resolves nothing anew.
	lock, err := os.ReadFile(filepath.Join(crates, "..", "Cargo.lock"))
	if err != nil {
		t.Fatal(err)
	}
	if err = os.WriteFile(filepath.Join(dir, "Cargo.lock"), lock, 0o600); err != nil {
		t.Fatal(err)
	}
	args := []string{"run", "--quiet", "--", data, filepath.Join(dir, "state.mat"), testRootCode}
	for id, value := range map[uint64]string{11: "second", 12: "authority", 13: "certificate", 14: "third"} {
		args = append(args, fmt.Sprintf("%d=%s", id, hex.EncodeToString([]byte(value))))
	}
	cmd := exec.CommandContext(ctx, "cargo", args...)
	cmd.Dir = dir
	cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
	if err = cmd.Run(); err != nil {
		t.Fatal(err)
	}
}

func freeAddress(t *testing.T) string {
	t.Helper()
	l, err := net.Listen("tcp", "127.0.0.1:0")
	if err != nil {
		t.Fatal(err)
	}
	defer l.Close()
	return l.Addr().String()
}

// OPD_NODE_BINARY names an opendeploy-node binary. It starts twice on a
// converted data directory: the first start writes its own block. The source
// holds a cluster PKI the Go primary issued. The leader of the fixture has
// no capacity the Rust primary accepts, so the source states one.
func TestRustNodeStartsOnAConversion(t *testing.T) {
	binary := os.Getenv("OPD_NODE_BINARY")
	if binary == "" {
		t.Skip("OPD_NODE_BINARY names no opendeploy-node binary")
	}
	ctx := t.Context()
	src, _ := fixture(t)
	q := pq.Open(src)
	defer q.Close()
	s := testSealing(t)
	data := s.keys.Dir
	row, err := q.GetNodeRowByID(ctx, 1)
	if err != nil {
		t.Fatal(err)
	}
	leader := row.Event.Value
	leader.Reported.Capacity = old.Some(old.NodeCapacity{CpuCount: 4, MemoryBytes: 8 << 30, DiskBytes: 100 << 30})
	ca, caKey, err := certu.GenerateClusterCA("opendeploy-cluster")
	if err != nil {
		t.Fatal(err)
	}
	workloadCA, workloadKey, err := certu.GenerateClusterCA("opendeploy-workload-ca")
	if err != nil {
		t.Fatal(err)
	}
	cert, key, err := certu.GenerateNodeCertificateWithServerName(ca, caKey, custody.MemberIdentifier(s.keys.Master), "opendeploy-primary")
	if err != nil {
		t.Fatal(err)
	}
	settings := sourceSettings()
	web := freeAddress(t)
	settings.Settings.HttpWeb.Listen = stringSetting(web)
	settings.Settings.Cluster.Listen = stringSetting(freeAddress(t))
	err = write(t, q, 9000, func(*old.Block) error { return nil },
		pq.SystemConfigMutation(pq.Create, settings),
		secret(pq.Create, 21, 0, "internal.cluster.ca.cert", string(ca)),
		secret(pq.Create, 22, 0, "internal.cluster.ca.key", string(caKey)),
		secret(pq.Create, 23, 0, "internal.workload.ca.cert", string(workloadCA)),
		secret(pq.Create, 24, 0, "internal.workload.ca.key", string(workloadKey)),
		secret(pq.Create, 25, 0, "internal.cluster.primary.cert", string(cert)),
		secret(pq.Create, 26, 0, "internal.cluster.primary.key", string(key)),
		secret(pq.Create, 11, 40, "token", "first"),
		space(40, "sealed"),
		pq.NodeMutation(pq.Update, &leader))
	if err != nil {
		t.Fatal(err)
	}
	db := newLog(t, filepath.Join(t.TempDir(), "log.db"))
	session, err := Open(ctx, q, db, s.founding, s.keys)
	if err != nil {
		t.Fatal(err)
	}
	l, err := blocklog.Open(data, blocklog.ChunkBytes)
	if err != nil {
		t.Fatal(err)
	}
	tenant := blocklog.TenantID(session.Tenant())
	if _, err = disklog.Level(ctx, db, l, tenant); err != nil {
		t.Fatal(err)
	}
	converted := l.Head(tenant)
	l.Close()
	roles := `{"role":"primary","options":{"web":null,"releases":null,"cert":null,"key":null,"web_ca":null,"origin":null,"underlay_address":"127.0.0.1","backup_directory":null,"local_worker":true}}`
	if err = os.WriteFile(filepath.Join(data, "run.json"), []byte(roles), 0o600); err != nil {
		t.Fatal(err)
	}
	for pass := range 2 {
		output := filepath.Join(t.TempDir(), "node.out")
		file, err := os.Create(output)
		if err != nil {
			t.Fatal(err)
		}
		cmd := exec.CommandContext(ctx, binary, "run", "--data", data, "--observe-only")
		cmd.Stdout, cmd.Stderr = file, file
		if err = cmd.Start(); err != nil {
			t.Fatal(err)
		}
		exited := make(chan error, 1)
		go func() { exited <- cmd.Wait() }()
		listening := []byte("Listening on http://" + web)
		for deadline := time.Now().Add(30 * time.Second); ; time.Sleep(100 * time.Millisecond) {
			said, _ := os.ReadFile(output)
			if bytes.Contains(said, listening) {
				break
			}
			select {
			case err := <-exited:
				t.Fatalf("start %d: %v\n%s", pass+1, err, said)
			default:
			}
			if time.Now().After(deadline) {
				cmd.Process.Kill()
				t.Fatalf("start %d does not listen\n%s", pass+1, said)
			}
		}
		cmd.Process.Signal(syscall.SIGTERM)
		if err = <-exited; err != nil {
			t.Fatalf("start %d: %v", pass+1, err)
		}
		file.Close()
	}
	l, err = blocklog.Open(data, blocklog.ChunkBytes)
	if err != nil {
		t.Fatal(err)
	}
	defer l.Close()
	if names := shares(t, data); len(names) != 5 {
		t.Fatalf("share files %v", names)
	}
	fmt.Printf("the Rust node started twice on %d converted blocks and its log holds %d\n", converted, l.Head(tenant))
}
