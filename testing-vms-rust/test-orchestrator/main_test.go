package main

import (
	"bytes"
	"os"
	"path/filepath"
	"testing"
)

func TestEnsureTestCertsReusesCAForServerRenewal(t *testing.T) {
	if !cmdExists("openssl") {
		t.Skip("openssl is not installed")
	}

	dir := t.TempDir()
	c := &config{
		CertDir:          dir,
		CACert:           filepath.Join(dir, "ca.crt"),
		CAKey:            filepath.Join(dir, "ca.key"),
		ServerCert:       filepath.Join(dir, "server.crt"),
		ServerKey:        filepath.Join(dir, "server.key"),
		ServerBundle:     filepath.Join(dir, "server-bundle.pem"),
		WebHost:          "primary.opendeploy.test",
		RepoMirrorName:   "opendeploy-rust-repo-mirror",
		RepoRegistryHost: "opendeploy-rust-repo-mirror",
	}
	if err := c.ensureTestCerts(); err != nil {
		t.Fatal(err)
	}
	firstCA, err := os.ReadFile(c.CACert)
	if err != nil {
		t.Fatal(err)
	}

	if err := os.Remove(c.ServerCert); err != nil {
		t.Fatal(err)
	}
	if err := c.ensureTestCerts(); err != nil {
		t.Fatal(err)
	}
	secondCA, err := os.ReadFile(c.CACert)
	if err != nil {
		t.Fatal(err)
	}

	if !bytes.Equal(firstCA, secondCA) {
		t.Fatal("test CA changed while renewing the server certificate")
	}
	if !certSignedBy(c.ServerCert, c.CACert) {
		t.Fatal("renewed server certificate is not signed by the test CA")
	}
	for _, host := range tlsIngressHosts {
		cert, _, bundle, _, _ := c.tlsIngressCertPaths(host)
		if !certSignedBy(cert, c.CACert) || !certContainsDNS(cert, host) || !fileNonEmpty(bundle) {
			t.Fatalf("TLS ingress certificate is not valid for %s", host)
		}
	}
}

func TestBuildPassesInitialAndUpgradeReleasesSeparately(t *testing.T) {
	dir := t.TempDir()
	script := `set -eu
[[ $OPD_SELF_VERSION == 0.1.0 ]]
[[ $OPD_RELEASES == '0.1.1 0.1.2' ]]
[[ $OPD_BUILD_SESSION_CLIENT == true ]]
`
	if err := os.WriteFile(filepath.Join(dir, "build-linux.sh"), []byte(script), 0o600); err != nil {
		t.Fatal(err)
	}
	c := config{ScriptDir: dir, StateDir: dir, SelfVersion: "0.1.0", RepoMirrorReleases: "0.1.1 0.1.2"}
	if err := c.buildSelfOpenDeploy(); err != nil {
		t.Fatal(err)
	}
}
