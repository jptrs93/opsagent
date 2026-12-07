package installer

import (
	"bytes"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestRenderEnvTemplateDoesNotPersistInitialSettings(t *testing.T) {
	httpOnly := true
	webListen := ":8080"
	env := string(renderEnvTemplate(installOptions{
		httpOnly:  &httpOnly,
		webListen: &webListen,
	}))

	if strings.Contains(env, "OPENDEPLOY_INITIAL_") {
		t.Fatalf("env contains initial bootstrap settings:\n%s", env)
	}
}

func TestRenderEnvTemplateDoesNotWriteInitialWebTLS(t *testing.T) {
	certPEM := "-----BEGIN CERTIFICATE-----\nabc\n-----END CERTIFICATE-----\n-----BEGIN PRIVATE KEY-----\ndef\n-----END PRIVATE KEY-----\n"
	env := string(renderEnvTemplate(installOptions{webTLSCertPEM: &certPEM}))

	if strings.Contains(env, "TLS_CERT") || strings.Contains(env, "abc") || strings.Contains(env, "def") {
		t.Fatalf("env contains TLS PEM material:\n%s", env)
	}
}

func TestStripInitialEnvValuesPreservesRuntimeSettings(t *testing.T) {
	env := stripInitialEnvValues([]byte("OPENDEPLOY_INITIAL_MASTER_PASSWORD_HASH=hash\nOPENDEPLOY_INITIAL_WEB_HTTPS_ENABLED=true\nOPENDEPLOY_UNDERLAY_ADDRESS=10.0.0.1\n"))
	if strings.Contains(string(env), "OPENDEPLOY_INITIAL_") {
		t.Fatalf("initial values remain:\n%s", env)
	}
	if !strings.Contains(string(env), "OPENDEPLOY_UNDERLAY_ADDRESS=10.0.0.1") {
		t.Fatalf("runtime setting was removed:\n%s", env)
	}
}

func TestParseInstallPrimaryRejectsEmptyTLSPEMFile(t *testing.T) {
	path := t.TempDir() + "/empty.pem"
	if err := os.WriteFile(path, []byte(" \n"), 0o600); err != nil {
		t.Fatalf("WriteFile: %v", err)
	}
	_, _, err := parseInstallPrimary([]string{"--web-tls-cert-pem-file", path})
	if err == nil || !strings.Contains(err.Error(), "must not be empty") {
		t.Fatalf("parseInstallPrimary err = %v, want empty PEM error", err)
	}
}

func TestParseInstallPrimaryRejectsInvalidTLSPEMFile(t *testing.T) {
	path := t.TempDir() + "/invalid.pem"
	if err := os.WriteFile(path, []byte("not a cert"), 0o600); err != nil {
		t.Fatalf("WriteFile: %v", err)
	}
	_, _, err := parseInstallPrimary([]string{"--web-tls-cert-pem-file", path})
	if err == nil || !strings.Contains(err.Error(), "certificate chain and private key") {
		t.Fatalf("parseInstallPrimary err = %v, want invalid PEM error", err)
	}
}

const testNodeInviteLink = "https://primary.example/node-invite/n_1.secret?ca=sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"

func TestParseInstallSecondaryRequiresAnInvite(t *testing.T) {
	_, _, err := parseInstallSecondary([]string{"--cluster-addr", "primary:9443"})
	if err == nil || !strings.Contains(err.Error(), "--invite") {
		t.Fatalf("parseInstallSecondary err = %v, want an error that names --invite", err)
	}
}

func TestParseInstallSecondaryRefusesWhatIsNoInviteLink(t *testing.T) {
	for _, link := range []string{
		"primary:9444",
		"https://primary.example/node-invite/n_1.secret",
		"https://primary.example/node-invite/i_1.secret?ca=sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
		"https://primary.example/invite/n_1.secret?ca=sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
	} {
		if _, _, err := parseInstallSecondary([]string{"--cluster-addr", "primary:9443", "--invite", link}); err == nil || !strings.Contains(err.Error(), "--invite") {
			t.Fatalf("parseInstallSecondary(%q) err = %v, want an error that names --invite", link, err)
		}
	}
}

func TestParseInstallSecondaryStoresTheInvite(t *testing.T) {
	_, opts, err := parseInstallSecondary([]string{"--cluster-addr", "primary:9443", "--invite", testNodeInviteLink})
	if err != nil {
		t.Fatalf("parseInstallSecondary: %v", err)
	}
	if opts.nodeInvite == nil || *opts.nodeInvite != testNodeInviteLink {
		t.Fatal("the invite was not stored")
	}
	env := string(renderEnvTemplate(opts))
	if !strings.Contains(env, "OPENDEPLOY_NODE_INVITE="+testNodeInviteLink+"\n") || !strings.Contains(env, "OPENDEPLOY_PRIMARY_CLUSTER_ADDR=primary:9443") {
		t.Fatalf("env missing the invite or the cluster address:\n%s", env)
	}
}

func TestParseInstallStoresOptionalUnderlayAddress(t *testing.T) {
	_, opts, err := parseInstallSecondary([]string{
		"--cluster-addr", "primary:9443",
		"--invite", testNodeInviteLink,
		"--underlay-address", "10.0.0.2",
	})
	if err != nil {
		t.Fatalf("parseInstallSecondary: %v", err)
	}
	if opts.underlayAddress == nil || *opts.underlayAddress != "10.0.0.2" {
		t.Fatalf("underlay address = %v, want 10.0.0.2", opts.underlayAddress)
	}
	env := string(renderEnvTemplate(opts))
	if !strings.Contains(env, "OPENDEPLOY_UNDERLAY_ADDRESS=10.0.0.2") {
		t.Fatalf("env missing underlay address:\n%s", env)
	}
}

func TestRenderOpenDeployUnitUsesRestartAlways(t *testing.T) {
	unit := renderOpenDeployUnit(installOptions{role: "primary"})
	if !strings.Contains(string(unit), "Restart=always") {
		t.Fatalf("unit missing Restart=always:\n%s", unit)
	}
}

func TestRenderOpenDeployUnitRunsAsRoot(t *testing.T) {
	unit := string(renderOpenDeployUnit(installOptions{role: "secondary"}))
	for _, want := range []string{"User=root\n", "Group=root\n", "NoNewPrivileges=yes\n"} {
		if !strings.Contains(unit, want) {
			t.Fatalf("unit is missing %q:\n%s", want, unit)
		}
	}
	for _, gone := range []string{"AmbientCapabilities", "User=opendeploy", "sudo"} {
		if strings.Contains(unit, gone) {
			t.Fatalf("unit still mentions %q:\n%s", gone, unit)
		}
	}
	for _, namespaced := range []string{"PrivateTmp=", "ProtectSystem=", "ProtectHome=", "ProtectKernelLogs="} {
		if strings.Contains(unit, "\n"+namespaced) {
			t.Fatalf("unit sets %s, which hides the agent's netns bind mounts from containerd", namespaced)
		}
	}
}

func TestRenderContainerdConfigLeavesSocketToRoot(t *testing.T) {
	config := renderContainerdConfig()
	if strings.Contains(config, "gid") {
		t.Fatalf("containerd config scopes the socket to a group:\n%s", config)
	}
	if !strings.Contains(config, "address = \""+containerdSocket+"\"") {
		t.Fatalf("containerd config lost the socket address:\n%s", config)
	}
}

func TestRequireRootOwned(t *testing.T) {
	if err := requireRootOwned(filepath.Join(t.TempDir(), "missing")); err != nil {
		t.Fatalf("a missing directory must pass: %v", err)
	}
	err := requireRootOwned(t.TempDir())
	if os.Geteuid() == 0 {
		if err != nil {
			t.Fatalf("a root-owned directory must pass: %v", err)
		}
		return
	}
	if err == nil || !strings.Contains(err.Error(), "upgrade_log.md") {
		t.Fatalf("requireRootOwned on a directory owned by uid %d = %v, want a pointer to the conversion steps", os.Geteuid(), err)
	}
}

func TestRoleFromUnitReadsInstalledRole(t *testing.T) {
	for _, role := range []string{"primary", "secondary"} {
		got, err := roleFromUnit(renderOpenDeployUnit(installOptions{role: role}))
		if err != nil {
			t.Fatalf("roleFromUnit(%s): %v", role, err)
		}
		if got != role {
			t.Fatalf("roleFromUnit(%s) = %q", role, got)
		}
	}
}

func TestRoleFromUnitRejectsUnexpectedUnits(t *testing.T) {
	_, err := roleFromUnit([]byte("[Service]\nExecStart=/usr/local/bin/opendeploy primary\n"))
	if err == nil || !strings.Contains(err.Error(), "unexpected ExecStart") {
		t.Fatalf("foreign ExecStart err = %v", err)
	}
	_, err = roleFromUnit([]byte("[Service]\nExecStart=/var/lib/opendeploy/bin/opendeploy dataplane\n"))
	if err == nil || !strings.Contains(err.Error(), "unexpected ExecStart") {
		t.Fatalf("non-role ExecStart err = %v", err)
	}
	_, err = roleFromUnit([]byte("[Service]\nUser=opendeploy\n"))
	if err == nil || !strings.Contains(err.Error(), "no ExecStart") {
		t.Fatalf("missing ExecStart err = %v", err)
	}
}

func TestParseUpgradeRejectsRoleArgument(t *testing.T) {
	_, err := parseUpgrade([]string{"secondary"})
	if err == nil || !strings.Contains(err.Error(), "takes no role") {
		t.Fatalf("parseUpgrade err = %v, want role rejection", err)
	}
}

func TestParseUpgradeVersion(t *testing.T) {
	version, err := parseUpgrade(nil)
	if err != nil || version != "" {
		t.Fatalf("parseUpgrade() = %q, %v", version, err)
	}
	version, err = parseUpgrade([]string{"--version", "v1.2.3"})
	if err != nil || version != "v1.2.3" {
		t.Fatalf("parseUpgrade(--version) = %q, %v", version, err)
	}
}

func TestUpgradedEnvIsStableAcrossUpgrades(t *testing.T) {
	opts := installOptions{role: "primary"}
	first := upgradedEnv([]byte("OPENDEPLOY_INITIAL_MASTER_PASSWORD_HASH=hash\nOPENDEPLOY_UNDERLAY_ADDRESS=10.0.0.1\nOPENDEPLOY_GITHUB_TOKEN='a b'\n\n"), opts)
	if strings.Contains(string(first), "OPENDEPLOY_INITIAL_") {
		t.Fatalf("initial values remain:\n%s", first)
	}
	second := upgradedEnv(first, opts)
	if !bytes.Equal(first, second) {
		t.Fatalf("second pass changed the env:\n%s\n---\n%s", first, second)
	}
}

func TestInstallBinaryReplacesExistingFile(t *testing.T) {
	dir := t.TempDir()
	src := filepath.Join(dir, "src")
	dst := filepath.Join(dir, "bin", "opendeploy")
	if err := os.WriteFile(src, []byte("new"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(filepath.Dir(dst), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(dst, []byte("old"), 0o755); err != nil {
		t.Fatal(err)
	}
	if fileBytesEqual(src, dst) {
		t.Fatal("src and dst compared equal before install")
	}
	if err := installBinary(src, dst, 0o755); err != nil {
		t.Fatalf("installBinary: %v", err)
	}
	if !fileBytesEqual(src, dst) {
		t.Fatal("dst was not replaced")
	}
	if pathExists(dst + ".tmp") {
		t.Fatal("temp file left behind")
	}
	st, err := os.Stat(dst)
	if err != nil {
		t.Fatal(err)
	}
	if st.Mode().Perm() != 0o755 {
		t.Fatalf("dst mode = %o, want 755", st.Mode().Perm())
	}
}
