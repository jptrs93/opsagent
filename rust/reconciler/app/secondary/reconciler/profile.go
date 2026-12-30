package reconciler

import (
	"bytes"
	"context"
	"errors"
	"fmt"
	"io/fs"
	"log/slog"
	"maps"
	"os"
	"os/exec"
	"os/user"
	"path/filepath"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
)

// profileRetry is how soon a section that failed is applied again while the
// profile stays the same.
const profileRetry = 5 * time.Minute

// sshFiles is where the node writes the SSH section of its profile. The
// drop-in sorts before the drop-ins a distribution or cloud-init writes, as
// sshd takes the first value it reads of a keyword. The keys of each account
// are a file named by the account in KeysDir, beside the configuration,
// where sshd finds them with %u.
type sshFiles struct {
	MainConfig string
	DropIn     string
	KeysDir    string
}

var hostSSHFiles = sshFiles{
	MainConfig: "/etc/ssh/sshd_config",
	DropIn:     "/etc/ssh/sshd_config.d/00-opendeploy.conf",
	KeysDir:    "/etc/ssh/opendeploy_authorized_keys",
}

// sudoFiles is where the node writes the sudo section of its profile.
type sudoFiles struct {
	Main   string
	DropIn string
}

// sudo takes the last rule that matches, so the drop-in sorts after the
// files a distribution or cloud-init writes.
var hostSudoFiles = sudoFiles{
	Main:   "/etc/sudoers",
	DropIn: "/etc/sudoers.d/zz-opendeploy",
}

// sudoHost is what the sudo section runs on the machine.
type sudoHost interface {
	// CheckFile runs visudo -cf on a file.
	CheckFile(ctx context.Context, path string) error
}

// sshHost is what the SSH section runs on the machine.
type sshHost interface {
	// Check runs sshd -t.
	Check(ctx context.Context) error
	// Effective runs sshd -T and returns its output.
	Effective(ctx context.Context) (string, error)
	// Reload has the running sshd read its configuration again. Open
	// sessions stay.
	Reload(ctx context.Context) error
	// HasAccount reports whether the machine has the account.
	HasAccount(name string) bool
}

// profiles applies the profile of the node to its machine. What the machine
// holds is read from its files, so a restart keeps nothing of its own.
type profiles struct {
	files     sshFiles
	host      sshHost
	sudoFiles sudoFiles
	sudoHost  sudoHost
	changed   func()

	// applying is held while the files are written or removed, so an
	// eviction does not race an attempt.
	applying sync.Mutex

	mu       sync.Mutex
	wanted   apigen.Maybe[apigen.DesiredProfile]
	received bool
	// settled is the outcome of the last attempt: the profile it was of,
	// with the accounts the machine misses, and the failure of each
	// section, empty when the machine holds the section.
	settled bool
	of      apigen.Maybe[apigen.AppliedProfile]
	ssh     sectionFailure
	sudo    sectionFailure
	kick    chan struct{}
}

// The values are those of ProfileSshFailure in the specification, and the
// first five those of ProfileSudoFailure.
type profileCause uint8

const (
	profileUnknown profileCause = iota + 1
	profileNoMainConfig
	profileNoInclude
	profileWriteFailed
	profileCheckFailed
	profileOverridden
	profileReloadFailed
)

type sectionFailure struct {
	cause profileCause
	at    time.Time
}

func newProfiles(files sshFiles, host sshHost, sudoFiles sudoFiles, sudoHost sudoHost, changed func()) *profiles {
	return &profiles{files: files, host: host, sudoFiles: sudoFiles, sudoHost: sudoHost, changed: changed, kick: make(chan struct{}, 1)}
}

// want takes the profile a desired state states, absent when the node
// references none.
func (p *profiles) want(wanted apigen.Maybe[apigen.DesiredProfile]) {
	p.mu.Lock()
	p.wanted, p.received = wanted, true
	p.mu.Unlock()
	select {
	case p.kick <- struct{}{}:
	default:
	}
}

// release stops applying a profile and removes what the node wrote, for an
// evicted node.
func (p *profiles) release(ctx context.Context) {
	p.applying.Lock()
	defer p.applying.Unlock()
	p.mu.Lock()
	p.received, p.settled, p.wanted = false, false, apigen.Maybe[apigen.DesiredProfile]{}
	p.mu.Unlock()
	if _, err := p.applySSH(ctx, apigen.Maybe[apigen.SshServer]{}); err != nil {
		slog.WarnContext(ctx, "removing the SSH section of the node profile failed", "err", err)
	}
	if _, err := p.applySudo(ctx, apigen.Maybe[apigen.Sudo]{}); err != nil {
		slog.WarnContext(ctx, "removing the sudo section of the node profile failed", "err", err)
	}
}

// outcome is how the profile of the node stands against the wanted one: the
// profile the last attempt was of, and the failure of each section. ok is
// false while the wanted profile has no outcome.
func (p *profiles) outcome() (of apigen.Maybe[apigen.AppliedProfile], sshFailure, sudoFailure profileCause, ok bool) {
	p.mu.Lock()
	defer p.mu.Unlock()
	if !p.received || !p.settled || !sameTarget(p.of, targetOf(p.wanted)) {
		return of, 0, 0, false
	}
	return p.of, p.ssh.cause, p.sudo.cause, true
}

// run applies the wanted profile when it is taken, and checks every interval
// that the files still hold it and which of its accounts the machine has.
func (p *profiles) run(ctx context.Context, interval time.Duration) {
	for {
		p.reconcile(ctx)
		select {
		case <-ctx.Done():
			return
		case <-p.kick:
		case <-time.After(interval):
		}
	}
}

func (p *profiles) reconcile(ctx context.Context) {
	p.applying.Lock()
	defer p.applying.Unlock()
	p.mu.Lock()
	if !p.received {
		p.mu.Unlock()
		return
	}
	wanted := p.wanted
	next := targetOf(wanted)
	var lastSSH, lastSudo sectionFailure
	if p.settled && sameTarget(p.of, next) {
		lastSSH, lastSudo = p.ssh, p.sudo
	}
	p.mu.Unlock()

	var ssh apigen.Maybe[apigen.SshServer]
	var sudo apigen.Maybe[apigen.Sudo]
	if wanted.Present {
		ssh, sudo = wanted.Value.Profile.Ssh, wanted.Value.Profile.Sudo
		next.Value.MissingAccounts = p.missingAccounts(ssh, sudo)
	}
	sshOutcome := attempt(ctx, "SSH", next, ssh.Present, p.holds(ssh), lastSSH, func() (profileCause, error) { return p.applySSH(ctx, ssh) })
	sudoOutcome := attempt(ctx, "sudo", next, sudo.Present, p.holdsSudo(sudo), lastSudo, func() (profileCause, error) { return p.applySudo(ctx, sudo) })
	p.record(next, sshOutcome, sudoOutcome)
}

// attempt applies a section the machine does not hold, unless the same
// profile failed less than profileRetry ago, and returns how the section
// stands.
func attempt(ctx context.Context, section string, of apigen.Maybe[apigen.AppliedProfile], present, holds bool, last sectionFailure, apply func() (profileCause, error)) sectionFailure {
	if holds {
		return sectionFailure{}
	}
	if last.cause != 0 && time.Since(last.at) < profileRetry {
		return last
	}
	if cause, err := apply(); err != nil {
		slog.ErrorContext(ctx, fmt.Sprintf("applying the %s section of the node profile failed; the machine keeps the configuration it had", section), "err", err)
		return sectionFailure{cause: cause, at: time.Now()}
	}
	if present {
		slog.InfoContext(ctx, fmt.Sprintf("applied the %s section of node profile %d version %d", section, of.Value.ProfileID, of.Value.Version))
	}
	return sectionFailure{}
}

func (p *profiles) record(of apigen.Maybe[apigen.AppliedProfile], ssh, sudo sectionFailure) {
	p.mu.Lock()
	same := p.settled && p.ssh.cause == ssh.cause && p.sudo.cause == sudo.cause && sameTarget(p.of, of) && slices.Equal(p.of.Value.MissingAccounts, of.Value.MissingAccounts)
	p.settled, p.of, p.ssh, p.sudo = true, of, ssh, sudo
	p.mu.Unlock()
	if !same && p.changed != nil {
		p.changed()
	}
}

// targetOf is the profile an attempt at a wanted profile is of, absent when
// none is wanted.
func targetOf(wanted apigen.Maybe[apigen.DesiredProfile]) apigen.Maybe[apigen.AppliedProfile] {
	if !wanted.Present {
		return apigen.Maybe[apigen.AppliedProfile]{}
	}
	return apigen.Some(apigen.AppliedProfile{ProfileID: wanted.Value.Profile.ID, Version: wanted.Value.Version})
}

func sameTarget(a, b apigen.Maybe[apigen.AppliedProfile]) bool {
	if a.Present != b.Present {
		return false
	}
	return !a.Present || (a.Value.ProfileID == b.Value.ProfileID && a.Value.Version == b.Value.Version)
}

// missingAccounts is the accounts the profile lists that the machine does
// not have, sorted, and the first MaxMissingAccounts of them.
func (p *profiles) missingAccounts(ssh apigen.Maybe[apigen.SshServer], sudo apigen.Maybe[apigen.Sudo]) []string {
	var missing []string
	note := func(users []string) {
		for _, user := range users {
			if apigen.IsAccountName(user) && !p.host.HasAccount(user) {
				missing = append(missing, user)
			}
		}
	}
	for _, group := range ssh.Value.Access {
		note(group.Users)
	}
	note(sudo.Value.PasswordlessUsers)
	slices.Sort(missing)
	return apigen.First(slices.Compact(missing), apigen.MaxMissingAccounts)
}

// sshState is what the SSH section holds on the machine: the drop-in, nil
// when absent, and the keys file of each account, nil when the directory is
// absent.
type sshState struct {
	dropIn []byte
	keys   map[string][]byte
}

func (a sshState) equal(b sshState) bool {
	return bytes.Equal(a.dropIn, b.dropIn) && (a.keys == nil) == (b.keys == nil) && maps.EqualFunc(a.keys, b.keys, bytes.Equal)
}

// wantedSSH is the state the section puts on the machine. With no section it
// is the state with no file.
func (p *profiles) wantedSSH(ssh apigen.Maybe[apigen.SshServer]) sshState {
	if !ssh.Present {
		return sshState{}
	}
	return sshState{dropIn: sshDropIn(ssh.Value, p.files.KeysDir), keys: accountKeys(ssh.Value.Access)}
}

func (p *profiles) heldSSH() sshState {
	held := sshState{dropIn: readOptional(p.files.DropIn)}
	entries, err := os.ReadDir(p.files.KeysDir)
	if err != nil {
		return held
	}
	held.keys = map[string][]byte{}
	for _, e := range entries {
		if e.Type().IsRegular() {
			held.keys[e.Name()] = readOptional(filepath.Join(p.files.KeysDir, e.Name()))
		}
	}
	return held
}

// holds reports whether the files on the machine are those of the section.
func (p *profiles) holds(ssh apigen.Maybe[apigen.SshServer]) bool {
	return p.heldSSH().equal(p.wantedSSH(ssh))
}

// putSSH makes the files on the machine those of a state: it writes the keys
// of each account, removes the keys of an account the state does not hold,
// and writes or removes the drop-in.
func (p *profiles) putSSH(s sshState) error {
	if s.keys == nil {
		if err := os.RemoveAll(p.files.KeysDir); err != nil {
			return err
		}
	} else {
		if err := os.MkdirAll(p.files.KeysDir, 0o755); err != nil {
			return err
		}
		if err := os.Chmod(p.files.KeysDir, 0o755); err != nil {
			return err
		}
		entries, err := os.ReadDir(p.files.KeysDir)
		if err != nil {
			return err
		}
		for _, e := range entries {
			if _, kept := s.keys[e.Name()]; !kept {
				if err := os.RemoveAll(filepath.Join(p.files.KeysDir, e.Name())); err != nil {
					return err
				}
			}
		}
		for name, content := range s.keys {
			if err := writeFileAtomic(filepath.Join(p.files.KeysDir, name), content, 0o644); err != nil {
				return err
			}
		}
	}
	if s.dropIn == nil {
		if err := os.Remove(p.files.DropIn); err != nil && !errors.Is(err, os.ErrNotExist) {
			return err
		}
		return nil
	}
	if err := os.MkdirAll(filepath.Dir(p.files.DropIn), 0o755); err != nil {
		return err
	}
	return writeFileAtomic(p.files.DropIn, s.dropIn, 0o644)
}

// applySSH writes the section, or removes what the node wrote when the
// section is absent. sshd checks the files before it reads them, and a
// failure puts the files back as they were, so the running sshd never sees
// a configuration that failed.
func (p *profiles) applySSH(ctx context.Context, ssh apigen.Maybe[apigen.SshServer]) (profileCause, error) {
	if ssh.Present {
		if cause, err := requireInclude(p.files); err != nil {
			return cause, err
		}
		for _, group := range ssh.Value.Access {
			if err := requireAccountNames(group.Users); err != nil {
				return profileUnknown, err
			}
		}
	}
	before, want := p.heldSSH(), p.wantedSSH(ssh)
	if !ssh.Present && before.equal(want) {
		return 0, nil
	}
	restore := func() {
		if err := p.putSSH(before); err != nil {
			slog.ErrorContext(ctx, "putting back the SSH files failed", "err", err)
		}
	}
	if err := p.putSSH(want); err != nil {
		restore()
		return profileWriteFailed, err
	}
	if err := p.host.Check(ctx); err != nil {
		restore()
		return profileCheckFailed, fmt.Errorf("sshd refuses the configuration: %w", err)
	}
	if ssh.Present {
		effective, err := p.host.Effective(ctx)
		if err != nil {
			restore()
			return profileCheckFailed, fmt.Errorf("reading the effective configuration of sshd: %w", err)
		}
		if err := takesEffect(effective, ssh.Value, p.files.KeysDir); err != nil {
			restore()
			return profileOverridden, err
		}
	}
	if err := p.host.Reload(ctx); err != nil {
		restore()
		if again := p.host.Reload(ctx); again != nil {
			slog.ErrorContext(ctx, "reloading sshd with the configuration it had failed", "err", again)
		}
		return profileReloadFailed, fmt.Errorf("reloading sshd: %w", err)
	}
	return 0, nil
}

func requireAccountNames(users []string) error {
	for _, user := range users {
		if !apigen.IsAccountName(user) {
			return fmt.Errorf("%q is not an account name", user)
		}
	}
	return nil
}

// requireInclude refuses a main configuration that does not read the
// directory of the drop-in.
func requireInclude(files sshFiles) (profileCause, error) {
	raw, err := os.ReadFile(files.MainConfig)
	if err != nil {
		return mainConfigCause(err), fmt.Errorf("reading the configuration of sshd: %w", err)
	}
	dir := filepath.Dir(files.DropIn)
	for _, line := range strings.Split(string(raw), "\n") {
		fields := strings.Fields(line)
		if len(fields) < 2 || !strings.EqualFold(fields[0], "Include") {
			continue
		}
		for _, pattern := range fields[1:] {
			if !filepath.IsAbs(pattern) {
				pattern = filepath.Join(filepath.Dir(files.MainConfig), pattern)
			}
			if ok, _ := filepath.Match(pattern, files.DropIn); ok || filepath.Dir(pattern) == dir {
				return 0, nil
			}
		}
	}
	return profileNoInclude, fmt.Errorf("%s has no Include of %s", files.MainConfig, dir)
}

func mainConfigCause(err error) profileCause {
	if errors.Is(err, fs.ErrNotExist) {
		return profileNoMainConfig
	}
	return profileUnknown
}

// authorizedKeysFile is the AuthorizedKeysFile the section states: the file
// of the account alone in Exact mode, and in Added mode the account's own
// files after it, as OpenSSH reads them by default.
func authorizedKeysFile(ssh apigen.SshServer, keysDir string) string {
	own := filepath.Join(keysDir, "%u")
	if ssh.Mode == apigen.SshKeysMode_SSH_KEYS_MODE_EXACT {
		return own
	}
	return own + " .ssh/authorized_keys .ssh/authorized_keys2"
}

// takesEffect checks that sshd takes the values of the section, and that no
// other configuration it reads first sets them.
func takesEffect(effective string, ssh apigen.SshServer, keysDir string) error {
	want := map[string]string{
		"passwordauthentication": yesNo(ssh.PasswordAuthentication),
		"authorizedkeysfile":     authorizedKeysFile(ssh, keysDir),
	}
	if ssh.Mode == apigen.SshKeysMode_SSH_KEYS_MODE_EXACT {
		want["authorizedkeyscommand"] = "none"
	}
	got := map[string]string{}
	for _, line := range strings.Split(effective, "\n") {
		key, value, ok := strings.Cut(strings.TrimSpace(line), " ")
		if ok {
			if _, wanted := want[key]; wanted {
				got[key] = strings.TrimSpace(value)
			}
		}
	}
	for _, key := range slices.Sorted(maps.Keys(want)) {
		if got[key] != want[key] {
			return fmt.Errorf("another configuration of sshd sets %s to %q before the profile", key, got[key])
		}
	}
	return nil
}

func sshDropIn(ssh apigen.SshServer, keysDir string) []byte {
	var b strings.Builder
	b.WriteString("# Written by OpenDeploy from the node profile of this node. Changes are overwritten.\n")
	fmt.Fprintf(&b, "PasswordAuthentication %s\n", yesNo(ssh.PasswordAuthentication))
	fmt.Fprintf(&b, "ChallengeResponseAuthentication %s\n", yesNo(ssh.PasswordAuthentication))
	fmt.Fprintf(&b, "AuthorizedKeysFile %s\n", authorizedKeysFile(ssh, keysDir))
	if ssh.Mode == apigen.SshKeysMode_SSH_KEYS_MODE_EXACT {
		b.WriteString("AuthorizedKeysCommand none\n")
	}
	return []byte(b.String())
}

// accountKeys is the keys file of each account: the keys of every group
// that lists it, a key once.
func accountKeys(access []apigen.SshAccess) map[string][]byte {
	files := map[string][]byte{}
	seen := map[string]map[string]bool{}
	for _, group := range access {
		for _, user := range group.Users {
			if seen[user] == nil {
				seen[user] = map[string]bool{}
			}
			for _, k := range group.AuthorizedKeys {
				body := apigen.KeyBody(k.Key)
				if seen[user][body] {
					continue
				}
				seen[user][body] = true
				line := strings.TrimSpace(k.Key)
				if c := strings.TrimSpace(k.Comment); c != "" {
					line += " " + c
				}
				files[user] = append(files[user], line+"\n"...)
			}
		}
	}
	return files
}

func sudoDropIn(sudo apigen.Sudo) []byte {
	var b strings.Builder
	b.WriteString("# Written by OpenDeploy from the node profile of this node. Changes are overwritten.\n")
	for _, user := range sudo.PasswordlessUsers {
		fmt.Fprintf(&b, "%s ALL=(ALL:ALL) NOPASSWD: ALL\n", user)
	}
	return []byte(b.String())
}

func (p *profiles) wantedSudo(sudo apigen.Maybe[apigen.Sudo]) []byte {
	if !sudo.Present {
		return nil
	}
	return sudoDropIn(sudo.Value)
}

func (p *profiles) holdsSudo(sudo apigen.Maybe[apigen.Sudo]) bool {
	return bytes.Equal(readOptional(p.sudoFiles.DropIn), p.wantedSudo(sudo))
}

// applySudo writes the section, or removes the file the node wrote when the
// section is absent. visudo checks the file before sudo reads it.
func (p *profiles) applySudo(ctx context.Context, sudo apigen.Maybe[apigen.Sudo]) (profileCause, error) {
	if !sudo.Present {
		if err := os.Remove(p.sudoFiles.DropIn); err != nil && !errors.Is(err, os.ErrNotExist) {
			return profileWriteFailed, err
		}
		return 0, nil
	}
	if cause, err := requireIncludeDir(p.sudoFiles); err != nil {
		return cause, err
	}
	if err := requireAccountNames(sudo.Value.PasswordlessUsers); err != nil {
		return profileUnknown, err
	}
	// sudo reads no file of the directory whose name holds a dot, so the
	// candidate is not a rule until it is renamed.
	candidate := p.sudoFiles.DropIn + ".tmp"
	if err := os.WriteFile(candidate, p.wantedSudo(sudo), 0o440); err != nil {
		return profileWriteFailed, err
	}
	if err := os.Chmod(candidate, 0o440); err != nil {
		return profileWriteFailed, err
	}
	if err := p.sudoHost.CheckFile(ctx, candidate); err != nil {
		os.Remove(candidate)
		return profileCheckFailed, fmt.Errorf("visudo refuses the file: %w", err)
	}
	if err := os.Rename(candidate, p.sudoFiles.DropIn); err != nil {
		return profileWriteFailed, err
	}
	return 0, nil
}

// requireIncludeDir refuses a main configuration of sudo that does not read
// the directory of the drop-in.
func requireIncludeDir(files sudoFiles) (profileCause, error) {
	raw, err := os.ReadFile(files.Main)
	if err != nil {
		return mainConfigCause(err), fmt.Errorf("reading the configuration of sudo: %w", err)
	}
	dir := filepath.Dir(files.DropIn)
	for _, line := range strings.Split(string(raw), "\n") {
		fields := strings.Fields(line)
		if len(fields) == 2 && (fields[0] == "@includedir" || fields[0] == "#includedir") && filepath.Clean(fields[1]) == dir {
			return 0, nil
		}
	}
	return profileNoInclude, fmt.Errorf("%s has no includedir of %s", files.Main, dir)
}

func yesNo(v bool) string {
	if v {
		return "yes"
	}
	return "no"
}

func readOptional(path string) []byte {
	raw, err := os.ReadFile(path)
	if err != nil {
		return nil
	}
	return raw
}

func writeFileAtomic(path string, content []byte, mode os.FileMode) error {
	tmp := path + ".tmp"
	if err := os.WriteFile(tmp, content, mode); err != nil {
		return err
	}
	if err := os.Chmod(tmp, mode); err != nil {
		return err
	}
	return os.Rename(tmp, path)
}

// systemSSH is the sshd of the machine and its systemd unit.
type systemSSH struct{}

func (systemSSH) sshd() string {
	if path, err := exec.LookPath("sshd"); err == nil {
		return path
	}
	return "/usr/sbin/sshd"
}

func (s systemSSH) Check(ctx context.Context) error {
	// A socket-activated sshd that has not started has no privilege
	// separation directory, and sshd -t refuses every configuration then.
	if err := os.MkdirAll("/run/sshd", 0o755); err != nil {
		return err
	}
	out, err := exec.CommandContext(ctx, s.sshd(), "-t").CombinedOutput()
	if err != nil {
		return fmt.Errorf("%w: %s", err, strings.TrimSpace(string(out)))
	}
	return nil
}

func (s systemSSH) Effective(ctx context.Context) (string, error) {
	out, err := exec.CommandContext(ctx, s.sshd(), "-T").CombinedOutput()
	if err != nil {
		return "", fmt.Errorf("%w: %s", err, strings.TrimSpace(string(out)))
	}
	return string(out), nil
}

// Reload reloads the unit of sshd when it runs. A socket-activated sshd that
// does not run reads the configuration with its next connection.
func (systemSSH) Reload(ctx context.Context) error {
	for _, unit := range []string{"ssh.service", "sshd.service"} {
		state, err := exec.CommandContext(ctx, "systemctl", "show", "-p", "LoadState", "--value", unit).Output()
		if err != nil || strings.TrimSpace(string(state)) != "loaded" {
			continue
		}
		out, err := exec.CommandContext(ctx, "systemctl", "try-reload-or-restart", unit).CombinedOutput()
		if err != nil {
			return fmt.Errorf("%w: %s", err, strings.TrimSpace(string(out)))
		}
		return nil
	}
	return errors.New("no systemd unit of sshd is loaded")
}

// HasAccount looks the account up with os/user, which reads /etc/passwd in
// a build without cgo. An account another service provides, such as LDAP,
// is then reported as missing.
func (systemSSH) HasAccount(name string) bool {
	_, err := user.Lookup(name)
	return err == nil
}

// systemSudo is the sudo of the machine.
type systemSudo struct{}

func (systemSudo) CheckFile(ctx context.Context, path string) error {
	visudo, err := exec.LookPath("visudo")
	if err != nil {
		visudo = "/usr/sbin/visudo"
	}
	out, err := exec.CommandContext(ctx, visudo, "-c", "-f", path).CombinedOutput()
	if err != nil {
		return fmt.Errorf("%w: %s", err, strings.TrimSpace(string(out)))
	}
	return nil
}
