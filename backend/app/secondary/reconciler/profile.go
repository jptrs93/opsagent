package reconciler

import (
	"bytes"
	"context"
	"errors"
	"fmt"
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

	"github.com/jptrs93/opsagent/backend/apigen"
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
	files   sshFiles
	host    sshHost
	changed func()

	// applying is held while the files are written or removed, so an
	// eviction does not race an attempt.
	applying sync.Mutex

	mu       sync.Mutex
	wanted   apigen.Maybe[apigen.DesiredProfile]
	received bool
	// settled is the outcome of the last attempt: the profile it was of,
	// with the accounts the machine misses, and the failure of its SSH
	// section, empty when the machine holds the section.
	settled  bool
	of       apigen.Maybe[apigen.AppliedProfile]
	failure  string
	failedAt time.Time
	kick     chan struct{}
}

func newProfiles(files sshFiles, host sshHost, changed func()) *profiles {
	return &profiles{files: files, host: host, changed: changed, kick: make(chan struct{}, 1)}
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
	if err := p.applySSH(ctx, apigen.Maybe[apigen.SshServer]{}); err != nil {
		slog.WarnContext(ctx, "removing the SSH section of the node profile failed", "err", err)
	}
}

// outcome is how the profile of the node stands against the wanted one: the
// profile the last attempt was of, and the failure of its SSH section. ok is
// false while the wanted profile has no outcome.
func (p *profiles) outcome() (of apigen.Maybe[apigen.AppliedProfile], failure string, ok bool) {
	p.mu.Lock()
	defer p.mu.Unlock()
	if !p.received || !p.settled || !sameTarget(p.of, targetOf(p.wanted)) {
		return of, "", false
	}
	return p.of, p.failure, true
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
	failed := p.settled && p.failure != "" && sameTarget(p.of, targetOf(wanted)) && time.Since(p.failedAt) < profileRetry
	p.mu.Unlock()

	next := targetOf(wanted)
	var ssh apigen.Maybe[apigen.SshServer]
	if wanted.Present {
		ssh = wanted.Value.Profile.Ssh
		next.Value.SshMissingAccounts = p.missingAccounts(ssh)
	}
	if p.holds(ssh) {
		p.record(next, "")
		return
	}
	if failed {
		return
	}
	err := p.applySSH(ctx, ssh)
	if err != nil {
		slog.ErrorContext(ctx, "applying the SSH section of the node profile failed; the machine keeps the configuration it had", "err", err)
		p.record(next, err.Error())
		return
	}
	if ssh.Present {
		slog.InfoContext(ctx, fmt.Sprintf("applied the SSH section of node profile %d version %d", next.Value.ProfileID, next.Value.Version))
	}
	p.record(next, "")
}

func (p *profiles) record(of apigen.Maybe[apigen.AppliedProfile], failure string) {
	p.mu.Lock()
	same := p.settled && p.failure == failure && sameTarget(p.of, of) && slices.Equal(p.of.Value.SshMissingAccounts, of.Value.SshMissingAccounts)
	p.settled, p.of, p.failure = true, of, failure
	if failure != "" {
		p.failedAt = time.Now()
	}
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

// missingAccounts is the accounts the section lists that the machine does
// not have, sorted.
func (p *profiles) missingAccounts(ssh apigen.Maybe[apigen.SshServer]) []string {
	if !ssh.Present {
		return nil
	}
	var missing []string
	for _, a := range ssh.Value.Accounts {
		if !p.host.HasAccount(a.User) {
			missing = append(missing, a.User)
		}
	}
	slices.Sort(missing)
	return slices.Compact(missing)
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
	keys := map[string][]byte{}
	for _, a := range ssh.Value.Accounts {
		keys[a.User] = authorizedKeys(a.AuthorizedKeys)
	}
	return sshState{dropIn: sshDropIn(ssh.Value, p.files.KeysDir), keys: keys}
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
func (p *profiles) applySSH(ctx context.Context, ssh apigen.Maybe[apigen.SshServer]) error {
	if ssh.Present {
		if err := requireInclude(p.files); err != nil {
			return err
		}
	}
	before, want := p.heldSSH(), p.wantedSSH(ssh)
	if !ssh.Present && before.equal(want) {
		return nil
	}
	restore := func() {
		if err := p.putSSH(before); err != nil {
			slog.ErrorContext(ctx, "putting back the SSH files failed", "err", err)
		}
	}
	if err := p.putSSH(want); err != nil {
		restore()
		return err
	}
	if err := p.host.Check(ctx); err != nil {
		restore()
		return fmt.Errorf("sshd refuses the configuration: %w", err)
	}
	if ssh.Present {
		effective, err := p.host.Effective(ctx)
		if err != nil {
			restore()
			return fmt.Errorf("reading the effective configuration of sshd: %w", err)
		}
		if err := takesEffect(effective, ssh.Value, p.files.KeysDir); err != nil {
			restore()
			return err
		}
	}
	if err := p.host.Reload(ctx); err != nil {
		restore()
		if again := p.host.Reload(ctx); again != nil {
			slog.ErrorContext(ctx, "reloading sshd with the configuration it had failed", "err", again)
		}
		return fmt.Errorf("reloading sshd: %w", err)
	}
	return nil
}

// requireInclude refuses a main configuration that does not read the
// directory of the drop-in.
func requireInclude(files sshFiles) error {
	raw, err := os.ReadFile(files.MainConfig)
	if err != nil {
		return fmt.Errorf("reading the configuration of sshd: %w", err)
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
				return nil
			}
		}
	}
	return fmt.Errorf("%s has no Include of %s", files.MainConfig, dir)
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

func authorizedKeys(keys []apigen.AuthorizedKey) []byte {
	var b strings.Builder
	for _, k := range keys {
		b.WriteString(strings.TrimSpace(k.Key))
		if c := strings.TrimSpace(k.Comment); c != "" {
			b.WriteString(" ")
			b.WriteString(c)
		}
		b.WriteString("\n")
	}
	return []byte(b.String())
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
