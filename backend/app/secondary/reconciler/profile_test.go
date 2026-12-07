package reconciler

import (
	"context"
	"errors"
	"os"
	"path/filepath"
	"slices"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

const (
	testKey  = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"
	otherKey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB"
)

type fakeSSH struct {
	files     sshFiles
	checkErr  error
	reloadErr error
	// override is a value of the effective configuration that another file
	// sets first.
	override map[string]string
	accounts []string
	reloads  int
	checks   int
}

func (f *fakeSSH) Check(context.Context) error {
	f.checks++
	return f.checkErr
}

func (f *fakeSSH) Effective(context.Context) (string, error) {
	values := map[string]string{"passwordauthentication": "yes", "authorizedkeysfile": ".ssh/authorized_keys .ssh/authorized_keys2", "authorizedkeyscommand": "none"}
	if raw, err := os.ReadFile(f.files.DropIn); err == nil {
		for _, line := range strings.Split(string(raw), "\n") {
			key, value, ok := strings.Cut(line, " ")
			if ok && !strings.HasPrefix(key, "#") {
				values[strings.ToLower(key)] = value
			}
		}
	}
	for k, v := range f.override {
		values[k] = v
	}
	var b strings.Builder
	for k, v := range values {
		b.WriteString(k + " " + v + "\n")
	}
	return b.String(), nil
}

func (f *fakeSSH) Reload(context.Context) error {
	f.reloads++
	if f.reloads == 1 {
		return f.reloadErr
	}
	return nil
}

func (f *fakeSSH) HasAccount(name string) bool { return slices.Contains(f.accounts, name) }

func testSSH(t *testing.T, mainConfig string) (*profiles, *fakeSSH) {
	t.Helper()
	dir := t.TempDir()
	files := sshFiles{
		MainConfig: filepath.Join(dir, "sshd_config"),
		DropIn:     filepath.Join(dir, "sshd_config.d", "00-opendeploy.conf"),
		KeysDir:    filepath.Join(dir, "opendeploy_authorized_keys"),
	}
	if err := os.WriteFile(files.MainConfig, []byte(strings.ReplaceAll(mainConfig, "DIR", dir)), 0o644); err != nil {
		t.Fatal(err)
	}
	host := &fakeSSH{files: files, accounts: []string{"root", "ops", "deploy"}}
	return newProfiles(files, host, nil), host
}

// outcomeOf is the outcome of the wanted profile, which a test expects the
// node to have.
func outcomeOf(t *testing.T, p *profiles) (apigen.Maybe[apigen.AppliedProfile], string) {
	t.Helper()
	of, failure, ok := p.outcome()
	if !ok {
		t.Fatal("the wanted profile has no outcome")
	}
	return of, failure
}

const exact, added = apigen.SshKeysMode_SSH_KEYS_MODE_EXACT, apigen.SshKeysMode_SSH_KEYS_MODE_ADDED

func account(user string, keys ...string) apigen.SshAccount {
	a := apigen.SshAccount{User: user}
	for _, k := range keys {
		key, comment, _ := strings.Cut(k, "#")
		a.AuthorizedKeys = append(a.AuthorizedKeys, apigen.AuthorizedKey{Key: key, Comment: comment})
	}
	return a
}

func sshOf(mode apigen.SshKeysMode, accounts ...apigen.SshAccount) *apigen.SshServer {
	return &apigen.SshServer{Mode: mode, Accounts: accounts}
}

func desired(id, version uint64, ssh *apigen.SshServer) apigen.Maybe[apigen.DesiredProfile] {
	p := apigen.NodeProfile{ID: id, Name: "ops"}
	if ssh != nil {
		p.Ssh = apigen.Some(*ssh)
	}
	return apigen.Some(apigen.DesiredProfile{Profile: p, Version: version})
}

func keysOf(t *testing.T, p *profiles) map[string]string {
	t.Helper()
	entries, err := os.ReadDir(p.files.KeysDir)
	if errors.Is(err, os.ErrNotExist) {
		return nil
	}
	if err != nil {
		t.Fatal(err)
	}
	out := map[string]string{}
	for _, e := range entries {
		raw, _ := os.ReadFile(filepath.Join(p.files.KeysDir, e.Name()))
		out[e.Name()] = string(raw)
	}
	return out
}

const includeMain = "Include DIR/sshd_config.d/*.conf\nPasswordAuthentication yes\n"

func TestAnExactProfileWritesTheKeysOfEachAccountAndTheDropInAndReloads(t *testing.T) {
	p, host := testSSH(t, includeMain)
	p.want(desired(4, 2, sshOf(exact, account("ops", testKey+"#ops@laptop", otherKey), account("root", otherKey))))
	if _, _, ok := p.outcome(); ok {
		t.Fatal("a profile that was not applied yet has an outcome")
	}
	p.reconcile(context.Background())

	got, failure := outcomeOf(t, p)
	if !got.Present || got.Value.ProfileID != 4 || got.Value.Version != 2 || failure != "" || len(got.Value.SshMissingAccounts) != 0 {
		t.Fatalf("applied = %+v with the failure %q, want profile 4 version 2 with no failure", got, failure)
	}
	want := map[string]string{"ops": testKey + " ops@laptop\n" + otherKey + "\n", "root": otherKey + "\n"}
	if keys := keysOf(t, p); !sameKeys(keys, want) {
		t.Fatalf("keys = %q, want %q", keys, want)
	}
	dropIn, _ := os.ReadFile(p.files.DropIn)
	for _, line := range []string{"PasswordAuthentication no\n", "AuthorizedKeysFile " + p.files.KeysDir + "/%u\n", "AuthorizedKeysCommand none\n"} {
		if !strings.Contains(string(dropIn), line) {
			t.Fatalf("drop-in = %q, want the line %q", dropIn, line)
		}
	}
	if host.reloads != 1 {
		t.Fatalf("reloads = %d, want 1", host.reloads)
	}
	p.reconcile(context.Background())
	if host.reloads != 1 {
		t.Fatalf("a profile the files hold was applied again: reloads = %d", host.reloads)
	}

	p.want(desired(4, 3, sshOf(exact, account("ops", testKey))))
	if _, _, ok := p.outcome(); ok {
		t.Fatal("the outcome of version 2 is taken as the outcome of version 3")
	}
	p.reconcile(context.Background())
	if keys := keysOf(t, p); !sameKeys(keys, map[string]string{"ops": testKey + "\n"}) {
		t.Fatalf("after root left the profile the keys are %q, want those of ops alone", keys)
	}
}

func TestAnAddedProfileKeepsTheOwnKeysOfEachAccount(t *testing.T) {
	p, _ := testSSH(t, includeMain)
	p.want(desired(4, 1, sshOf(added, account("ops", testKey))))
	p.reconcile(context.Background())
	if got, failure := outcomeOf(t, p); !got.Present || failure != "" {
		t.Fatalf("applied = %+v with the failure %q", got, failure)
	}
	dropIn, _ := os.ReadFile(p.files.DropIn)
	if !strings.Contains(string(dropIn), "AuthorizedKeysFile "+p.files.KeysDir+"/%u .ssh/authorized_keys .ssh/authorized_keys2\n") || strings.Contains(string(dropIn), "AuthorizedKeysCommand") {
		t.Fatalf("drop-in = %q, want the profile's file before the account's own and no AuthorizedKeysCommand", dropIn)
	}
}

func TestAnAccountTheMachineDoesNotHaveIsStated(t *testing.T) {
	p, host := testSSH(t, includeMain)
	p.want(desired(4, 1, sshOf(exact, account("ops", testKey), account("zed", testKey), account("ann", testKey))))
	p.reconcile(context.Background())
	if got, failure := outcomeOf(t, p); !got.Present || failure != "" || !slices.Equal(got.Value.SshMissingAccounts, []string{"ann", "zed"}) {
		t.Fatalf("applied = %+v with the failure %q, want the missing accounts ann and zed and no failure", got, failure)
	}
	host.accounts = append(host.accounts, "ann", "zed")
	p.reconcile(context.Background())
	if got, _ := outcomeOf(t, p); len(got.Value.SshMissingAccounts) != 0 || host.reloads != 1 {
		t.Fatalf("after the accounts were made: applied = %+v, reloads = %d, want none missing and no second reload", got, host.reloads)
	}
}

func TestARestartReadsTheProfileTheMachineHoldsFromItsFiles(t *testing.T) {
	p, host := testSSH(t, includeMain)
	wanted := desired(4, 2, &apigen.SshServer{Mode: exact, PasswordAuthentication: true})
	p.want(wanted)
	p.reconcile(context.Background())
	again := newProfiles(p.files, host, nil)
	again.reconcile(context.Background())
	if _, _, ok := again.outcome(); ok || host.reloads != 1 {
		t.Fatalf("a restart before the first desired state has an outcome or touched the machine: reloads = %d", host.reloads)
	}
	again.want(wanted)
	again.reconcile(context.Background())
	if got, failure := outcomeOf(t, again); !got.Present || got.Value.ProfileID != 4 || got.Value.Version != 2 || failure != "" || host.reloads != 1 {
		t.Fatalf("after a restart the outcome is %+v with the failure %q and %d reloads, want profile 4 version 2 and no second reload", got, failure, host.reloads)
	}
}

func TestAFailureLeavesTheFilesAsTheyWereAndIsStated(t *testing.T) {
	for _, tc := range []struct {
		name  string
		main  string
		setup func(*fakeSSH)
		want  string
	}{
		{"no include", "PasswordAuthentication yes\n", func(*fakeSSH) {}, "has no Include"},
		{"refused", includeMain, func(h *fakeSSH) { h.checkErr = errors.New("bad option") }, "sshd refuses the configuration"},
		{"overridden", includeMain, func(h *fakeSSH) { h.override = map[string]string{"passwordauthentication": "yes"} }, "sets passwordauthentication"},
		{"command", includeMain, func(h *fakeSSH) {
			h.override = map[string]string{"authorizedkeyscommand": "/usr/bin/ec2-instance-connect"}
		}, "sets authorizedkeyscommand"},
		{"reload", includeMain, func(h *fakeSSH) { h.reloadErr = errors.New("unit failed") }, "reloading sshd"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			p, host := testSSH(t, tc.main)
			tc.setup(host)
			p.want(desired(4, 1, sshOf(exact, account("ops", testKey))))
			p.reconcile(context.Background())
			got, failure := outcomeOf(t, p)
			if !got.Present || got.Value.Version != 1 || !strings.Contains(failure, tc.want) {
				t.Fatalf("the outcome is of %+v with the failure %q, want version 1 with a failure that says %q", got, failure, tc.want)
			}
			for _, path := range []string{p.files.DropIn, p.files.KeysDir} {
				if _, err := os.Stat(path); !errors.Is(err, os.ErrNotExist) {
					t.Fatalf("%s is left after a failure", path)
				}
			}
		})
	}
}

func TestAFailureOfAChangePutsBackTheKeysOfTheVersionBefore(t *testing.T) {
	p, host := testSSH(t, includeMain)
	p.want(desired(4, 1, sshOf(exact, account("ops", testKey), account("root", testKey))))
	p.reconcile(context.Background())
	before := keysOf(t, p)
	host.checkErr = errors.New("bad option")
	p.want(desired(4, 2, sshOf(exact, account("ops", otherKey))))
	p.reconcile(context.Background())
	if got, failure := outcomeOf(t, p); got.Value.Version != 2 || failure == "" {
		t.Fatalf("the outcome is of %+v with the failure %q, want version 2 failed", got, failure)
	}
	if keys := keysOf(t, p); !sameKeys(keys, before) {
		t.Fatalf("after a failed change the keys are %q, want those of version 1 %q", keys, before)
	}
	checks := host.checks
	p.reconcile(context.Background())
	if host.checks != checks {
		t.Fatalf("a section that failed was applied again within %s", profileRetry)
	}
	host.checkErr = nil
	p.want(desired(4, 3, sshOf(exact, account("ops", otherKey))))
	p.reconcile(context.Background())
	if got, failure := outcomeOf(t, p); got.Value.Version != 3 || failure != "" {
		t.Fatalf("the outcome of the version after a failed one is of %+v with the failure %q, want version 3 applied", got, failure)
	}
}

func TestNoProfileRemovesWhatTheNodeWrote(t *testing.T) {
	p, host := testSSH(t, includeMain)
	p.want(desired(4, 1, sshOf(exact, account("ops", testKey))))
	p.reconcile(context.Background())
	p.want(apigen.Maybe[apigen.DesiredProfile]{})
	p.reconcile(context.Background())
	if got, failure := outcomeOf(t, p); got.Present || failure != "" {
		t.Fatalf("the outcome is of %+v with the failure %q, want no profile and no failure", got, failure)
	}
	for _, path := range []string{p.files.DropIn, p.files.KeysDir} {
		if _, err := os.Stat(path); !errors.Is(err, os.ErrNotExist) {
			t.Fatalf("%s is left with no profile", path)
		}
	}
	if host.reloads != 2 {
		t.Fatalf("reloads = %d, want 2", host.reloads)
	}
}

func TestAFileChangedByHandIsWrittenAgain(t *testing.T) {
	p, host := testSSH(t, includeMain)
	p.want(desired(4, 1, sshOf(exact, account("ops", testKey))))
	p.reconcile(context.Background())
	if err := os.WriteFile(filepath.Join(p.files.KeysDir, "ops"), []byte("ssh-rsa AAAA intruder\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(p.files.KeysDir, "root"), []byte("ssh-rsa AAAA intruder\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	p.reconcile(context.Background())
	if keys := keysOf(t, p); !sameKeys(keys, map[string]string{"ops": testKey + "\n"}) || host.reloads != 2 {
		t.Fatalf("keys = %q reloads = %d, want the keys of the profile written again and no other account", keys, host.reloads)
	}
}

func sameKeys(a, b map[string]string) bool {
	if len(a) != len(b) {
		return false
	}
	for k, v := range a {
		if other, ok := b[k]; !ok || other != v {
			return false
		}
	}
	return true
}
