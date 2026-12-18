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

type fakeSudo struct {
	checkErr error
	checked  []string
}

func (f *fakeSudo) CheckFile(_ context.Context, path string) error {
	raw, _ := os.ReadFile(path)
	f.checked = append(f.checked, string(raw))
	return f.checkErr
}

const includeSudoers = "root ALL=(ALL:ALL) ALL\n@includedir DIR/sudoers.d\n"

func testProfiles(t *testing.T, mainConfig, sudoers string) (*profiles, *fakeSSH, *fakeSudo) {
	t.Helper()
	p, host := testSSH(t, mainConfig)
	dir := filepath.Dir(p.files.MainConfig)
	p.sudoFiles = sudoFiles{Main: filepath.Join(dir, "sudoers"), DropIn: filepath.Join(dir, "sudoers.d", "zz-opendeploy")}
	if err := os.WriteFile(p.sudoFiles.Main, []byte(strings.ReplaceAll(sudoers, "DIR", dir)), 0o440); err != nil {
		t.Fatal(err)
	}
	if err := os.Mkdir(filepath.Dir(p.sudoFiles.DropIn), 0o755); err != nil {
		t.Fatal(err)
	}
	sudo := &fakeSudo{}
	p.sudoHost = sudo
	return p, host, sudo
}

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
	return newProfiles(files, host, sudoFiles{DropIn: filepath.Join(dir, "sudoers.d", "zz-opendeploy")}, &fakeSudo{}, nil), host
}

// outcomeOf is the outcome of the wanted profile, which a test expects the
// node to have.
func outcomeOf(t *testing.T, p *profiles) (apigen.Maybe[apigen.AppliedProfile], string) {
	t.Helper()
	of, failure, _, ok := p.outcome()
	if !ok {
		t.Fatal("the wanted profile has no outcome")
	}
	return of, failure
}

func sudoFailureOf(t *testing.T, p *profiles) string {
	t.Helper()
	_, _, failure, ok := p.outcome()
	if !ok {
		t.Fatal("the wanted profile has no outcome")
	}
	return failure
}

const exact, added = apigen.SshKeysMode_SSH_KEYS_MODE_EXACT, apigen.SshKeysMode_SSH_KEYS_MODE_ADDED

func account(user string, keys ...string) apigen.SshAccess {
	return group([]string{user}, keys...)
}

func group(users []string, keys ...string) apigen.SshAccess {
	a := apigen.SshAccess{Users: users}
	for _, k := range keys {
		key, comment, _ := strings.Cut(k, "#")
		a.AuthorizedKeys = append(a.AuthorizedKeys, apigen.AuthorizedKey{Key: key, Comment: comment})
	}
	return a
}

func sshOf(mode apigen.SshKeysMode, access ...apigen.SshAccess) *apigen.SshServer {
	return &apigen.SshServer{Mode: mode, Access: access}
}

func withSudo(d apigen.Maybe[apigen.DesiredProfile], users ...string) apigen.Maybe[apigen.DesiredProfile] {
	d.Value.Profile.Sudo = apigen.Some(apigen.Sudo{PasswordlessUsers: users})
	return d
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
	if _, _, _, ok := p.outcome(); ok {
		t.Fatal("a profile that was not applied yet has an outcome")
	}
	p.reconcile(context.Background())

	got, failure := outcomeOf(t, p)
	if !got.Present || got.Value.ProfileID != 4 || got.Value.Version != 2 || failure != "" || len(got.Value.MissingAccounts) != 0 {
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
	if _, _, _, ok := p.outcome(); ok {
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
	if got, failure := outcomeOf(t, p); !got.Present || failure != "" || !slices.Equal(got.Value.MissingAccounts, []string{"ann", "zed"}) {
		t.Fatalf("applied = %+v with the failure %q, want the missing accounts ann and zed and no failure", got, failure)
	}
	host.accounts = append(host.accounts, "ann", "zed")
	p.reconcile(context.Background())
	if got, _ := outcomeOf(t, p); len(got.Value.MissingAccounts) != 0 || host.reloads != 1 {
		t.Fatalf("after the accounts were made: applied = %+v, reloads = %d, want none missing and no second reload", got, host.reloads)
	}
}

func TestARestartReadsTheProfileTheMachineHoldsFromItsFiles(t *testing.T) {
	p, host := testSSH(t, includeMain)
	wanted := desired(4, 2, &apigen.SshServer{Mode: exact, PasswordAuthentication: true})
	p.want(wanted)
	p.reconcile(context.Background())
	again := newProfiles(p.files, host, p.sudoFiles, p.sudoHost, nil)
	again.reconcile(context.Background())
	if _, _, _, ok := again.outcome(); ok || host.reloads != 1 {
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

func TestTheProfileOfTheNodeToldAgainLeavesItsFilesAndAnEvictionRemovesThem(t *testing.T) {
	p, host, sudo := testProfiles(t, includeMain, includeSudoers)
	wanted := withSudo(desired(4, 1, sshOf(exact, account("ops", testKey))), "ops")
	p.want(wanted)
	p.reconcile(context.Background())
	p.want(wanted)
	p.reconcile(context.Background())
	for _, path := range []string{p.files.DropIn, p.files.KeysDir, p.sudoFiles.DropIn} {
		if _, err := os.Stat(path); err != nil {
			t.Fatalf("%s after the profile was told again: %v", path, err)
		}
	}
	if host.reloads != 1 || len(sudo.checked) != 1 {
		t.Fatalf("reloads = %d and checks of the sudo file = %d, want 1 and 1", host.reloads, len(sudo.checked))
	}

	p.release(context.Background())
	for _, path := range []string{p.files.DropIn, p.files.KeysDir, p.sudoFiles.DropIn} {
		if _, err := os.Stat(path); !errors.Is(err, os.ErrNotExist) {
			t.Fatalf("%s is left after an eviction", path)
		}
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

func TestAnAccountOfSeveralGroupsAcceptsTheKeysOfEachAndAKeyOnce(t *testing.T) {
	p, _ := testSSH(t, includeMain)
	p.want(desired(4, 1, sshOf(added,
		group([]string{"ops", "deploy"}, testKey+"#shared"),
		group([]string{"ops"}, otherKey, testKey+"#again"))))
	p.reconcile(context.Background())
	if got, failure := outcomeOf(t, p); !got.Present || failure != "" {
		t.Fatalf("applied = %+v with the failure %q", got, failure)
	}
	want := map[string]string{"ops": testKey + " shared\n" + otherKey + "\n", "deploy": testKey + " shared\n"}
	if keys := keysOf(t, p); !sameKeys(keys, want) {
		t.Fatalf("keys = %q, want %q", keys, want)
	}
}

func TestTheSudoSectionWritesItsFileAfterVisudoTookIt(t *testing.T) {
	p, host, sudo := testProfiles(t, includeMain, includeSudoers)
	p.want(withSudo(desired(4, 1, nil), "ops", "zed"))
	p.reconcile(context.Background())
	got, _ := outcomeOf(t, p)
	if failure := sudoFailureOf(t, p); failure != "" || !slices.Equal(got.Value.MissingAccounts, []string{"zed"}) {
		t.Fatalf("applied = %+v with the sudo failure %q, want the missing account zed and no failure", got, failure)
	}
	want := "# Written by OpenDeploy from the node profile of this node. Changes are overwritten.\nops ALL=(ALL:ALL) NOPASSWD: ALL\nzed ALL=(ALL:ALL) NOPASSWD: ALL\n"
	raw, _ := os.ReadFile(p.sudoFiles.DropIn)
	info, err := os.Stat(p.sudoFiles.DropIn)
	if err != nil || string(raw) != want || info.Mode().Perm() != 0o440 {
		t.Fatalf("the file is %q with the mode %v (%v), want %q with 0440", raw, info, err, want)
	}
	if len(sudo.checked) != 1 || sudo.checked[0] != want || host.reloads != 0 {
		t.Fatalf("visudo checked %q and sshd was reloaded %d times, want one check of the file and no reload", sudo.checked, host.reloads)
	}
	p.reconcile(context.Background())
	if len(sudo.checked) != 1 {
		t.Fatal("a section the file holds was applied again")
	}

	if err := os.Chmod(p.sudoFiles.DropIn, 0o640); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(p.sudoFiles.DropIn, []byte("intruder ALL=(ALL:ALL) NOPASSWD: ALL\n"), 0o640); err != nil {
		t.Fatal(err)
	}
	p.reconcile(context.Background())
	if raw, _ := os.ReadFile(p.sudoFiles.DropIn); string(raw) != want {
		t.Fatalf("after a hand edit the file is %q, want it written again", raw)
	}

	p.want(desired(4, 2, nil))
	p.reconcile(context.Background())
	if _, err := os.Stat(p.sudoFiles.DropIn); !errors.Is(err, os.ErrNotExist) || sudoFailureOf(t, p) != "" {
		t.Fatalf("a profile with no sudo section left the file (%v) or failed", err)
	}
}

func TestAFailureOfTheSudoSectionLeavesNoFileAndIsStatedBesideTheSSHSection(t *testing.T) {
	for _, tc := range []struct {
		name    string
		sudoers string
		refuse  error
		want    string
	}{
		{"no includedir", "root ALL=(ALL:ALL) ALL\n", nil, "has no includedir"},
		{"refused", includeSudoers, errors.New("syntax error"), "visudo refuses the file"},
	} {
		t.Run(tc.name, func(t *testing.T) {
			p, _, sudo := testProfiles(t, includeMain, tc.sudoers)
			sudo.checkErr = tc.refuse
			p.want(withSudo(desired(4, 1, sshOf(exact, account("ops", testKey))), "ops"))
			p.reconcile(context.Background())
			got, sshFailure := outcomeOf(t, p)
			if failure := sudoFailureOf(t, p); !got.Present || sshFailure != "" || !strings.Contains(failure, tc.want) {
				t.Fatalf("the outcome is of %+v with the SSH failure %q and the sudo failure %q, want SSH applied and a sudo failure that says %q", got, sshFailure, failure, tc.want)
			}
			if keys := keysOf(t, p); !sameKeys(keys, map[string]string{"ops": testKey + "\n"}) {
				t.Fatalf("keys = %q, want the SSH section applied", keys)
			}
			entries, _ := os.ReadDir(filepath.Dir(p.sudoFiles.DropIn))
			if len(entries) != 0 {
				t.Fatalf("a failed sudo section left %d files", len(entries))
			}
			checks := len(sudo.checked)
			p.reconcile(context.Background())
			if len(sudo.checked) != checks {
				t.Fatalf("a section that failed was applied again within %s", profileRetry)
			}
		})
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
