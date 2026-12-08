package main

import (
	"errors"
	"fmt"
	"os"
	"path/filepath"
	"slices"
	"strings"
)

// The node profile case writes an Exact profile for the account Lima signs
// in to worker-1 as, with two keys: the key Lima signs in with, which a
// profile that names the only keys sshd accepts must keep, and a test key
// made for the run, which the check signs in with. It also lists an account
// the machine does not have, nodeProfileMissingAccount, with the test key.

const nodeProfileMissingAccount = "e2e-nobody"

func (c *config) nodeProfileKeyPath() string {
	return filepath.Join(c.StateDir, "node-profile-key")
}

// prepareNodeProfileKeys makes the test key and returns the account Lima
// signs in to worker-1 as and the public keys the case lists.
func (c *config) prepareNodeProfileKeys() (user, lima, test string, err error) {
	home, err := os.UserHomeDir()
	if err != nil {
		return "", "", "", err
	}
	raw, err := os.ReadFile(filepath.Join(env("LIMA_HOME", filepath.Join(home, ".lima")), "_config", "user.pub"))
	if err != nil {
		return "", "", "", fmt.Errorf("reading the public key Lima signs in with: %w", err)
	}
	user, err = c.vmOutput(c.SecondaryName, "whoami")
	if err != nil {
		return "", "", "", fmt.Errorf("reading the account Lima signs in to %s as: %w", c.SecondaryName, err)
	}
	key := c.nodeProfileKeyPath()
	for _, path := range []string{key, key + ".pub", filepath.Join(c.ResultsDir, "node-profile.env")} {
		if err := os.Remove(path); err != nil && !errors.Is(err, os.ErrNotExist) {
			return "", "", "", err
		}
	}
	if err := quietRun("ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "opendeploy-e2e-node-profile", "-f", key); err != nil {
		return "", "", "", err
	}
	pub, err := os.ReadFile(key + ".pub")
	if err != nil {
		return "", "", "", err
	}
	return strings.TrimSpace(user), strings.TrimSpace(string(raw)), strings.TrimSpace(string(pub)), nil
}

// nodeProfileSSH signs in to a VM with one key alone, on a connection of its
// own, and runs true. Lima's shared connection is not used, since it signed
// in before the profile.
func (c *config) nodeProfileSSH(vm, user, port, key string) (string, error) {
	return combinedOutput("ssh", "-p", port, "-i", key,
		"-o", "IdentitiesOnly=yes", "-o", "IdentityAgent=none", "-o", "BatchMode=yes",
		"-o", "PreferredAuthentications=publickey", "-o", "StrictHostKeyChecking=no",
		"-o", "UserKnownHostsFile=/dev/null", "-o", "ControlMaster=no", "-o", "ControlPath=none",
		"-o", "ConnectTimeout=10", user+"@127.0.0.1", "true")
}

const nodeProfileSSHDScript = `
set -euo pipefail
sshd -T | grep -Ei '^(passwordauthentication|authorizedkeysfile|authorizedkeyscommand) '
`

const nodeProfileKeysScript = `
set -euo pipefail
cd /etc/ssh/opendeploy_authorized_keys
for f in *; do printf 'keysfile %s %s\n' "$f" "$(wc -l < "$f" | tr -d ' ')"; done
`

const nodeProfileSudoScript = `
set -euo pipefail
stat -c 'mode %a %U' /etc/sudoers.d/zz-opendeploy
grep -v '^#' /etc/sudoers.d/zz-opendeploy
visudo -c >/dev/null
`

func (c *config) nodeProfileChecks() error {
	stateFile := filepath.Join(c.ResultsDir, "node-profile.env")
	state, err := loadShellEnvFile(stateFile)
	if err != nil {
		logf("Skipping the node profile check: the flows did not run that case (%s is missing)", stateFile)
		return nil
	}
	if state["NODE_PROFILE_MACHINE"] != "worker-1" {
		return fmt.Errorf("the node profile case applied a profile to %q, and the check signs in to worker-1", state["NODE_PROFILE_MACHINE"])
	}
	vm := c.SecondaryName
	return c.step("node profile checks", "sshd on worker-1 accepts the keys of its Exact node profile alone, and sudo reads its sudo section", func() error {
		effective, err := c.vmEnvSudoOutput(vm, map[string]string{}, nodeProfileSSHDScript)
		if err != nil {
			return fmt.Errorf("reading the configuration of sshd: %w\n%s", err, effective)
		}
		for _, want := range []string{"passwordauthentication no", "authorizedkeysfile /etc/ssh/opendeploy_authorized_keys/%u\n", "authorizedkeyscommand none"} {
			if !strings.Contains(strings.ToLower(effective)+"\n", want) {
				return fmt.Errorf("sshd on %s does not take %q from the profile:\n%s", vm, strings.TrimSpace(want), effective)
			}
		}
		user, err := c.vmOutput(vm, "whoami")
		if err != nil {
			return err
		}
		user = strings.TrimSpace(user)
		files, err := c.vmEnvSudoOutput(vm, map[string]string{}, nodeProfileKeysScript)
		if err != nil {
			return fmt.Errorf("listing the keys files of the profile: %w\n%s", err, files)
		}
		var got []string
		for _, line := range strings.Split(files, "\n") {
			if rest, ok := strings.CutPrefix(strings.TrimSpace(line), "keysfile "); ok {
				got = append(got, rest)
			}
		}
		want := []string{user + " 2", nodeProfileMissingAccount + " 1"}
		slices.Sort(got)
		slices.Sort(want)
		if !slices.Equal(got, want) {
			return fmt.Errorf("the keys files on %s are %q, want a file of two keys for %s and of one key for %s", vm, files, user, nodeProfileMissingAccount)
		}
		port, err := output("limactl", "list", "--format", "{{.SSHLocalPort}}", vm)
		if err != nil {
			return err
		}
		port = strings.TrimSpace(port)
		if out, err := c.nodeProfileSSH(vm, user, port, c.nodeProfileKeyPath()); err != nil {
			return fmt.Errorf("signing in to %s with the test key of the profile: %w\n%s", vm, err, out)
		}
		logf("Node profile check: signed in to %s as %s with the test key of the profile", vm, user)

		other := filepath.Join(c.StateDir, "node-profile-other-key")
		for _, path := range []string{other, other + ".pub"} {
			_ = os.Remove(path)
		}
		if err := quietRun("ssh-keygen", "-q", "-t", "ed25519", "-N", "", "-C", "opendeploy-e2e-not-in-profile", "-f", other); err != nil {
			return err
		}
		pub, err := os.ReadFile(other + ".pub")
		if err != nil {
			return err
		}
		line := strings.TrimSpace(string(pub))
		if err := c.vmBash(vm, fmt.Sprintf("mkdir -p ~/.ssh && printf '%%s\\n' %s >> ~/.ssh/authorized_keys", shellQuote(line))); err != nil {
			return err
		}
		out, signInErr := c.nodeProfileSSH(vm, user, port, other)
		if err := c.vmBash(vm, fmt.Sprintf("grep -vxF %s ~/.ssh/authorized_keys > ~/.ssh/authorized_keys.e2e || true; mv ~/.ssh/authorized_keys.e2e ~/.ssh/authorized_keys; chmod 600 ~/.ssh/authorized_keys", shellQuote(line))); err != nil {
			return err
		}
		if signInErr == nil {
			return fmt.Errorf("a key in ~/.ssh/authorized_keys of %s and not in the profile signed in to %s:\n%s", user, vm, out)
		}
		logf("Node profile check: a key in ~/.ssh/authorized_keys and not in the profile is refused on %s", vm)

		sudoers, err := c.vmEnvSudoOutput(vm, map[string]string{}, nodeProfileSudoScript)
		if err != nil {
			return fmt.Errorf("reading the sudo file of the profile: %w\n%s", err, sudoers)
		}
		wantSudo := "mode 440 root\n" + user + " ALL=(ALL:ALL) NOPASSWD: ALL\n" + nodeProfileMissingAccount + " ALL=(ALL:ALL) NOPASSWD: ALL"
		if strings.TrimSpace(sudoers) != wantSudo {
			return fmt.Errorf("the sudo file of the profile on %s is\n%s\nwant\n%s", vm, sudoers, wantSudo)
		}
		logf("Node profile check: the sudo file of the profile on %s holds its accounts and visudo takes the configuration", vm)
		return nil
	})
}
