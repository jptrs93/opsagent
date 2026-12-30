package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"runtime"
	"sort"
	"strings"
	"sync"
	"time"
)

const ipv4EgressListenerPort = 18080

const mockUpgradeVersion = "v1.0.0"

var mockAdditionalReleaseVersions = []string{"v1.0.1", "v1.0.2", "v1.0.3"}

var tlsIngressHosts = []string{
	"one.ingress.opendeploy.test",
	"two.ingress.opendeploy.test",
	"three.ingress.opendeploy.test",
	"web.ingress.opendeploy.test",
	"api.ingress.opendeploy.test",
	"stream.ingress.opendeploy.test",
	"streamh1.ingress.opendeploy.test",
	"ws.ingress.opendeploy.test",
	"rollover.ingress.opendeploy.test",
	"netpol.ingress.opendeploy.test",
	"listen.ingress.opendeploy.test",
}

type config struct {
	ScriptDir string
	RepoRoot  string
	Timings   []*timingEntry
	StepStack []*timingEntry
	Log       *runLogger

	StateDir        string
	MockArtifactDir string
	ResultsDir      string
	ReportDir       string
	E2EEnvFile      string
	RootPhraseFile  string
	CertDir         string
	CACert          string
	CAKey           string
	ServerCert      string
	ServerKey       string
	ServerBundle    string

	PrimaryName    string
	SecondaryName  string
	Secondary2Name string
	RepoMirrorName string
	NetworkName    string
	VMType         string
	WebHost        string
	WebBaseURL     string

	ReleaseRepo    string
	UpgradeVersion string
	SelfVersion    string
	BackupRestore  bool
	RemoteMode     string

	NodeCPUs         string
	NodeMemory       string
	NodeDisk         string
	RepoMirrorCPUs   string
	RepoMirrorMemory string
	RepoMirrorDisk   string

	RepoMirrorReleases             string
	RepoMirrorLatest               string
	RepoRegistryHost               string
	RepoRegistryPort               string
	PostgresImage                  string
	DeclarativePostgresSourceImage string
	DeclarativePostgresImage       string
	MinioImage                     string
	RepoMirrorOCI                  string
	NixBuildSourceImage            string
	NixBuildImage                  string
	NixBuildMemoryMB               string
	ContainerdVersion              string
	RuncVersion                    string

	Goarch   string
	LimaArch string

	RepoMirrorBin             string
	AcmeTestBin               string
	RepoMirrorRefresh         bool
	PrepareArtifacts          bool
	RepoProxyUnknown          string
	NixCacheMode              string
	LimaArm64URL              string
	LimaAmd64URL              string
	LimaArm64Image            string
	LimaAmd64Image            string
	PlaywrightDockerImage     string
	PlaywrightBaseURL         string
	PlaywrightBaseURLSet      bool
	PlaywrightHostPort        string
	PlaywrightSecondaryPorts  string
	PlaywrightFilteredPorts   string
	PlaywrightTLSIngressPort  string
	PlaywrightHTTPIngressPort string
	// PlaywrightListenIngressPort tunnels to worker-1:443 for the ingress
	// listen cases, which need a node whose 443 publish set they fully own.
	PlaywrightListenIngressPort string
	PlaywrightTunnelCmds        []*exec.Cmd

	OpenDeployGitHubToken string
}

type timingEntry struct {
	Name        string         `json:"name"`
	Description string         `json:"description,omitempty"`
	Seconds     float64        `json:"seconds"`
	Started     string         `json:"started"`
	Finished    string         `json:"finished"`
	Children    []*timingEntry `json:"children,omitempty"`
}

type runLogger struct {
	mu           sync.Mutex
	file         *os.File
	path         string
	finalPath    string
	currentStage string
}

var activeLogger *runLogger

func main() {
	if err := runMain(); err != nil {
		fmt.Fprintf(os.Stderr, "error: %v\n", err)
		os.Exit(1)
	}
}

func runMain() error {
	cmd := "run"
	if len(os.Args) > 1 {
		cmd = os.Args[1]
	}
	c, err := loadConfig()
	if err != nil {
		return err
	}
	switch cmd {
	case "run":
		return c.run()
	case "run-playwright":
		return c.runPlaywrightFlows()
	case "repo-mirror-up":
		return c.repoMirrorUp()
	case "repo-mirror-down":
		return c.repoMirrorDown()
	case "repo-mirror-status":
		return c.repoMirrorStatus()
	case "prepare-mock-artifacts":
		return c.prepareMockArtifacts()
	case "cleanup":
		return c.cleanup()
	case "backup-restore":
		return c.backupRestore()
	case "kernel-checks":
		return c.kernelChecks()
	case "post-checks":
		return c.postFlowChecks()
	case "help", "-h", "--help":
		fmt.Println("usage: test-orchestrator [run|run-playwright|kernel-checks|post-checks|repo-mirror-up|repo-mirror-down|repo-mirror-status|prepare-mock-artifacts|cleanup|backup-restore]")
		return nil
	default:
		return fmt.Errorf("unknown command %q", cmd)
	}
}

// The Rust primary validates an image on Docker Hub or ghcr.io alone. In mock
// mode the VMs resolve these names to the repo mirror, which answers for them
// from its own registry.
var publicRegistryHosts = []string{"registry-1.docker.io", "auth.docker.io", "ghcr.io"}

// publicImage is the name a case gives an image the mirror holds.
func (c *config) publicImage(registry, mirrored string) string {
	if !c.repoMirrorEnabled() {
		return mirrored
	}
	_, path, _ := strings.Cut(mirrored, "/")
	return registry + "/" + path
}

func loadConfig() (*config, error) {
	scriptDir, err := findScriptDir()
	if err != nil {
		return nil, err
	}
	repoRoot := filepath.Dir(scriptDir)
	c := &config{ScriptDir: scriptDir, RepoRoot: repoRoot}

	c.StateDir = env("OPD_VM_STATE_DIR", filepath.Join(scriptDir, ".tmp"))
	c.MockArtifactDir = env("OPD_MOCK_ARTIFACT_DIR", filepath.Join(scriptDir, ".mock-artifacts"))
	c.ResultsDir = env("OPD_VM_RESULTS_DIR", filepath.Join(scriptDir, "test-results"))
	c.ReportDir = env("OPD_VM_REPORT_DIR", filepath.Join(scriptDir, "playwright-report"))
	c.E2EEnvFile = env("OPD_VM_E2E_ENV_FILE", filepath.Join(c.StateDir, "e2e.env"))
	c.RootPhraseFile = filepath.Join(c.StateDir, "root-phrase")
	// Keep the trusted test CA separate from disposable per-run state.
	c.CertDir = env("OPD_VM_CERT_DIR", filepath.Join(scriptDir, ".test-ca"))
	c.CACert = filepath.Join(c.CertDir, "ca.crt")
	c.CAKey = filepath.Join(c.CertDir, "ca.key")
	c.ServerCert = filepath.Join(c.CertDir, "server.crt")
	c.ServerKey = filepath.Join(c.CertDir, "server.key")
	c.ServerBundle = filepath.Join(c.CertDir, "server-bundle.pem")

	c.PrimaryName = env("OPD_VM_PRIMARY", "opendeploy-rust-primary")
	c.SecondaryName = env("OPD_VM_SECONDARY", "opendeploy-rust-secondary")
	c.Secondary2Name = env("OPD_VM_SECONDARY_2", "opendeploy-rust-secondary-2")
	c.RepoMirrorName = env("OPD_VM_REPO_MIRROR", "opendeploy-rust-repo-mirror")
	c.NetworkName = env("OPD_VM_NETWORK", "user-v2")
	c.VMType = env("OPD_VM_TYPE", "vz")
	c.WebHost = env("OPD_WEB_HOST", "primary.opendeploy.test")
	c.WebBaseURL = env("OPD_BASE_URL", "https://"+c.WebHost)

	c.ReleaseRepo = env("RELEASE_REPO", "jptrs93/opsagent")
	initialVersion := strings.TrimSpace(os.Getenv("OPD_INSTALL_VERSION"))

	c.SelfVersion = env("OPD_SELF_VERSION", "v0.0.0")
	c.BackupRestore = envBool("OPD_BACKUP_RESTORE", false)
	c.RemoteMode = env("OPD_REMOTE", "mock")
	if env("OPD_MOCK_OPENDEPLOY_SOURCE", "local") != "local" {
		return nil, errors.New("this suite builds local Rust software releases")
	}
	if initialVersion != "" && initialVersion != c.SelfVersion {
		return nil, errors.New("use OPD_SELF_VERSION for the initial Rust release")
	}

	c.UpgradeVersion = env("OPD_UPGRADE_VERSION", mockUpgradeVersion)

	c.NodeCPUs = env("OPD_VM_NODE_CPUS", "4")
	c.NodeMemory = env("OPD_VM_NODE_MEMORY", "6GiB")
	c.NodeDisk = env("OPD_VM_NODE_DISK", "80GiB")
	c.RepoMirrorCPUs = env("OPD_VM_REPO_MIRROR_CPUS", "4")
	c.RepoMirrorMemory = env("OPD_VM_REPO_MIRROR_MEMORY", "6GiB")
	c.RepoMirrorDisk = env("OPD_VM_REPO_MIRROR_DISK", "80GiB")

	c.RepoMirrorReleases = env("OPD_REPO_MIRROR_RELEASES", strings.Join(append([]string{c.UpgradeVersion}, mockAdditionalReleaseVersions...), " "))
	c.RepoMirrorLatest = env("OPD_REPO_MIRROR_LATEST", c.UpgradeVersion)
	c.RepoRegistryHost = env("OPD_REPO_REGISTRY_HOST", c.RepoMirrorName)
	c.RepoRegistryPort = env("OPD_REPO_REGISTRY_PORT", "5000")
	if c.RemoteMode == "real" {
		c.PostgresImage = env("OPD_POSTGRES_IMAGE", "docker.io/library/postgres:18")
		c.DeclarativePostgresSourceImage = env("OPD_DECLARATIVE_POSTGRES_IMAGE", "ghcr.io/jptrs93/declarative-postgres-backrest:18.4_2.58.0_v13")
		c.DeclarativePostgresImage = c.DeclarativePostgresSourceImage
		c.MinioImage = env("OPD_MINIO_IMAGE", "docker.io/bitnamilegacy/minio:latest")
		c.NixBuildSourceImage = env("OPD_NIX_BUILD_IMAGE", "docker.io/nixos/nix:2.35.2")
		c.NixBuildImage = c.NixBuildSourceImage
	} else {
		c.PostgresImage = env("OPD_POSTGRES_IMAGE", c.RepoRegistryHost+":"+c.RepoRegistryPort+"/library/postgres:18")
		c.DeclarativePostgresSourceImage = env("OPD_DECLARATIVE_POSTGRES_IMAGE", "ghcr.io/jptrs93/declarative-postgres-backrest:18.4_2.58.0_v13")
		c.DeclarativePostgresImage = env("OPD_DECLARATIVE_POSTGRES_MIRROR_IMAGE", c.RepoRegistryHost+":"+c.RepoRegistryPort+"/jptrs93/declarative-postgres-backrest:18.4_2.58.0_v13")
		c.MinioImage = env("OPD_MINIO_IMAGE", c.RepoRegistryHost+":"+c.RepoRegistryPort+"/bitnamilegacy/minio:latest")
		c.NixBuildSourceImage = env("OPD_NIX_BUILD_IMAGE", "docker.io/nixos/nix:2.35.2")
		c.NixBuildImage = env("OPD_NIX_BUILD_MIRROR_IMAGE", c.RepoRegistryHost+":"+c.RepoRegistryPort+"/nixos/nix:2.35.2")
	}
	c.NixBuildMemoryMB = env("OPD_NIX_BUILD_MEMORY_MB", "2048")
	c.RepoMirrorOCI = env("OPD_REPO_MIRROR_OCI_IMAGES", "docker.io/library/postgres:18="+c.PostgresImage+" "+c.DeclarativePostgresSourceImage+"="+c.DeclarativePostgresImage+" docker.io/bitnamilegacy/minio:latest="+c.MinioImage+" "+c.NixBuildSourceImage+"="+c.NixBuildImage)
	c.ContainerdVersion = env("CONTAINERD_VERSION", "2.3.7")
	c.RuncVersion = env("RUNC_VERSION", "1.5.3")

	switch runtime.GOARCH {
	case "arm64":
		c.Goarch = "arm64"
		c.LimaArch = "aarch64"
	case "amd64":
		c.Goarch = "amd64"
		c.LimaArch = "x86_64"
	default:
		return nil, fmt.Errorf("unsupported host architecture: %s", runtime.GOARCH)
	}

	c.RepoMirrorBin = filepath.Join(c.StateDir, "repo-mirror-linux-"+c.Goarch)
	c.AcmeTestBin = filepath.Join(c.StateDir, "acmetestd-linux-"+c.Goarch)
	c.RepoMirrorRefresh = envBool("OPD_REPO_MIRROR_REFRESH", false)
	c.PrepareArtifacts = envBool("OPD_PREPARE_MOCK_ARTIFACTS", false)
	c.RepoProxyUnknown = env("OPD_REPO_MIRROR_PROXY_UNKNOWN", "nixpkgs")
	c.NixCacheMode = env("OPD_NIX_CACHE_MODE", "proxy-cache")
	c.LimaArm64URL = env("OPD_LIMA_IMAGE_ARM64_URL", "https://cloud-images.ubuntu.com/releases/24.04/release/ubuntu-24.04-server-cloudimg-arm64.img")
	c.LimaAmd64URL = env("OPD_LIMA_IMAGE_AMD64_URL", "https://cloud-images.ubuntu.com/releases/24.04/release/ubuntu-24.04-server-cloudimg-amd64.img")
	c.LimaArm64Image = env("OPD_LIMA_IMAGE_ARM64", filepath.Join(c.MockArtifactDir, "lima", "ubuntu-24.04-server-cloudimg-arm64.img"))
	c.LimaAmd64Image = env("OPD_LIMA_IMAGE_AMD64", filepath.Join(c.MockArtifactDir, "lima", "ubuntu-24.04-server-cloudimg-amd64.img"))
	c.PlaywrightDockerImage = env("OPD_PLAYWRIGHT_DOCKER_IMAGE", "mcr.microsoft.com/playwright:v1.57.0-noble")
	c.PlaywrightHostPort = env("OPD_PLAYWRIGHT_HOST_PORT", "8443")
	// 18184 publishes a network-policy workload in a non-global space, so the
	// suite can check that externally DNATed traffic still reaches it.
	c.PlaywrightSecondaryPorts = env("OPD_PLAYWRIGHT_SECONDARY_PORTS", "18181 18182 18184")
	// Ports whose DNAT rules carry a source allow list. Tunneled via the
	// primary VM so probes reach the secondary over the Lima network and
	// traverse its prerouting chain with the primary's source address; the
	// direct secondary tunnel dials locally and would bypass the filter
	// through the unconditional output-chain rule.
	c.PlaywrightFilteredPorts = env("OPD_PLAYWRIGHT_FILTERED_PORTS", "18183")
	c.PlaywrightTLSIngressPort = env("OPD_PLAYWRIGHT_TLS_INGRESS_PORT", "18443")
	// Not 18080: the ipv4 egress listener binds that port inside worker-2 and
	// Lima auto-forwards guest listeners to the same host port.
	c.PlaywrightHTTPIngressPort = env("OPD_PLAYWRIGHT_HTTP_INGRESS_PORT", "18980")
	c.PlaywrightListenIngressPort = env("OPD_PLAYWRIGHT_LISTEN_INGRESS_PORT", "18444")
	c.PlaywrightBaseURLSet = os.Getenv("OPD_PLAYWRIGHT_BASE_URL") != ""
	c.PlaywrightBaseURL = env("OPD_PLAYWRIGHT_BASE_URL", c.WebBaseURL)
	c.OpenDeployGitHubToken = os.Getenv("OPENDEPLOY_GITHUB_TOKEN")

	if !wordListContains(c.RepoMirrorReleases, c.UpgradeVersion) {
		c.RepoMirrorReleases = strings.TrimSpace(c.RepoMirrorReleases + " " + c.UpgradeVersion)
	}
	return c, nil
}

func findScriptDir() (string, error) {
	wd, err := os.Getwd()
	if err != nil {
		return "", err
	}
	for dir := wd; ; dir = filepath.Dir(dir) {
		if filepath.Base(dir) == "testing-vms-rust" {
			return dir, nil
		}
		if _, err := os.Stat(filepath.Join(dir, "testing-vms-rust", "e2e")); err == nil {
			return filepath.Join(dir, "testing-vms-rust"), nil
		}
		parent := filepath.Dir(dir)
		if parent == dir {
			break
		}
	}
	return "", fmt.Errorf("could not locate testing-vms-rust directory from %s", wd)
}

func (c *config) run() error {
	totalStart := time.Now()
	if err := c.requireHostTools(); err != nil {
		return err
	}
	for _, dir := range []string{c.StateDir, c.ResultsDir, c.ReportDir} {
		if err := os.MkdirAll(dir, 0o755); err != nil {
			return err
		}
	}
	if err := c.initRunLog(); err != nil {
		return err
	}
	defer c.closeRunLog()
	defer c.writeTimings()
	if envBool("RESET", true) {
		if err := c.step("reset", "deleting cluster VMs and old run state", func() error {
			c.deleteClusterVMs()
			c.resetClusterState()
			if err := removeDirContentsExcept(c.ResultsDir, "run.log"); err != nil {
				return err
			}
			_ = os.RemoveAll(c.ReportDir)
			if err := os.MkdirAll(c.ReportDir, 0o755); err != nil {
				return err
			}
			matches, _ := filepath.Glob(filepath.Join(c.ScriptDir, "bootstrap-*-chromium"))
			for _, m := range matches {
				_ = os.RemoveAll(m)
			}
			_ = os.Remove(filepath.Join(c.ScriptDir, ".last-run.json"))
			return nil
		}); err != nil {
			return err
		}
	}
	steps := []struct {
		name        string
		description string
		fn          func() error
	}{
		{"build", "preparing OpenDeploy test binaries", c.buildSelfOpenDeploy},
		{"certificates", "creating or reusing test CA and server certificate", c.ensureTestCerts},
		{"repo mirror", "verifying mock repository services", c.verifyRepoMirrorForRun},
		{"vms", "starting primary and secondary Lima VMs", c.startAllVMs},
		{"hosts", "syncing VM /etc/hosts entries", c.syncHostsAll},
		{"ca", "installing test CA into cluster VMs", c.installTestCAAll},
		{"acme", "starting the ACME test CA on the repo mirror", c.startAcmeTestCA},
		{"cluster", "installing the primary and staging the workers", c.installCluster},
		{"cli upgrade", "rejecting a mismatched download without restarting the worker", c.verifyUpgradeNoop},
		{"IPv4 egress listener", "starting receiver on the second worker", c.startIPv4EgressListener},
		{"archive seed", "past-day node samples on the primary, sealed by the worker sync", c.seedPrimaryNodeMetrics},
	}
	for _, step := range steps {
		if err := c.step(step.name, step.description, step.fn); err != nil {
			return err
		}
	}
	if err := c.runPlaywrightFlows(); err != nil {
		logf("VM e2e run failed; results copied to %s", c.ResultsDir)
		return err
	}
	if err := c.postFlowChecks(); err != nil {
		return err
	}
	if c.BackupRestore {
		if err := c.step("backup restore", "restoring primary from replicated backup", c.backupRestore); err != nil {
			return err
		}
	}
	c.recordTiming("total", "", totalStart, time.Now())
	c.Log.finishLine(0, "total", "total", totalStart, time.Now())
	logf("VM e2e run complete")
	return nil
}

// postFlowChecks runs the assertions that read the machines after the flows.
// They need only what the flows left in the results dir and on the cluster,
// so the post-checks subcommand reruns them on a live cluster.
func (c *config) postFlowChecks() error {
	// A worker installs the runtime once it is accepted with containers, so
	// its pin and its containerd pid are read after the flows.
	if err := c.expectPinnedRuntime(c.Secondary2Name); err != nil {
		return err
	}
	for _, check := range []func() error{c.kernelChecks, c.volumeOwnerChecks, c.nodeProfileChecks, c.containerResourceChecks, c.archiveChecks, c.softwareReleaseChecks} {
		if err := check(); err != nil {
			return err
		}
	}
	return c.step("upgrade restart", "restart a worker on the desired paired release", c.verifyUpgradeRestart)
}

func (c *config) timeStep(name string, fn func() error) error {
	return c.step(name, "", fn)
}

func (c *config) step(name, description string, fn func() error) error {
	return c.withStep(name, description, fn)
}

func (c *config) substep(name, description string, fn func() error) error {
	return c.withStep(name, description, fn)
}

func (c *config) withStep(name, description string, fn func() error) error {
	start := time.Now()
	level := len(c.StepStack)
	path := c.stepPath(name)
	if c.Log != nil {
		c.Log.startLine(level, path, name, description)
	}
	entry := c.beginTiming(name, description, start)
	err := fn()
	finish := time.Now()
	c.finishTiming(entry, start, finish)
	if err != nil {
		if c.Log != nil {
			c.Log.failedLine(level, path, name, start, finish)
		}
		return err
	}
	if c.Log != nil {
		c.Log.finishLine(level, path, name, start, finish)
	}
	return nil
}

func (c *config) stepPath(name string) string {
	parts := make([]string, 0, len(c.StepStack)+1)
	for _, entry := range c.StepStack {
		parts = append(parts, stepKey(entry.Name))
	}
	parts = append(parts, stepKey(name))
	return strings.Join(parts, ".")
}

func (c *config) recordTiming(name, description string, start, finish time.Time) {
	entry := &timingEntry{
		Name:        name,
		Description: description,
		Seconds:     finish.Sub(start).Seconds(),
		Started:     start.Format(time.RFC3339),
		Finished:    finish.Format(time.RFC3339),
	}
	if len(c.StepStack) == 0 {
		c.Timings = append(c.Timings, entry)
		return
	}
	parent := c.StepStack[len(c.StepStack)-1]
	parent.Children = append(parent.Children, entry)
}

func (c *config) initRunLog() error {
	if err := os.MkdirAll(c.StateDir, 0o755); err != nil {
		return err
	}
	if err := os.MkdirAll(c.ResultsDir, 0o755); err != nil {
		return err
	}
	path := filepath.Join(c.StateDir, "run.log")
	finalPath := filepath.Join(c.ResultsDir, "run.log")
	file, err := os.OpenFile(path, os.O_CREATE|os.O_WRONLY|os.O_TRUNC, 0o644)
	if err != nil {
		return err
	}
	c.Log = &runLogger{file: file, path: path, finalPath: finalPath}
	activeLogger = c.Log
	return nil
}

func (c *config) closeRunLog() {
	if c.Log != nil {
		_ = c.Log.file.Close()
		_ = copyFile(c.Log.path, c.Log.finalPath)
	}
	if activeLogger == c.Log {
		activeLogger = nil
	}
}

func (l *runLogger) startLine(level int, path, name, description string) {
	l.printStageFor(name, level)
	line := fmt.Sprintf("%sstep=%s starting", stepIndent(level), path)
	if description != "" {
		line += " - " + description
	}
	fmt.Println(line)
	l.detail("%s", strings.TrimLeft(line, " "))
}

func (l *runLogger) finishLine(level int, path, name string, start, finish time.Time) {
	l.printStageFor(name, level)
	line := fmt.Sprintf("%sstep=%s finished - took: %s", stepIndent(level), path, formatDuration(finish.Sub(start)))
	fmt.Println(line)
	l.detail("%s", strings.TrimLeft(line, " "))
}

func (l *runLogger) failedLine(level int, path, name string, start, finish time.Time) {
	l.printStageFor(name, level)
	line := fmt.Sprintf("%sstep=%s failed - took: %s", stepIndent(level), path, formatDuration(finish.Sub(start)))
	fmt.Println(line)
	l.detail("%s", strings.TrimLeft(line, " "))
}

func (l *runLogger) printStageFor(name string, level int) {
	if level != 0 {
		return
	}
	stage := stageForStep(name)
	if stage == l.currentStage {
		return
	}
	l.currentStage = stage
	fmt.Printf("stage=%s\n", stage)
	l.detail("stage=%s", stage)
}

func stageForStep(name string) string {
	switch name {
	case "flows":
		return "RunningTests"
	case "backup restore":
		return "BackupRestore"
	case "total":
		return "Summary"
	default:
		return "Preperation"
	}
}

func stepIndent(level int) string {
	return strings.Repeat("  ", level+1)
}

func stepKey(name string) string {
	fields := strings.Fields(strings.ToLower(name))
	return strings.Join(fields, "-")
}

func (l *runLogger) detail(format string, args ...any) {
	if l == nil || l.file == nil {
		return
	}
	l.mu.Lock()
	defer l.mu.Unlock()
	fmt.Fprintf(l.file, "%s ", time.Now().Format(time.RFC3339))
	fmt.Fprintf(l.file, format, args...)
	fmt.Fprintln(l.file)
}

type lockedLogWriter struct {
	logger *runLogger
}

func (w lockedLogWriter) Write(p []byte) (int, error) {
	if w.logger == nil || w.logger.file == nil {
		return len(p), nil
	}
	w.logger.mu.Lock()
	defer w.logger.mu.Unlock()
	return w.logger.file.Write(p)
}

func (l *runLogger) writer() io.Writer {
	return lockedLogWriter{logger: l}
}

func (l *runLogger) commandFailed(err error, tail string) {
	if l == nil {
		return
	}
	fmt.Printf("  command failed: %v\n", err)
	fmt.Printf("  full log: %s\n", l.path)
	if tail = strings.TrimSpace(tail); tail != "" {
		fmt.Println("  last command output:")
		for _, line := range strings.Split(tail, "\n") {
			fmt.Printf("    %s\n", line)
		}
	}
}

func formatDuration(d time.Duration) string {
	return d.Round(time.Second).String()
}

func (c *config) pushTiming(entry *timingEntry) {
	c.StepStack = append(c.StepStack, entry)
}

func (c *config) popTiming() {
	c.StepStack = c.StepStack[:len(c.StepStack)-1]
}

func (c *config) beginTiming(name, description string, start time.Time) *timingEntry {
	entry := &timingEntry{
		Name:        name,
		Description: description,
		Started:     start.Format(time.RFC3339),
	}
	if len(c.StepStack) == 0 {
		c.Timings = append(c.Timings, entry)
	} else {
		parent := c.StepStack[len(c.StepStack)-1]
		parent.Children = append(parent.Children, entry)
	}
	c.pushTiming(entry)
	return entry
}

func (c *config) finishTiming(entry *timingEntry, start, finish time.Time) {
	entry.Seconds = finish.Sub(start).Seconds()
	entry.Finished = finish.Format(time.RFC3339)
	c.popTiming()
}

func removeDirContentsExcept(dir, keepBase string) error {
	entries, err := os.ReadDir(dir)
	if err != nil {
		if os.IsNotExist(err) {
			return nil
		}
		return err
	}
	for _, entry := range entries {
		if entry.Name() == keepBase {
			continue
		}
		if err := os.RemoveAll(filepath.Join(dir, entry.Name())); err != nil {
			return err
		}
	}
	return nil
}

func copyFile(src, dst string) error {
	in, err := os.Open(src)
	if err != nil {
		return err
	}
	defer in.Close()
	if mkdirErr := os.MkdirAll(filepath.Dir(dst), 0o755); mkdirErr != nil {
		return mkdirErr
	}
	out, err := os.OpenFile(dst, os.O_CREATE|os.O_WRONLY|os.O_TRUNC, 0o644)
	if err != nil {
		return err
	}
	defer out.Close()
	_, err = io.Copy(out, in)
	return err
}

func (c *config) writeTimings() {
	if len(c.Timings) == 0 {
		return
	}
	data, err := json.MarshalIndent(c.Timings, "", "  ")
	if err != nil {
		logf("Could not marshal timings: %v", err)
		return
	}
	path := filepath.Join(c.ResultsDir, "timings.json")
	if err := os.WriteFile(path, append(data, '\n'), 0o644); err != nil {
		logf("Could not write timings to %s: %v", path, err)
		return
	}
	logf("Timing summary:")
	for _, timing := range c.Timings {
		logf("  %s: %s", timing.Name, time.Duration(timing.Seconds*float64(time.Second)).Round(time.Second))
	}
}

func (c *config) resetClusterState() {
	paths := []string{c.E2EEnvFile, c.RootPhraseFile}
	for _, name := range c.clusterVMNames() {
		paths = append(paths, filepath.Join(c.StateDir, "lima-"+name+".yaml"))
	}
	for _, path := range paths {
		_ = os.Remove(path)
	}
}

func (c *config) cleanup() error {
	if err := c.requireHostTools(); err != nil {
		return err
	}
	c.deleteClusterVMs()
	c.resetClusterState()
	logf("Deleted cluster VM harness instances; repo mirror and shared cert state were left intact")
	return nil
}

func (c *config) requireHostTools() error {
	for _, tool := range []string{"limactl", "curl", "openssl", "go", "pnpm", "docker"} {
		if err := requireCmd(tool); err != nil {
			return err
		}
	}
	if c.RemoteMode != "mock" && c.RemoteMode != "real" {
		return errors.New("OPD_REMOTE must be mock or real")
	}
	if c.PrepareArtifacts {
		for _, tool := range []string{"git", "shasum"} {
			if err := requireCmd(tool); err != nil {
				return err
			}
		}
		if !cmdExists("skopeo") && !cmdExists("docker") {
			return errors.New("skopeo or docker is required to prepare mock OCI artifacts")
		}
	}
	return nil
}

func (c *config) repoMirrorEnabled() bool { return c.RemoteMode != "real" }

func (c *config) clusterVMNames() []string {
	return []string{c.PrimaryName, c.SecondaryName, c.Secondary2Name}
}

func (c *config) allVMNames() []string {
	return []string{c.PrimaryName, c.SecondaryName, c.Secondary2Name, c.RepoMirrorName}
}

func (c *config) syncTargetVMNames() []string {
	if c.repoMirrorEnabled() {
		return []string{c.PrimaryName, c.SecondaryName, c.Secondary2Name, c.RepoMirrorName}
	}
	return c.clusterVMNames()
}

func (c *config) mockArtifactOCIArchive(image string) string {
	safe := strings.NewReplacer("/", "_", ":", "_").Replace(image)
	return filepath.Join(c.MockArtifactDir, "oci", safe+".tar")
}

func (c *config) ensureMockArtifacts() error {
	if !c.repoMirrorEnabled() {
		return nil
	}
	if c.PrepareArtifacts {
		logf("Refreshing mock artifact cache")
		if err := c.prepareMockArtifacts(); err != nil {
			return err
		}
	}
	missing := c.missingMockArtifacts()
	if len(missing) > 0 && !c.PrepareArtifacts {
		logf("Mock artifact cache is missing %d required file(s); preparing now", len(missing))
		if err := c.prepareMockArtifacts(); err != nil {
			return err
		}
		missing = c.missingMockArtifacts()
	}
	if len(missing) > 0 {
		for _, path := range missing {
			fmt.Fprintf(os.Stderr, "missing mock artifact after preparation: %s\n", path)
		}
		return errors.New("mock artifacts are incomplete after preparation")
	}
	return nil
}

func (c *config) missingMockArtifacts() []string {
	var missing []string
	if !isDir(c.MockArtifactDir) {
		missing = append(missing, c.MockArtifactDir)
	}
	for _, arch := range []string{"amd64", "arm64"} {
		paths := []string{
			filepath.Join(c.MockArtifactDir, "releases", "containerd", "containerd", "v"+c.ContainerdVersion, fmt.Sprintf("containerd-%s-linux-%s.tar.gz", c.ContainerdVersion, arch)),
			filepath.Join(c.MockArtifactDir, "releases", "opencontainers", "runc", "v"+c.RuncVersion, "runc."+arch),
		}
		for _, path := range paths {
			if !fileNonEmpty(path) {
				missing = append(missing, path)
			}
		}
	}
	for _, spec := range words(c.RepoMirrorOCI) {
		src := strings.SplitN(spec, "=", 2)[0]
		archive := c.mockArtifactOCIArchive(src)
		if !fileNonEmpty(archive) {
			missing = append(missing, archive)
		}
	}
	for _, path := range []string{c.LimaArm64Image, c.LimaAmd64Image} {
		if !fileNonEmpty(path) {
			missing = append(missing, path)
		}
	}
	return missing
}

func (c *config) prepareMockArtifacts() error {
	for _, tool := range []string{"curl", "git", "shasum"} {
		if err := requireCmd(tool); err != nil {
			return err
		}
	}
	if !cmdExists("skopeo") && !cmdExists("docker") {
		return errors.New("skopeo or docker is required to prepare mock OCI artifacts")
	}
	if err := os.MkdirAll(c.MockArtifactDir, 0o755); err != nil {
		return err
	}
	if err := c.mirrorGitRepo("jptrs93/opsagent", "https://github.com/jptrs93/opsagent.git"); err != nil {
		return err
	}
	if err := c.mirrorGitRepo("jptrs93/jnotes", "https://github.com/jptrs93/jnotes.git"); err != nil {
		return err
	}
	latestDir := filepath.Join(c.MockArtifactDir, "releases", filepath.FromSlash(c.ReleaseRepo))
	if err := os.MkdirAll(latestDir, 0o755); err != nil {
		return err
	}
	if err := os.WriteFile(filepath.Join(latestDir, "latest"), []byte(c.RepoMirrorLatest+"\n"), 0o644); err != nil {
		return err
	}
	if err := c.prepareRuntime(); err != nil {
		return err
	}
	if err := c.prepareOCI(); err != nil {
		return err
	}
	if err := downloadFile(c.LimaArm64URL, c.LimaArm64Image); err != nil {
		return err
	}
	if err := downloadFile(c.LimaAmd64URL, c.LimaAmd64Image); err != nil {
		return err
	}
	logf("Mock artifacts ready in %s", c.MockArtifactDir)
	return nil
}

func (c *config) mirrorGitRepo(ownerRepo, url string) error {
	dst := filepath.Join(c.MockArtifactDir, "git", filepath.FromSlash(ownerRepo)+".git")
	if err := os.MkdirAll(filepath.Dir(dst), 0o755); err != nil {
		return err
	}
	if isDir(dst) {
		logf("Refreshing git mirror %s", ownerRepo)
		if err := runDir(dst, "git", "remote", "update", "--prune"); err != nil {
			return err
		}
	} else {
		logf("Cloning git mirror %s", ownerRepo)
		if err := run("git", "clone", "--mirror", url, dst); err != nil {
			return err
		}
	}
	return runDir(dst, "git", "update-server-info")
}

func (c *config) prepareRuntime() error {
	for _, arch := range []string{"amd64", "arm64"} {
		if err := downloadFile(
			fmt.Sprintf("https://github.com/containerd/containerd/releases/download/v%s/containerd-%s-linux-%s.tar.gz", c.ContainerdVersion, c.ContainerdVersion, arch),
			filepath.Join(c.MockArtifactDir, "releases", "containerd", "containerd", "v"+c.ContainerdVersion, fmt.Sprintf("containerd-%s-linux-%s.tar.gz", c.ContainerdVersion, arch)),
		); err != nil {
			return err
		}
		if err := downloadFile(
			fmt.Sprintf("https://github.com/opencontainers/runc/releases/download/v%s/runc.%s", c.RuncVersion, arch),
			filepath.Join(c.MockArtifactDir, "releases", "opencontainers", "runc", "v"+c.RuncVersion, "runc."+arch),
		); err != nil {
			return err
		}
	}
	return nil
}

func (c *config) prepareOCI() error {
	for _, spec := range words(c.RepoMirrorOCI) {
		src := strings.SplitN(spec, "=", 2)[0]
		archive := c.mockArtifactOCIArchive(src)
		if fileNonEmpty(archive) {
			continue
		}
		if err := os.MkdirAll(filepath.Dir(archive), 0o755); err != nil {
			return err
		}
		if cmdExists("skopeo") {
			logf("Saving OCI image %s with skopeo", src)
			if err := run("skopeo", "copy", "--all", "docker://"+src, "oci-archive:"+archive+":"+src); err != nil {
				return err
			}
		} else {
			logf("Saving OCI image %s with containerized skopeo", src)
			if err := run("docker", "run", "--rm", "-v", filepath.Dir(archive)+":/out", "quay.io/skopeo/stable:v1.20.0",
				"copy", "--all", "docker://"+src, "oci-archive:/out/"+filepath.Base(archive)+":"+src); err != nil {
				return err
			}
		}
	}
	return nil
}

func (c *config) vmExists(name string) bool {
	out, err := output("limactl", "list", "--json")
	if err != nil || strings.TrimSpace(out) == "" {
		return false
	}
	var arr []map[string]any
	_ = json.Unmarshal([]byte(out), &arr)
	if len(arr) == 0 {
		for _, line := range strings.Split(out, "\n") {
			line = strings.TrimSpace(line)
			if line == "" {
				continue
			}
			var item map[string]any
			if json.Unmarshal([]byte(line), &item) == nil {
				arr = append(arr, item)
			}
		}
	}
	for _, item := range arr {
		if item["name"] == name {
			return true
		}
	}
	return false
}

func (c *config) writeLimaYAML(name, role, cpus, memory, disk, yamlPath string) error {
	packages := map[string]string{
		"node":        "sudo ca-certificates curl git openssl python3 tcpdump conntrack nftables wireguard-tools",
		"repo-mirror": "sudo ca-certificates curl git openssl tar gzip docker-registry skopeo",
	}[role]
	if packages == "" {
		return fmt.Errorf("unknown Lima VM role: %s", role)
	}
	if role == "node" && c.Goarch == "arm64" {
		packages += " qemu-user-static binfmt-support"
	}
	armURL, amdURL := c.LimaArm64URL, c.LimaAmd64URL
	if c.repoMirrorEnabled() {
		armURL, amdURL = c.LimaArm64Image, c.LimaAmd64Image
	}
	text := fmt.Sprintf(`vmType: %q
os: "Linux"
arch: %q
images:
- location: %q
  arch: "aarch64"
- location: %q
  arch: "x86_64"
cpus: %s
memory: %q
disk: %q
mounts: []
containerd:
  system: false
  user: false
networks:
- lima: %q
provision:
- mode: system
  script: |
    #!/usr/bin/env bash
    set -euxo pipefail
    export DEBIAN_FRONTEND=noninteractive
    mkdir -p /var/lib/opendeploy-vm-harness
    if [[ ! -f /var/lib/opendeploy-vm-harness/provisioned-%s ]]; then
      provision_start=$(date +%%s)
      apt_update_start=$(date +%%s)
      # Retried: ports.ubuntu.com intermittently serves an index whose size
      # disagrees with the Release file mid mirror-sync, and apt exits
      # non-zero. Under set -e that aborts provisioning, the node comes up
      # without its packages, and the run only discovers it many minutes
      # later when the first step that needs one of them fails.
      for apt_attempt in 1 2 3; do
        if apt-get update; then break; fi
        echo "opendeploy-vm-harness apt-get update attempt $apt_attempt failed; retrying"
        sleep 5
      done
      apt_update_end=$(date +%%s)
      echo "opendeploy-vm-harness apt-get update (%s) took: $((apt_update_end - apt_update_start))s"
      apt_install_start=$(date +%%s)
      apt-get install -y --no-install-recommends %s
      apt_install_end=$(date +%%s)
      echo "opendeploy-vm-harness package install (%s) took: $((apt_install_end - apt_install_start))s"
      touch /var/lib/opendeploy-vm-harness/provisioned-%s
      provision_end=$(date +%%s)
      echo "opendeploy-vm-harness provisioning (%s) took: $((provision_end - provision_start))s"
    fi
`, c.VMType, c.LimaArch, armURL, amdURL, cpus, memory, disk, c.NetworkName, role, role, packages, packages, role, role)
	if err := os.MkdirAll(filepath.Dir(yamlPath), 0o755); err != nil {
		return err
	}
	return os.WriteFile(yamlPath, []byte(text), 0o644)
}

func (c *config) startVM(name, role string) error {
	cpus, memory, disk := c.NodeCPUs, c.NodeMemory, c.NodeDisk
	switch role {
	case "node":
	case "repo-mirror":
		cpus, memory, disk = c.RepoMirrorCPUs, c.RepoMirrorMemory, c.RepoMirrorDisk
	default:
		return fmt.Errorf("unknown VM role: %s", role)
	}
	if c.vmExists(name) {
		logf("Starting existing Lima VM %s", name)
		return run("limactl", "start", "--tty=false", "--timeout=30m", name)
	}
	yamlPath := filepath.Join(c.StateDir, "lima-"+name+".yaml")
	if err := c.writeLimaYAML(name, role, cpus, memory, disk, yamlPath); err != nil {
		return err
	}
	logf("Creating Lima VM %s (%s)", name, role)
	if err := run("limactl", "start", "--tty=false", "--timeout=30m", "--name="+name, yamlPath); err != nil {
		return err
	}
	return c.verifyProvisioned(name, role)
}

// verifyProvisioned fails fast on a half-provisioned VM. Lima reports a failed
// per-boot provision script as a warning and still exits 0, so limactl start
// succeeding says nothing about the node having the toolchain. Without this the
// run continues for ten-plus minutes and then reports an empty "preparation
// failed" against whichever deployment is scheduled there first.
func (c *config) verifyProvisioned(name, role string) error {
	if err := c.vmQuietRun(name, "test", "-f", "/var/lib/opendeploy-vm-harness/provisioned-"+role); err != nil {
		return fmt.Errorf("%s: provisioning did not complete (no provisioned-%s marker); see /var/log/cloud-init-output.log in the VM: %w", name, role, err)
	}
	return nil
}

func (c *config) startAllVMs() error {
	if err := os.MkdirAll(c.StateDir, 0o755); err != nil {
		return err
	}
	vms := make([]struct{ name, role string }, 0, len(c.clusterVMNames()))
	for _, name := range c.clusterVMNames() {
		vms = append(vms, struct{ name, role string }{name, "node"})
	}
	type vmStartResult struct {
		name   string
		start  time.Time
		finish time.Time
		err    error
	}
	results := make(chan vmStartResult, len(vms))
	for _, vm := range vms {
		go func() {
			start := time.Now()
			if c.Log != nil {
				c.Log.startLine(1, "vms."+stepKey(vm.name), vm.name, "start Lima VM")
			}
			err := c.startVM(vm.name, vm.role)
			finish := time.Now()
			if c.Log != nil {
				if err != nil {
					c.Log.failedLine(1, "vms."+stepKey(vm.name), vm.name, start, finish)
				} else {
					c.Log.finishLine(1, "vms."+stepKey(vm.name), vm.name, start, finish)
				}
			}
			results <- vmStartResult{name: vm.name, start: start, finish: finish, err: err}
		}()
	}
	resultByName := map[string]vmStartResult{}
	var firstErr error
	for range vms {
		result := <-results
		resultByName[result.name] = result
		if result.err != nil && firstErr == nil {
			firstErr = result.err
		}
	}
	for _, vm := range vms {
		result := resultByName[vm.name]
		c.recordTiming(result.name, "start Lima VM", result.start, result.finish)
	}
	if firstErr != nil {
		return firstErr
	}
	return nil
}

func (c *config) deleteVM(name string) {
	logf("Deleting Lima VM %s", name)
	_ = quietRun("limactl", "delete", "--force", name)
}

func (c *config) deleteClusterVMs() {
	for _, name := range append(c.clusterVMNames(), "opendeploy-install-primary", "opendeploy-install-secondary", "opendeploy-e2e-runner") {
		c.deleteVM(name)
	}
}

func (c *config) deleteAllVMs() {
	for _, name := range append(c.allVMNames(), "opendeploy-install-primary", "opendeploy-install-secondary", "opendeploy-e2e-runner") {
		c.deleteVM(name)
	}
}

func (c *config) syncHostsAll() error {
	names := c.syncTargetVMNames()
	for _, vm := range c.clusterVMNames() {
		if err := c.substep(vm, "sync /etc/hosts", func() error { return c.syncHostsForVM(vm, names) }); err != nil {
			return err
		}
	}
	return nil
}

func (c *config) syncHostsForVM(vm string, names []string) error {
	logf("Syncing /etc/hosts in %s", vm)
	script := `set -euo pipefail
names=("$@")
tmp=$(mktemp)
host_line() {
  local target=$1
  shift
  local ip
  ip=$(getent hosts "lima-${target}.internal" 2>/dev/null | awk '{print $1; exit}' || true)
  if [[ -n "$ip" ]]; then
    printf '%s' "$ip"
    local alias
    for alias in "$@"; do
      [[ -n "$alias" ]] && printf ' %s' "$alias"
    done
    printf '\n'
  fi
}
{
  echo "# opendeploy-vm-hosts-begin"
  for name in "${names[@]}"; do
    host_line "$name" "$name" "lima-${name}.internal"
  done
  host_line "$OPD_PRIMARY_NAME" "$OPD_WEB_HOST"
  if [[ "$OPD_REPO_MIRROR_ENABLED" == "true" && "$OPD_THIS_VM" != "$OPD_REPO_MIRROR_NAME" ]]; then
    host_line "$OPD_REPO_MIRROR_NAME" github.com api.github.com cache.nixos.org "$OPD_REPO_REGISTRY_HOST" $OPD_PUBLIC_REGISTRY_HOSTS
  fi
  echo "# opendeploy-vm-hosts-end"
} > "$tmp.block"
awk '
  $0 == "# opendeploy-vm-hosts-begin" {skip=1; next}
  $0 == "# opendeploy-vm-hosts-end" {skip=0; next}
  skip != 1 {print}
' /etc/hosts > "$tmp"
cat "$tmp.block" >> "$tmp"
install -m 0644 "$tmp" /etc/hosts
rm -f "$tmp" "$tmp.block"
`
	args := []string{"shell", "--tty=false", vm, "sudo", "env",
		"OPD_WEB_HOST=" + c.WebHost,
		"OPD_PRIMARY_NAME=" + c.PrimaryName,
		"OPD_PUBLIC_REGISTRY_HOSTS=" + strings.Join(publicRegistryHosts, " "),
		"OPD_THIS_VM=" + vm,
		"OPD_REPO_MIRROR_ENABLED=" + fmt.Sprint(c.repoMirrorEnabled()),
		"OPD_REPO_MIRROR_NAME=" + c.RepoMirrorName,
		"OPD_REPO_REGISTRY_HOST=" + c.RepoRegistryHost,
		"bash", "-s", "--"}
	args = append(args, names...)
	return runStdin(script, append([]string{"limactl"}, args...)...)
}

func (c *config) waitForSystemd(name string) error {
	var state string
	for i := 0; i < 60; i++ {
		state, _ = c.vmOutput(name, "systemctl", "is-system-running")
		state = strings.TrimSpace(state)
		if state == "running" || state == "degraded" {
			return nil
		}
		time.Sleep(2 * time.Second)
	}
	_ = c.vmRun(name, "systemctl", "--no-pager", "status")
	return fmt.Errorf("systemd did not become ready in %s (state: %s)", name, state)
}

func (c *config) waitForService(name, service string) error {
	var state string
	for i := 0; i < 60; i++ {
		state, _ = c.vmOutput(name, "systemctl", "is-active", service)
		state = strings.TrimSpace(state)
		if state == "active" {
			return nil
		}
		time.Sleep(2 * time.Second)
	}
	_ = c.vmRun(name, "systemctl", "status", service, "--no-pager")
	return fmt.Errorf("%s did not become active in %s (state: %s)", service, name, state)
}

func (c *config) waitForHealthz(name string) error {
	for i := 0; i < 90; i++ {
		if c.vmQuietRun(name, "curl", "-fsS", c.WebBaseURL+"/health") == nil {
			return nil
		}
		time.Sleep(time.Second)
	}
	_ = c.vmRun(name, "systemctl", "status", "opendeploy-node.service", "--no-pager")
	return fmt.Errorf("OpenDeploy health check failed in %s", name)
}

func (c *config) waitForPrimaryNetproxy(name string) error {
	ctr := "/var/lib/opendeploy/runtime/bin/ctr"
	args := []string{"sudo", ctr, "--address", "/run/opendeploy/containerd.sock", "--namespace", "opendeploy"}
	for i := 0; i < 180; i++ {
		images, imageErr := c.vmOutput(name, append(args, "images", "check", "--quiet")...)
		containers, containerErr := c.vmOutput(name, append(args, "containers", "list")...)
		tasks, taskErr := c.vmOutput(name, append(args, "tasks", "list")...)
		netproxyID := ""
		for _, line := range strings.Split(containers, "\n") {
			if fields := strings.Fields(line); len(fields) > 1 && strings.Contains(line, "opendeploy-net:") {
				netproxyID = fields[0]
				break
			}
		}
		netproxyRunning := false
		for _, line := range strings.Split(tasks, "\n") {
			fields := strings.Fields(line)
			if len(fields) > 2 && fields[0] == netproxyID && fields[len(fields)-1] == "RUNNING" {
				netproxyRunning = true
				break
			}
		}
		if imageErr == nil && containerErr == nil && taskErr == nil && strings.Contains(images, "opendeploy-net:") && netproxyRunning {
			return nil
		}
		time.Sleep(time.Second)
	}
	_ = c.vmRun(name, append(args, "images", "list")...)
	_ = c.vmRun(name, append(args, "containers", "list")...)
	_ = c.vmRun(name, append(args, "tasks", "list")...)
	return fmt.Errorf("opendeploy-net did not recover on restored primary %s", name)
}

func (c *config) verifyRepoMirrorForRun() error {
	if !c.repoMirrorEnabled() {
		return nil
	}
	if err := c.repoMirrorHealthCheck(); err != nil {
		return fmt.Errorf("repo mirror is required for OPD_REMOTE=mock but is not healthy: %w; run `go run ./test-orchestrator repo-mirror-up` from testing-vms-rust", err)
	}
	if err := c.publishLocalRepoToRepoMirror(); err != nil {
		return err
	}
	return c.publishMockReleasesToRepoMirror()
}

func (c *config) repoMirrorHealthCheck() error {
	if !c.vmExists(c.RepoMirrorName) {
		return fmt.Errorf("Lima VM %s does not exist", c.RepoMirrorName)
	}
	if err := c.vmQuietRun(c.RepoMirrorName, "curl", "-kfsS", "https://localhost/healthz"); err != nil {
		return fmt.Errorf("HTTPS mirror health check failed")
	}
	if err := c.vmQuietRun(c.RepoMirrorName, "curl", "-kfsS", "https://localhost:"+c.RepoRegistryPort+"/v2/"); err != nil {
		return fmt.Errorf("OCI registry health check failed")
	}
	if err := c.vmQuietRun(c.RepoMirrorName, "curl", "-kfsS", "--resolve", "cache.nixos.org:443:127.0.0.1", "https://cache.nixos.org/nix-cache-info"); err != nil {
		return fmt.Errorf("Nix cache health check failed")
	}
	return nil
}

func (c *config) repoMirrorUp() error {
	if !c.repoMirrorEnabled() {
		return errors.New("repo mirror is disabled when OPD_REMOTE=real")
	}
	if err := c.requireHostTools(); err != nil {
		return err
	}
	for _, dir := range []string{c.StateDir, c.ResultsDir, c.ReportDir} {
		if err := os.MkdirAll(dir, 0o755); err != nil {
			return err
		}
	}
	if err := c.initRunLog(); err != nil {
		return err
	}
	defer c.closeRunLog()
	defer c.writeTimings()
	if err := c.step("artifacts", "checking local mock artifact cache", c.ensureMockArtifacts); err != nil {
		return err
	}
	steps := []struct {
		name        string
		description string
		fn          func() error
	}{
		{"build", "preparing OpenDeploy test binaries", c.buildSelfOpenDeploy},
		{"certificates", "creating or reusing test CA and server certificate", c.ensureTestCerts},
		{"repo mirror vm", "starting Lima VM", func() error { return c.startVM(c.RepoMirrorName, "repo-mirror") }},
		{"hosts", "syncing repo mirror /etc/hosts entries", func() error { return c.syncHostsForVM(c.RepoMirrorName, c.syncTargetVMNames()) }},
		{"ca", "installing test CA into repo mirror", func() error { return c.installTestCA(c.RepoMirrorName) }},
		{"configure", "copying artifacts and starting mirror services", c.setupRepoMirrorVM},
		{"health", "checking repo mirror endpoints", c.repoMirrorHealthCheck},
	}
	for _, step := range steps {
		if err := c.step(step.name, step.description, step.fn); err != nil {
			return err
		}
	}
	logf("Repo mirror is up")
	return nil
}

func (c *config) repoMirrorDown() error {
	if err := c.requireHostTools(); err != nil {
		return err
	}
	c.deleteVM(c.RepoMirrorName)
	_ = os.Remove(filepath.Join(c.StateDir, "lima-"+c.RepoMirrorName+".yaml"))
	logf("Repo mirror VM deleted")
	return nil
}

func (c *config) repoMirrorStatus() error {
	if err := c.requireHostTools(); err != nil {
		return err
	}
	if err := c.repoMirrorHealthCheck(); err != nil {
		return err
	}
	logf("Repo mirror is healthy")
	return nil
}

func (c *config) ensureTestCerts() error {
	if err := os.MkdirAll(c.CertDir, 0o755); err != nil {
		return err
	}
	caReady := fileNonEmpty(c.CACert) && fileNonEmpty(c.CAKey) && certValidFor(c.CACert, 365*24*time.Hour)
	if !caReady {
		logf("Generating persistent VM test CA")
		for _, path := range []string{c.CACert, c.CAKey, filepath.Join(c.CertDir, "ca.srl")} {
			_ = os.Remove(path)
		}
		if err := quietRun("openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "3650", "-subj", "/CN=OpenDeploy E2E Test CA", "-keyout", c.CAKey, "-out", c.CACert); err != nil {
			return err
		}
	}

	serverReady := fileNonEmpty(c.ServerCert) && fileNonEmpty(c.ServerKey) && fileNonEmpty(c.ServerBundle) && certValidFor(c.ServerCert, 24*time.Hour) && certSignedBy(c.ServerCert, c.CACert)
	for _, host := range append([]string{c.WebHost, "github.com", "api.github.com", "cache.nixos.org", c.RepoMirrorName, c.RepoRegistryHost, "localhost"}, publicRegistryHosts...) {
		serverReady = serverReady && certContainsDNS(c.ServerCert, host)
	}
	if !serverReady {
		logf("Issuing VM server certificate from persistent test CA")
		for _, path := range []string{c.ServerCert, c.ServerKey, c.ServerBundle, filepath.Join(c.CertDir, "server.csr"), filepath.Join(c.CertDir, "server.cnf")} {
			_ = os.Remove(path)
		}
		cnf := fmt.Sprintf(`[req]
distinguished_name = req_distinguished_name
req_extensions = v3_req
prompt = no

[req_distinguished_name]
CN = %s

[v3_req]
keyUsage = keyEncipherment, dataEncipherment, digitalSignature
extendedKeyUsage = serverAuth
subjectAltName = @alt_names

[alt_names]
DNS.1 = %s
DNS.2 = github.com
DNS.3 = api.github.com
DNS.4 = cache.nixos.org
DNS.5 = %s
DNS.6 = %s
DNS.7 = localhost
DNS.8 = %s
DNS.9 = %s
DNS.10 = %s
IP.1 = 127.0.0.1
`, c.WebHost, c.WebHost, c.RepoMirrorName, c.RepoRegistryHost, publicRegistryHosts[0], publicRegistryHosts[1], publicRegistryHosts[2])
		cnfPath := filepath.Join(c.CertDir, "server.cnf")
		if err := os.WriteFile(cnfPath, []byte(cnf), 0o644); err != nil {
			return err
		}
		if err := quietRun("openssl", "req", "-newkey", "rsa:2048", "-nodes", "-keyout", c.ServerKey, "-out", filepath.Join(c.CertDir, "server.csr"), "-config", cnfPath); err != nil {
			return err
		}
		if err := quietRun("openssl", "x509", "-req", "-days", "30", "-in", filepath.Join(c.CertDir, "server.csr"), "-CA", c.CACert, "-CAkey", c.CAKey, "-CAcreateserial", "-out", c.ServerCert, "-extensions", "v3_req", "-extfile", cnfPath); err != nil {
			return err
		}
		if err := writeCertBundle(c.ServerCert, c.ServerKey, c.ServerBundle); err != nil {
			return err
		}
	}
	for _, host := range tlsIngressHosts {
		if err := c.ensureTLSIngressCert(host); err != nil {
			return err
		}
	}
	return nil
}

func (c *config) tlsIngressCertPaths(host string) (cert, key, bundle, csr, cnf string) {
	name := "ingress-" + strings.ReplaceAll(host, ".", "-")
	return filepath.Join(c.CertDir, name+".crt"), filepath.Join(c.CertDir, name+".key"), filepath.Join(c.CertDir, name+"-bundle.pem"), filepath.Join(c.CertDir, name+".csr"), filepath.Join(c.CertDir, name+".cnf")
}

func (c *config) ensureTLSIngressCert(host string) error {
	cert, key, bundle, csr, cnfPath := c.tlsIngressCertPaths(host)
	ready := fileNonEmpty(cert) && fileNonEmpty(key) && fileNonEmpty(bundle) && certValidFor(cert, 24*time.Hour) && certSignedBy(cert, c.CACert) && certContainsDNS(cert, host)
	if ready {
		return nil
	}
	logf("Issuing TLS ingress certificate for %s", host)
	for _, path := range []string{cert, key, bundle, csr, cnfPath} {
		_ = os.Remove(path)
	}
	cnf := fmt.Sprintf(`[req]
distinguished_name = req_distinguished_name
req_extensions = v3_req
prompt = no

[req_distinguished_name]
CN = %s

[v3_req]
keyUsage = keyEncipherment, dataEncipherment, digitalSignature
extendedKeyUsage = serverAuth
subjectAltName = @alt_names

[alt_names]
DNS.1 = %s
`, host, host)
	if err := os.WriteFile(cnfPath, []byte(cnf), 0o644); err != nil {
		return err
	}
	if err := quietRun("openssl", "req", "-newkey", "rsa:2048", "-nodes", "-keyout", key, "-out", csr, "-config", cnfPath); err != nil {
		return err
	}
	if err := quietRun("openssl", "x509", "-req", "-days", "30", "-in", csr, "-CA", c.CACert, "-CAkey", c.CAKey, "-CAcreateserial", "-out", cert, "-extensions", "v3_req", "-extfile", cnfPath); err != nil {
		return err
	}
	return writeCertBundle(cert, key, bundle)
}

func writeCertBundle(certPath, keyPath, bundlePath string) error {
	cert, err := os.ReadFile(certPath)
	if err != nil {
		return err
	}
	key, err := os.ReadFile(keyPath)
	if err != nil {
		return err
	}
	return os.WriteFile(bundlePath, append(cert, key...), 0o600)
}

func (c *config) tlsIngressPlaywrightEnv() (map[string]string, error) {
	ca, err := os.ReadFile(c.CACert)
	if err != nil {
		return nil, err
	}
	env := map[string]string{"OPD_TLS_INGRESS_CA_B64": base64.StdEncoding.EncodeToString(ca)}
	for _, host := range tlsIngressHosts {
		_, _, bundle, _, _ := c.tlsIngressCertPaths(host)
		contents, err := os.ReadFile(bundle)
		if err != nil {
			return nil, err
		}
		id := strings.ToUpper(strings.Split(host, ".")[0])
		env["OPD_TLS_INGRESS_CERT_"+id+"_B64"] = base64.StdEncoding.EncodeToString(contents)
	}
	return env, nil
}

func certContainsDNS(path, host string) bool {
	cmd := exec.Command("openssl", "x509", "-in", path, "-noout", "-text")
	out, err := cmd.Output()
	return err == nil && strings.Contains(string(out), "DNS:"+host)
}

func certValidFor(path string, validity time.Duration) bool {
	seconds := fmt.Sprintf("%d", int64(validity/time.Second))
	return quietRun("openssl", "x509", "-in", path, "-noout", "-checkend", seconds) == nil
}

func certSignedBy(path, caPath string) bool {
	return quietRun("openssl", "verify", "-CAfile", caPath, path) == nil
}

func (c *config) installTestCA(name string) error {
	if err := run("limactl", "copy", c.CACert, name+":/tmp/opendeploy-e2e-ca.crt"); err != nil {
		return err
	}
	if err := c.vmRun(name, "sudo", "install", "-m", "0644", "/tmp/opendeploy-e2e-ca.crt", "/usr/local/share/ca-certificates/opendeploy-e2e-ca.crt"); err != nil {
		return err
	}
	return c.vmRun(name, "sudo", "update-ca-certificates")
}

func (c *config) installTestCAAll() error {
	for _, vm := range c.clusterVMNames() {
		if err := c.substep(vm, "install CA certificate", func() error { return c.installTestCA(vm) }); err != nil {
			return err
		}
	}
	return nil
}

func (c *config) buildSelfOpenDeploy() error {
	cmd := exec.Command("bash", "build-linux.sh")
	cmd.Dir = c.ScriptDir
	cmd.Env = append(os.Environ(), "OPD_STAGE="+c.stage(), "OPD_SELF_VERSION="+c.SelfVersion, "OPD_RELEASES="+c.RepoMirrorReleases, "OPD_BUILD_SESSION_CLIENT=true")
	cmd.Stdout, cmd.Stderr = os.Stdout, os.Stderr
	return cmd.Run()
}

func (c *config) stage() string { return filepath.Join(c.StateDir, "stage") }

func (c *config) copyPrimary() error {
	for _, pair := range []struct{ source, dest string }{
		{c.stage() + ".tar.gz", "/tmp/stage.tar.gz"},
		{c.ServerCert, "/tmp/web.crt"},
		{c.ServerKey, "/tmp/web.key"},
	} {
		if err := run("limactl", "copy", pair.source, c.PrimaryName+":"+pair.dest); err != nil {
			return err
		}
	}
	// Two of the releases are published alone: the primary lists them from
	// the mirror, and a node that is told one reads it from there.
	published := ""
	for _, version := range mockAdditionalReleaseVersions[:2] {
		published += "rm /opt/stage/releases/opendeploy-*-" + version + "-linux-*\n"
	}
	return c.vmSudoScript(c.PrimaryName, `set -eu
install -d -m 0755 /opt/stage /etc/opendeploy
tar -xzf /tmp/stage.tar.gz -C /opt/stage
`+published+`install -m 0600 /tmp/web.key /etc/opendeploy/web.key
install -m 0644 /tmp/web.crt /etc/opendeploy/web.crt
rm /tmp/web.key
`)
}

func (c *config) primaryArgs() ([]string, error) {
	address, err := c.vmIPv4(c.PrimaryName)
	if err != nil {
		return nil, err
	}
	// The agent of the hosting node and the clients of the checks sign no
	// write, which a cluster takes under the trusted-leader policy alone.
	return []string{"sudo", "/opt/stage/opendeploy-node", "install", "primary", "--write-trust", "trusted-leader", "--origin", c.WebBaseURL,
		"--https", "0.0.0.0:443", "--cluster", "0.0.0.0:9443", "--underlay-address", address,
		"--cert", "/etc/opendeploy/web.crt", "--key", "/etc/opendeploy/web.key",
		"--web-ca", "/usr/local/share/ca-certificates/opendeploy-e2e-ca.crt"}, nil
}

func (c *config) setupRepoMirrorVM() error {
	if !c.repoMirrorEnabled() {
		return nil
	}
	logf("Configuring repo mirror VM %s", c.RepoMirrorName)
	if err := c.substep("build mirror binary", "linux/"+c.Goarch, c.buildRepoMirror); err != nil {
		return err
	}
	if err := c.substep("install mirror binary", "copy binary and TLS files", func() error {
		for _, cp := range []struct{ src, dst string }{
			{c.RepoMirrorBin, c.RepoMirrorName + ":/tmp/repo-mirror"},
			{c.ServerCert, c.RepoMirrorName + ":/tmp/opendeploy-e2e-server.crt"},
			{c.ServerKey, c.RepoMirrorName + ":/tmp/opendeploy-e2e-server.key"},
		} {
			if err := run("limactl", "copy", cp.src, cp.dst); err != nil {
				return err
			}
		}
		for _, args := range [][]string{
			{"sudo", "install", "-m", "0755", "/tmp/repo-mirror", "/usr/local/bin/repo-mirror"},
			{"sudo", "install", "-d", "-m", "0755", "/etc/opendeploy-repo-mirror", "/srv/registry"},
			{"sudo", "install", "-m", "0644", "/tmp/opendeploy-e2e-server.crt", "/etc/opendeploy-repo-mirror/server.crt"},
			{"sudo", "install", "-m", "0600", "/tmp/opendeploy-e2e-server.key", "/etc/opendeploy-repo-mirror/server.key"},
		} {
			if err := c.vmRun(c.RepoMirrorName, args...); err != nil {
				return err
			}
		}
		return nil
	}); err != nil {
		return err
	}
	if err := c.substep("registry", "configure local OCI registry", c.configureRepoMirrorRegistry); err != nil {
		return err
	}
	if err := c.substep("copy artifacts", "git, releases, and OCI archives", c.copyMockArtifactsToRepoMirror); err != nil {
		return err
	}
	if err := c.substep("prepare mirror", "index releases and import OCI images", func() error {
		return c.vmRun(c.RepoMirrorName, append([]string{"sudo", "env", "OPD_REPO_MIRROR_REFRESH=" + boolString(c.RepoMirrorRefresh), "OPD_MOCK_ARTIFACT_DIR=/srv/mock-artifacts", "OPD_LATEST_RELEASE=" + c.RepoMirrorLatest, "OPD_ARCHES=amd64 arm64", "OPD_OCI_IMAGES=" + c.RepoMirrorOCI, "CONTAINERD_VERSION=" + c.ContainerdVersion, "RUNC_VERSION=" + c.RuncVersion}, "/usr/local/bin/repo-mirror", "prepare")...)
	}); err != nil {
		return err
	}
	if err := c.substep("publish git", "local checkout", c.publishLocalRepoToRepoMirror); err != nil {
		return err
	}
	if err := c.substep("publish releases", "mock OpenDeploy binaries", c.publishMockReleasesToRepoMirror); err != nil {
		return err
	}
	return c.substep("http", "start GitHub-shaped mirror service", c.configureRepoMirrorHTTP)
}

func (c *config) buildRepoMirror() error {
	logf("Building repo mirror for linux/%s", c.Goarch)
	if err := os.MkdirAll(filepath.Dir(c.RepoMirrorBin), 0o755); err != nil {
		return err
	}
	cmd := exec.Command("go", "build", "-o", c.RepoMirrorBin, ".")
	cmd.Dir = filepath.Join(c.ScriptDir, "repo-mirror")
	cmd.Env = append(os.Environ(), "GOOS=linux", "GOARCH="+c.Goarch, "CGO_ENABLED=0")
	cmd.Stdout = os.Stdout
	cmd.Stderr = os.Stderr
	return cmd.Run()
}

func (c *config) configureRepoMirrorRegistry() error {
	script := fmt.Sprintf(`set -euo pipefail
install -d -m 0755 /etc/docker/registry /srv/registry
cat >/etc/docker/registry/config.yml <<'CFG'
version: 0.1
log:
  fields:
    service: opendeploy-repo-mirror-registry
storage:
  filesystem:
    rootdirectory: /srv/registry
http:
  addr: :%s
  tls:
    certificate: /etc/opendeploy-repo-mirror/server.crt
    key: /etc/opendeploy-repo-mirror/server.key
CFG
systemctl disable --now docker-registry.service >/dev/null 2>&1 || true
cat >/etc/systemd/system/opendeploy-repo-mirror-registry.service <<'UNIT'
[Unit]
Description=OpenDeploy repo mirror OCI registry
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=/usr/bin/docker-registry serve /etc/docker/registry/config.yml
Restart=always
RestartSec=1

[Install]
WantedBy=multi-user.target
UNIT
systemctl daemon-reload
systemctl enable opendeploy-repo-mirror-registry.service
systemctl restart opendeploy-repo-mirror-registry.service
`, c.RepoRegistryPort)
	if err := c.vmSudoScript(c.RepoMirrorName, script); err != nil {
		return err
	}
	if err := c.waitForService(c.RepoMirrorName, "opendeploy-repo-mirror-registry.service"); err != nil {
		return err
	}
	return c.vmBash(c.RepoMirrorName, fmt.Sprintf("for i in $(seq 1 60); do curl -fsS https://%s:%s/v2/ >/dev/null 2>&1 && exit 0; sleep 1; done; exit 1", c.RepoRegistryHost, c.RepoRegistryPort))
}

func (c *config) copyMockArtifactsToRepoMirror() error {
	logf("Copying mock artifact cache to %s", c.RepoMirrorName)
	if err := c.vmRun(c.RepoMirrorName, "sudo", "rm", "-rf", "/srv/mock-artifacts", "/tmp/mock-artifacts"); err != nil {
		return err
	}
	if err := c.vmRun(c.RepoMirrorName, "mkdir", "-p", "/tmp/mock-artifacts"); err != nil {
		return err
	}
	for _, name := range []string{"git", "releases", "oci"} {
		path := filepath.Join(c.MockArtifactDir, name)
		if !isDir(path) {
			continue
		}
		if err := run("limactl", "copy", "-r", path, c.RepoMirrorName+":/tmp/mock-artifacts/"+name); err != nil {
			return err
		}
	}
	return c.vmRun(c.RepoMirrorName, "sudo", "bash", "-lc", "set -euo pipefail; mv /tmp/mock-artifacts /srv/mock-artifacts; chmod -R a+rX /srv/mock-artifacts")
}

func (c *config) configureRepoMirrorHTTP() error {
	script := `set -euo pipefail
cat >/etc/systemd/system/opendeploy-repo-mirror.service <<UNIT
[Unit]
Description=OpenDeploy GitHub-shaped repo mirror
After=network-online.target opendeploy-repo-mirror-registry.service
Wants=network-online.target opendeploy-repo-mirror-registry.service

[Service]
Environment=OPD_REPO_MIRROR_PORT=443
Environment=OPD_REPO_MIRROR_TLS=true
Environment=OPD_REPO_MIRROR_CERT=/etc/opendeploy-repo-mirror/server.crt
Environment=OPD_REPO_MIRROR_KEY=/etc/opendeploy-repo-mirror/server.key
Environment=OPD_REPO_MIRROR_PROXY_UNKNOWN=$OPD_PROXY_UNKNOWN
Environment=OPD_NIX_CACHE_MODE=$OPD_NIX_CACHE_MODE
ExecStart=/usr/local/bin/repo-mirror serve
Restart=always
RestartSec=1

[Install]
WantedBy=multi-user.target
UNIT
systemctl daemon-reload
systemctl enable opendeploy-repo-mirror.service
systemctl restart opendeploy-repo-mirror.service
`
	if err := c.vmEnvSudoScript(c.RepoMirrorName, map[string]string{"OPD_PROXY_UNKNOWN": c.RepoProxyUnknown, "OPD_NIX_CACHE_MODE": c.NixCacheMode}, script); err != nil {
		return err
	}
	if err := c.waitForService(c.RepoMirrorName, "opendeploy-repo-mirror.service"); err != nil {
		return err
	}
	return c.vmBash(c.RepoMirrorName, fmt.Sprintf("for i in $(seq 1 60); do curl -fsS https://%s/healthz >/dev/null 2>&1 && exit 0; sleep 1; done; exit 1", c.RepoMirrorName))
}

func (c *config) publishLocalRepoToRepoMirror() error {
	logf("Publishing local git checkout to %s", c.RepoMirrorName)
	if err := c.vmRun(c.RepoMirrorName, "sudo", "rm", "-rf", "/tmp/opendeploy-local-git"); err != nil {
		return err
	}
	snapshotGit, cleanup, err := c.materializeLocalGitSnapshot()
	if err != nil {
		return err
	}
	defer cleanup()
	if err := run("limactl", "copy", "-r", snapshotGit, c.RepoMirrorName+":/tmp/opendeploy-local-git"); err != nil {
		return err
	}
	script := `set -euo pipefail
dst="/srv/git/${OPD_OWNER_REPO}.git"
rm -rf "$dst"
mkdir -p "$(dirname "$dst")"
git clone --mirror /tmp/opendeploy-local-git "$dst" >/dev/null
git -C "$dst" update-server-info
rm -rf /tmp/opendeploy-local-git
`
	return c.vmEnvSudoScript(c.RepoMirrorName, map[string]string{"OPD_OWNER_REPO": "jptrs93/opsagent"}, script)
}

func (c *config) materializeLocalGitSnapshot() (string, func(), error) {
	dir, err := os.MkdirTemp(c.StateDir, "local-git-snapshot-*")
	if err != nil {
		return "", nil, err
	}
	cleanup := func() { _ = os.RemoveAll(dir) }
	out, listFilesErr := outputInDir(c.RepoRoot, "git", "ls-files", "-co", "--exclude-standard")
	if listFilesErr != nil {
		cleanup()
		return "", nil, listFilesErr
	}
	for _, rel := range strings.Split(out, "\n") {
		rel = strings.TrimSpace(rel)
		if rel == "" {
			continue
		}
		src := filepath.Join(c.RepoRoot, rel)
		info, err := os.Stat(src)
		if err != nil || info.IsDir() {
			continue
		}
		dst := filepath.Join(dir, rel)
		if err := os.MkdirAll(filepath.Dir(dst), 0o755); err != nil {
			cleanup()
			return "", nil, err
		}
		if err := copyFile(src, dst); err != nil {
			cleanup()
			return "", nil, err
		}
	}
	// Add the two native probes to this disposable mirror snapshot only.
	for _, name := range []string{"sessionclient", "session"} {
		if err := copyFile(filepath.Join(c.stage(), name), filepath.Join(dir, "testing-vms-rust", "testdata", "session-image", name)); err != nil {
			cleanup()
			return "", nil, err
		}
	}
	if err := runDir(dir, "git", "init"); err != nil {
		cleanup()
		return "", nil, err
	}
	if err := runDir(dir, "git", "config", "user.email", "opendeploy-e2e@example.invalid"); err != nil {
		cleanup()
		return "", nil, err
	}
	if err := runDir(dir, "git", "config", "user.name", "OpenDeploy E2E"); err != nil {
		cleanup()
		return "", nil, err
	}
	if err := runDir(dir, "git", "add", "."); err != nil {
		cleanup()
		return "", nil, err
	}
	if err := runDir(dir, "git", "commit", "-m", "local e2e snapshot"); err != nil {
		cleanup()
		return "", nil, err
	}
	return filepath.Join(dir, ".git"), cleanup, nil
}

func (c *config) publishMockReleasesToRepoMirror() error {
	// The mirror stands in for the published releases. The install bundle of
	// the primary holds some of them too.
	for _, version := range words(c.RepoMirrorReleases) {
		for _, binary := range []string{"opendeploy-node", "opendeploy-reconciler"} {
			bin := filepath.Join(c.stage(), "releases", binary+"-"+version+"-linux-"+c.Goarch)
			if err := c.publishReleaseToRepoMirror(version, bin); err != nil {
				return err
			}
		}
	}
	return c.writeLatestReleaseMarker()
}

func (c *config) writeLatestReleaseMarker() error {
	script := `set -euo pipefail
mkdir -p "/srv/releases/$OPD_RELEASE_REPO"
printf "%s\n" "$OPD_LATEST" > "/srv/releases/$OPD_RELEASE_REPO/latest"
`
	return c.vmEnvSudoScript(c.RepoMirrorName, map[string]string{"OPD_RELEASE_REPO": c.ReleaseRepo, "OPD_LATEST": c.RepoMirrorLatest}, script)
}

func (c *config) publishReleaseToRepoMirror(version, bin string) error {
	if !fileNonEmpty(bin) {
		return fmt.Errorf("mock opendeploy binary not found: %s", bin)
	}
	sum, err := fileSHA256(bin)
	if err != nil {
		return err
	}
	logf("Publishing opendeploy %s to %s", version, c.RepoMirrorName)
	script := `set -euo pipefail
mkdir -p "$OPD_RELEASE_DIR"
printf "%s\n" "$OPD_SHA256" > "$OPD_RELEASE_DIR/$OPD_FILENAME.sha256"
`
	if err := c.vmEnvSudoScript(c.RepoMirrorName, map[string]string{
		"OPD_RELEASE_DIR": "/srv/releases/" + c.ReleaseRepo + "/" + version,
		"OPD_VERSION":     version,
		"OPD_FILENAME":    filepath.Base(bin),
		"OPD_SHA256":      sum,
	}, script); err != nil {
		return err
	}
	// Use a per-version staging path and verify the installed hash: reusing one
	// /tmp path for every version has raced limactl copy against install and
	// published the previous version's bytes under the new version's URL.
	tmp := "/tmp/" + filepath.Base(bin)
	if err := run("limactl", "copy", bin, c.RepoMirrorName+":"+tmp); err != nil {
		return err
	}
	dst := "/srv/releases/" + c.ReleaseRepo + "/" + version + "/" + filepath.Base(bin)
	if err := c.vmRun(c.RepoMirrorName, "sudo", "install", "-m", "0755", tmp, dst); err != nil {
		return err
	}
	out, err := c.vmOutput(c.RepoMirrorName, "sha256sum", dst)
	if err != nil {
		return err
	}
	if got := strings.Fields(strings.TrimSpace(out))[0]; got != sum {
		return fmt.Errorf("published %s has sha256 %s, want %s", dst, got, sum)
	}
	return nil
}

func (c *config) configureGithubToken(name string) error {
	if c.OpenDeployGitHubToken == "" {
		return nil
	}
	script := `umask 077
printf "\nOPENDEPLOY_GITHUB_TOKEN=%q\n" "$OPENDEPLOY_GITHUB_TOKEN" >> /etc/opendeploy/node.env`
	return c.vmEnvSudoScript(name, map[string]string{"OPENDEPLOY_GITHUB_TOKEN": c.OpenDeployGitHubToken}, script)
}

// configureNixBuild points the agent's Nix build container at the mirrored
// build image and the node's CA bundle, which carries the harness CA that the
// repository mirror presents for github.com and cache.nixos.org.
func (c *config) configureNixBuild(name string) error {
	if c.RemoteMode == "real" {
		return nil
	}
	script := `umask 077
printf "\nOPENDEPLOY_NIX_BUILD_IMAGE=%q\nOPENDEPLOY_NIX_BUILD_CA_BUNDLE=%q\nOPENDEPLOY_NIX_BUILD_MEMORY_MB=%q\n" "$OPENDEPLOY_NIX_BUILD_IMAGE" "$OPENDEPLOY_NIX_BUILD_CA_BUNDLE" "$OPENDEPLOY_NIX_BUILD_MEMORY_MB" >> /etc/opendeploy/node.env`
	return c.vmEnvSudoScript(name, map[string]string{
		"OPENDEPLOY_NIX_BUILD_IMAGE":     c.NixBuildImage,
		"OPENDEPLOY_NIX_BUILD_CA_BUNDLE": "/etc/ssl/certs/ca-certificates.crt",
		"OPENDEPLOY_NIX_BUILD_MEMORY_MB": c.NixBuildMemoryMB,
	}, script)
}

// The ACME test CA runs on the repo mirror VM. It validates a challenge over
// the network at the node each test hostname is given to, and signs with the
// harness CA, so the e2e HTTPS client verifies what it issues.
const acmeTestPort = "14000"

var acmeTestHostnames = []string{"acme-http.ingress.opendeploy.test", "acme-alpn.ingress.opendeploy.test"}

func (c *config) acmeDirectoryURL() string {
	return "http://" + c.RepoMirrorName + ":" + acmeTestPort + "/dir"
}

func (c *config) startAcmeTestCA() error {
	if !c.repoMirrorEnabled() {
		return nil
	}
	logf("Building acmetestd for linux/%s", c.Goarch)
	if err := os.MkdirAll(filepath.Dir(c.AcmeTestBin), 0o755); err != nil {
		return err
	}
	cmd := exec.Command("go", "build", "-trimpath", "-o", c.AcmeTestBin, "./acmetest/cmd/acmetestd")
	cmd.Dir = c.ScriptDir
	cmd.Env = append(os.Environ(), "CGO_ENABLED=0", "GOOS=linux", "GOARCH="+c.Goarch)
	cmd.Stdout = os.Stdout
	cmd.Stderr = os.Stderr
	if err := cmd.Run(); err != nil {
		return err
	}
	for _, cp := range []struct{ src, dst string }{
		{c.AcmeTestBin, "/tmp/acmetestd"},
		{c.CACert, "/tmp/acmetest-ca.crt"},
		{c.CAKey, "/tmp/acmetest-ca.key"},
	} {
		if err := run("limactl", "copy", cp.src, c.RepoMirrorName+":"+cp.dst); err != nil {
			return err
		}
	}
	resolves := ""
	for _, hostname := range acmeTestHostnames {
		resolves += " -resolve " + hostname + "=" + c.Secondary2Name
	}
	script := `set -euo pipefail
install -m 0755 /tmp/acmetestd /usr/local/bin/acmetestd
install -d -m 0700 /etc/opendeploy-acmetest
install -m 0600 /tmp/acmetest-ca.crt /etc/opendeploy-acmetest/ca.crt
install -m 0600 /tmp/acmetest-ca.key /etc/opendeploy-acmetest/ca.key
rm -f /tmp/acmetestd /tmp/acmetest-ca.crt /tmp/acmetest-ca.key
systemctl stop opendeploy-acmetest.service 2>/dev/null || true
systemctl reset-failed opendeploy-acmetest.service 2>/dev/null || true
systemd-run --unit=opendeploy-acmetest --collect /usr/local/bin/acmetestd -listen ":$OPD_ACME_PORT" -base-url "$OPD_ACME_BASE_URL" -ca-cert /etc/opendeploy-acmetest/ca.crt -ca-key /etc/opendeploy-acmetest/ca.key $OPD_ACME_RESOLVES
for _ in $(seq 1 30); do
  if curl -fsS "http://127.0.0.1:$OPD_ACME_PORT/dir" >/dev/null; then exit 0; fi
  sleep 1
done
journalctl -u opendeploy-acmetest.service --no-pager | tail -20
exit 1
`
	return c.vmEnvSudoScript(c.RepoMirrorName, map[string]string{
		"OPD_ACME_PORT":     acmeTestPort,
		"OPD_ACME_BASE_URL": strings.TrimSuffix(c.acmeDirectoryURL(), "/dir"),
		"OPD_ACME_RESOLVES": strings.TrimSpace(resolves),
	}, script)
}

// configureAcmeDirectory points a node's ACME client at the test CA.
func (c *config) configureAcmeDirectory(name string) error {
	if !c.repoMirrorEnabled() {
		return nil
	}
	script := `umask 077
printf "\nOPENDEPLOY_ACME_DIRECTORY=%q\n" "$OPENDEPLOY_ACME_DIRECTORY" >> /etc/opendeploy/node.env`
	return c.vmEnvSudoScript(name, map[string]string{"OPENDEPLOY_ACME_DIRECTORY": c.acmeDirectoryURL()}, script)
}

// nodeInviteStateFile is where the flows leave the link of the node invite
// they make in the UI, in the results directory both sides see.
const nodeInviteStateFile = "node-invite.env"

// workerMachinesStateFile holds the machine IDs of the installed workers. It
// is in the work directory, since Playwright empties the results directory
// when it starts.
const workerMachinesStateFile = "worker-machines.env"

// installWorkersFromInvite waits for the link of the node invite the flows
// make and the genesis the UI shows with it, and installs both workers with
// them. It ends when the workers are installed or done closes.
func (c *config) installWorkersFromInvite(done <-chan struct{}) {
	statePath := filepath.Join(c.ResultsDir, nodeInviteStateFile)
	for {
		select {
		case <-done:
			return
		case <-time.After(time.Second):
		}
		values, err := loadShellEnvFile(statePath)
		if err != nil || values["OPD_NODE_INVITE_LINK"] == "" || values["OPD_TRUSTED_GENESIS"] == "" {
			continue
		}
		installed, _ := loadShellEnvFile(c.E2EEnvFile)
		if id := installed["OPD_CLUSTER_ID"]; id != "" && id != values["OPD_TRUSTED_GENESIS"] {
			logf("the node invite states the genesis %s and the installer printed the cluster ID %s", values["OPD_TRUSTED_GENESIS"], id)
			return
		}
		for _, worker := range []string{c.SecondaryName, c.Secondary2Name} {
			logf("Installing %s with the node invite of the flows", worker)
			if err := c.installWorker(worker, values["OPD_NODE_INVITE_LINK"], values["OPD_TRUSTED_GENESIS"]); err != nil {
				logf("installing %s failed: %v", worker, err)
				return
			}
		}
		if err := c.publishWorkerMachineIDs(); err != nil {
			logf("publishing the machine IDs of the workers failed: %v", err)
		}
		return
	}
}

// publishWorkerMachineIDs leaves the machine IDs where the flows read them.
func (c *config) publishWorkerMachineIDs() error {
	state := ""
	for i, worker := range []string{c.SecondaryName, c.Secondary2Name} {
		id, err := c.workerEnrollmentMachineID(worker)
		if err != nil {
			return err
		}
		state += fmt.Sprintf("OPD_WORKER_%d_MACHINE_ID=%s\n", i+1, id)
	}
	path := filepath.Join(c.StateDir, "playwright-work", workerMachinesStateFile)
	if err := os.WriteFile(path+".tmp", []byte(state), 0o644); err != nil {
		return err
	}
	return os.Rename(path+".tmp", path)
}

// What the installer prints of a new cluster.
var (
	rootPhraseLine = regexp.MustCompile(`(?m)^Root phrase: (.+)$`)
	clusterIDLine  = regexp.MustCompile(`(?m)^Cluster ID: ([0-9a-f]{64})$`)
)

func (c *config) installPrimary() error {
	if err := c.copyPrimary(); err != nil {
		return err
	}
	args, err := c.primaryArgs()
	if err != nil {
		return err
	}
	installVersion := c.SelfVersion
	// The installer prints the root phrase once. Its output stays out of the log.
	installOutput, err := outputWithoutLog(append([]string{"limactl", "shell", "--tty=false", c.PrimaryName}, args...)...)
	if err != nil {
		return err
	}
	phrase := rootPhraseLine.FindStringSubmatch(installOutput)
	if len(phrase) != 2 || len(strings.Fields(phrase[1])) != 24 {
		return errors.New("installer output did not include a root phrase of 24 words")
	}
	cluster := clusterIDLine.FindStringSubmatch(installOutput)
	if len(cluster) != 2 {
		return errors.New("installer output did not include a cluster ID")
	}
	if err := os.MkdirAll(c.StateDir, 0o755); err != nil {
		return err
	}
	if err := os.Remove(c.RootPhraseFile); err != nil && !errors.Is(err, os.ErrNotExist) {
		return err
	}
	if err := os.WriteFile(c.RootPhraseFile, []byte(strings.Join(strings.Fields(phrase[1]), " ")+"\n"), 0o600); err != nil {
		return err
	}
	logf("%s", strings.TrimSpace(rootPhraseLine.ReplaceAllLiteralString(installOutput, "Root phrase: saved to "+c.RootPhraseFile)))
	if err := os.WriteFile(c.E2EEnvFile, []byte(fmt.Sprintf("OPD_CLUSTER_ID=%s\nOPD_INSTALL_VERSION=%s\n", shellQuote(cluster[1]), shellQuote(installVersion))), 0o600); err != nil {
		return err
	}
	if err := c.configureGithubToken(c.PrimaryName); err != nil {
		return err
	}
	if err := c.configureNixBuild(c.PrimaryName); err != nil {
		return err
	}
	if err := c.configureAcmeDirectory(c.PrimaryName); err != nil {
		return err
	}
	if err := c.vmRun(c.PrimaryName, "sudo", "systemctl", "restart", "opendeploy-node.service"); err != nil {
		return err
	}
	if err := c.waitForService(c.PrimaryName, "opendeploy-node.service"); err != nil {
		return err
	}
	if err := c.waitForHealthz(c.PrimaryName); err != nil {
		return err
	}
	return c.vmSudoScript(c.PrimaryName, `set -eu
for _ in {1..60}; do
  if journalctl -u opendeploy-node --no-pager -b | grep -F 'Following node 1 at block '; then exit 0; fi
  sleep 1
done
journalctl -u opendeploy-node --no-pager -n 30
exit 1`)
}

// stageWorker leaves the installer and the settings of the node on a worker
// VM. The install itself needs an invite, which the flows make.
func (c *config) stageWorker(name string) error {
	url := c.WebBaseURL + "/releases/opendeploy-node-" + c.SelfVersion + "-linux-" + c.Goarch
	if err := c.vmRun(name, "curl", "-fsS", url, "-o", "/tmp/opendeploy-node"); err != nil {
		return err
	}
	if err := c.vmRun(name, "chmod", "+x", "/tmp/opendeploy-node"); err != nil {
		return err
	}
	if err := c.vmRun(name, "sudo", "install", "-d", "-m", "0755", "/etc/opendeploy"); err != nil {
		return err
	}
	if err := c.configureGithubToken(name); err != nil {
		return err
	}
	if err := c.configureNixBuild(name); err != nil {
		return err
	}
	return c.configureAcmeDirectory(name)
}

func (c *config) installWorker(name, invite, genesis string) error {
	address, err := c.vmIPv4(name)
	if err != nil {
		return err
	}
	return c.vmRun(name, "sudo", "/tmp/opendeploy-node", "install", "worker", "--underlay-address", address, "--version", c.SelfVersion,
		"--web-ca", "/usr/local/share/ca-certificates/opendeploy-e2e-ca.crt",
		"--cluster-addr", c.PrimaryName+":9443", "--invite", invite, "--trusted-genesis", genesis)
}

func (c *config) installCluster() error {
	for _, vm := range c.clusterVMNames() {
		if err := c.substep("wait systemd "+vm, "system manager ready", func() error { return c.waitForSystemd(vm) }); err != nil {
			return err
		}
	}
	if err := c.substep("primary", "install primary service", c.installPrimary); err != nil {
		return err
	}
	for _, worker := range []string{c.SecondaryName, c.Secondary2Name} {
		if err := c.substep(worker, "stage worker installer", func() error { return c.stageWorker(worker) }); err != nil {
			return err
		}
	}
	return nil
}

func (c *config) verifyUpgradeNoop() error {
	if err := c.expectPinnedRuntime(c.PrimaryName); err != nil {
		return err
	}
	return c.vmSudoScript(c.PrimaryName, `set -eu
base=/usr/local/lib/opendeploy
before=$(readlink "$base/current")
previous=$(systemctl show opendeploy-node -p MainPID --value)
version=`+shellQuote(c.UpgradeVersion)+`
hash=$(cat "$base"/releases/opendeploy-node-"$version"-linux-*.sha256)
if "$base/current/opendeploy-node" upgrade --version "$version" --sha256 "$hash" --reconciler-sha256 "$(printf '%064d' 0)" 2>/tmp/rejected-upgrade; then exit 1; fi
grep -F 'checksum mismatch for opendeploy-reconciler' /tmp/rejected-upgrade
[[ $(readlink "$base/current") == "$before" && $(systemctl show opendeploy-node -p MainPID --value) == "$previous" ]]
`)
}

func (c *config) expectPinnedRuntime(name string) error {
	for binary, want := range map[string]string{"containerd": "containerd-" + c.ContainerdVersion, "runc": "runc-" + c.RuncVersion} {
		out, err := c.vmOutput(name, "sudo", "readlink", "/var/lib/opendeploy/runtime/bin/"+binary)
		if err != nil {
			return err
		}
		if !strings.Contains(strings.TrimSpace(out), "/"+want+"/") {
			return fmt.Errorf("%s in %s links to %q, want the %s pin", binary, name, strings.TrimSpace(out), want)
		}
	}
	pid, err := c.unitMainPID(name, "opendeploy-containerd.service")
	if err != nil {
		return err
	}
	containerdMainPIDs[name] = pid
	return nil
}

func (c *config) expectContainerdUnrestarted(name string) error {
	want, ok := containerdMainPIDs[name]
	if !ok {
		return fmt.Errorf("no recorded containerd pid for %s", name)
	}
	got, err := c.unitMainPID(name, "opendeploy-containerd.service")
	if err != nil {
		return err
	}
	if got != want {
		return fmt.Errorf("opendeploy-containerd.service in %s restarted (pid %s -> %s) although the runtime pin did not move", name, want, got)
	}
	return nil
}

var containerdMainPIDs = map[string]string{}

// softwareReleaseChecks reads the releases the browser flows left on the
// workers. The first worker had its proxy and then its worker release
// changed alone. A proxy that was replaced leaves no veth: one of the two
// slots of the proxy is held.
func (c *config) softwareReleaseChecks() error {
	return c.step("software release checks", "worker and proxy releases, one proxy veth", func() error {
		for _, node := range []struct{ name, worker, proxy string }{
			{c.SecondaryName, mockAdditionalReleaseVersions[1], mockAdditionalReleaseVersions[0]},
			{c.Secondary2Name, c.UpgradeVersion, c.UpgradeVersion},
		} {
			running, err := c.vmOutput(node.name, "sudo", "/usr/local/lib/opendeploy/current/opendeploy-node", "--version")
			if err != nil {
				return err
			}
			if strings.TrimSpace(running) != "opendeploy-node "+node.worker {
				return fmt.Errorf("%s runs %q, want the worker release %s", node.name, strings.TrimSpace(running), node.worker)
			}
			held, err := c.vmOutput(node.name, "sudo", "readlink", "/var/lib/opendeploy/proxy/current")
			if err != nil {
				return err
			}
			if strings.TrimSpace(held) != node.proxy {
				return fmt.Errorf("%s states the proxy release %q, want %s", node.name, strings.TrimSpace(held), node.proxy)
			}
			want, err := fileSHA256(filepath.Join(c.stage(), "releases", "opendeploy-reconciler-"+node.proxy+"-linux-"+c.Goarch))
			if err != nil {
				return err
			}
			got, err := c.vmOutput(node.name, "sudo", "sh", "-c", `sha256sum "/proc/$(pgrep -f '^/opendeploy dataplane')/exe"`)
			if err != nil {
				return err
			}
			if !strings.HasPrefix(got, want+" ") {
				return fmt.Errorf("the proxy of %s does not run the reconciler binary of %s", node.name, node.proxy)
			}
			veths, err := c.vmOutput(node.name, "sh", "-c", `ip -o link show | grep -cE ': od1s[01][@:]'`)
			if err != nil {
				return err
			}
			if strings.TrimSpace(veths) != "1" {
				return fmt.Errorf("the proxy of %s holds %s veths, want 1", node.name, strings.TrimSpace(veths))
			}
		}
		return nil
	})
}

func (c *config) verifyUpgradeRestart() error {
	name := c.Secondary2Name
	before, err := c.servicePID(name)
	if err != nil {
		return err
	}
	if err := c.vmRun(name, "sudo", "/usr/local/lib/opendeploy/current/opendeploy-node", "upgrade", "--version", c.UpgradeVersion); err != nil {
		return err
	}
	for i := 0; i < 60; i++ {
		time.Sleep(time.Second)
		next, err := c.servicePID(name)
		if err != nil || next == before {
			continue
		}
		if c.vmQuietRun(name, "sudo", "pgrep", "-P", next, "-f", "opendeploy-reconciler") != nil {
			continue
		}
		for _, binary := range []string{"opendeploy-node", "opendeploy-reconciler"} {
			local := filepath.Join(c.stage(), "releases", binary+"-"+c.UpgradeVersion+"-linux-"+c.Goarch)
			want, err := fileSHA256(local)
			if err != nil {
				return err
			}
			got, err := c.vmOutput(name, "sudo", "sha256sum", "/usr/local/lib/opendeploy/current/"+binary)
			if err != nil {
				return err
			}
			if !strings.HasPrefix(got, want+" ") {
				return fmt.Errorf("unexpected %s installed after upgrade", binary)
			}
		}
		return c.expectContainerdUnrestarted(name)
	}
	return fmt.Errorf("worker and reconciler failed to resume after upgrade on %s", name)
}

func (c *config) servicePID(name string) (string, error) {
	return c.unitMainPID(name, "opendeploy-node.service")
}

func (c *config) unitMainPID(name, unit string) (string, error) {
	out, err := c.vmOutput(name, "systemctl", "show", "-p", "MainPID", "--value", unit)
	if err != nil {
		return "", err
	}
	pid := strings.TrimSpace(out)
	if pid == "" || pid == "0" {
		return "", fmt.Errorf("%s has no main pid in %s", unit, name)
	}
	return pid, nil
}

func (c *config) preparePlaywrightE2E() error {
	if err := requireCmd("docker"); err != nil {
		return err
	}
	if !c.PlaywrightBaseURLSet {
		if err := c.ensurePlaywrightTunnel(); err != nil {
			return err
		}
		if err := c.ensurePlaywrightSecondaryTunnels(); err != nil {
			return err
		}
		if err := c.ensurePlaywrightTLSIngressTunnel(); err != nil {
			return err
		}
	}
	if err := removeDirContentsExcept(c.ResultsDir, "run.log"); err != nil {
		return err
	}
	if err := os.MkdirAll(c.ResultsDir, 0o755); err != nil {
		return err
	}
	if err := os.RemoveAll(c.ReportDir); err != nil {
		return err
	}
	if err := os.MkdirAll(c.ReportDir, 0o755); err != nil {
		return err
	}
	workDir := filepath.Join(c.StateDir, "playwright-work")
	if err := os.RemoveAll(workDir); err != nil {
		return err
	}
	if err := os.MkdirAll(workDir, 0o755); err != nil {
		return err
	}
	return nil
}

const playwrightRootPhraseFile = "/run/opendeploy-root-phrase"

func (c *config) playwrightDockerRunArgs(envPairs map[string]string) []string {
	workDir := filepath.Join(c.StateDir, "playwright-work")
	args := []string{"docker", "run", "--rm", "-v", filepath.Join(c.stage(), "sessionclient") + ":/usr/local/bin/sessionclient:ro", "-v", filepath.Join(c.ScriptDir, "e2e") + ":/src:ro", "-v", workDir + ":/work", "-v", c.ResultsDir + ":/work/test-results", "-v", c.ReportDir + ":/work/playwright-report", "-w", "/work"}
	if !c.PlaywrightBaseURLSet {
		args = append(args, "--add-host", c.WebHost+":127.0.0.1", "--add-host", "host.docker.internal:host-gateway")
	}
	for _, host := range words(env("OPD_PLAYWRIGHT_ADD_HOSTS", "")) {
		args = append(args, "--add-host", host)
	}
	// The flows read the root phrase from a file. A value in the environment
	// would be part of the command line that the log records.
	if envPairs["OPD_ROOT_PHRASE_FILE"] != "" {
		args = append(args, "-v", c.RootPhraseFile+":"+playwrightRootPhraseFile+":ro")
	}
	keys := sortedKeys(envPairs)
	for _, k := range keys {
		args = append(args, "-e", k+"="+envPairs[k])
	}
	args = append(args, c.PlaywrightDockerImage, "bash", "-lc")
	return args
}

func (c *config) runPlaywrightDocker(envPairs map[string]string, command string) error {
	args := c.playwrightDockerRunArgs(envPairs)
	args = append(args, c.playwrightDockerScript(command))
	return run(args...)
}

func (c *config) runPlaywrightDockerFiltered(envPairs map[string]string, command string) error {
	args := c.playwrightDockerRunArgs(envPairs)
	args = append(args, c.playwrightDockerScript(command))
	return runFilteredOutput(args, "[opd-pw] ")
}

func (c *config) ensurePlaywrightTunnel() error {
	if err := requireCmd("ssh"); err != nil {
		return err
	}
	if c.playwrightTunnelHealthCheck() == nil {
		return nil
	}
	cmd, err := c.startSSHTunnel(c.PrimaryName, c.PlaywrightHostPort, "127.0.0.1", "443")
	if err != nil {
		return err
	}
	c.PlaywrightTunnelCmds = append(c.PlaywrightTunnelCmds, cmd)
	for i := 0; i < 30; i++ {
		if c.playwrightTunnelHealthCheck() == nil {
			return nil
		}
		time.Sleep(time.Second)
	}
	c.stopPlaywrightTunnel()
	return fmt.Errorf("primary SSH tunnel did not become healthy on 127.0.0.1:%s", c.PlaywrightHostPort)
}

func (c *config) ensurePlaywrightSecondaryTunnels() error {
	if err := requireCmd("ssh"); err != nil {
		return err
	}
	secondaryIP, err := c.vmIPv4(c.SecondaryName)
	if err != nil {
		return err
	}
	for _, port := range words(c.PlaywrightSecondaryPorts) {
		cmd, err := c.startSSHTunnel(c.SecondaryName, port, secondaryIP, port)
		if err != nil {
			return err
		}
		c.PlaywrightTunnelCmds = append(c.PlaywrightTunnelCmds, cmd)
	}
	for _, port := range words(c.PlaywrightFilteredPorts) {
		cmd, err := c.startSSHTunnel(c.PrimaryName, port, secondaryIP, port)
		if err != nil {
			return err
		}
		c.PlaywrightTunnelCmds = append(c.PlaywrightTunnelCmds, cmd)
	}
	return nil
}

func (c *config) ensurePlaywrightTLSIngressTunnel() error {
	if err := requireCmd("ssh"); err != nil {
		return err
	}
	secondaryIP, err := c.vmIPv4(c.Secondary2Name)
	if err != nil {
		return err
	}
	cmd, err := c.startSSHTunnel(c.Secondary2Name, c.PlaywrightTLSIngressPort, secondaryIP, "443")
	if err != nil {
		return err
	}
	c.PlaywrightTunnelCmds = append(c.PlaywrightTunnelCmds, cmd)
	if err := waitForLocalTunnelListener(c.PlaywrightTLSIngressPort); err != nil {
		return fmt.Errorf("TLS ingress tunnel on 127.0.0.1:%s: %w", c.PlaywrightTLSIngressPort, err)
	}
	httpCmd, err := c.startSSHTunnel(c.Secondary2Name, c.PlaywrightHTTPIngressPort, secondaryIP, "80")
	if err != nil {
		return err
	}
	c.PlaywrightTunnelCmds = append(c.PlaywrightTunnelCmds, httpCmd)
	if err := waitForLocalTunnelListener(c.PlaywrightHTTPIngressPort); err != nil {
		return fmt.Errorf("HTTP ingress tunnel on 127.0.0.1:%s: %w", c.PlaywrightHTTPIngressPort, err)
	}
	worker1IP, err := c.vmIPv4(c.SecondaryName)
	if err != nil {
		return err
	}
	// Dialled by the VM's own address, not loopback, so a literal listen
	// selector naming that address is what the DNAT rule sees.
	listenCmd, err := c.startSSHTunnel(c.SecondaryName, c.PlaywrightListenIngressPort, worker1IP, "443")
	if err != nil {
		return err
	}
	c.PlaywrightTunnelCmds = append(c.PlaywrightTunnelCmds, listenCmd)
	if err := waitForLocalTunnelListener(c.PlaywrightListenIngressPort); err != nil {
		return fmt.Errorf("listen ingress tunnel on 127.0.0.1:%s: %w", c.PlaywrightListenIngressPort, err)
	}
	return nil
}

// waitForLocalTunnelListener confirms the ssh -L listener accepts connections,
// so a bind conflict (ExitOnForwardFailure exits ssh silently) fails the run
// here rather than as an opaque test timeout later.
func waitForLocalTunnelListener(port string) error {
	var lastErr error
	for i := 0; i < 15; i++ {
		conn, err := net.DialTimeout("tcp", "127.0.0.1:"+port, time.Second)
		if err == nil {
			_ = conn.Close()
			return nil
		}
		lastErr = err
		time.Sleep(time.Second)
	}
	return fmt.Errorf("listener never became reachable: %w", lastErr)
}

func (c *config) startSSHTunnel(vm, localPort, remoteHost, remotePort string) (*exec.Cmd, error) {
	// ssh runs with ExitOnForwardFailure and dies silently when the local port
	// is taken, leaving the run to probe a port nothing answers on; a stale
	// tunnel from a killed run points at a deleted VM and fails the same way.
	if conn, err := net.DialTimeout("tcp", net.JoinHostPort("127.0.0.1", localPort), time.Second); err == nil {
		_ = conn.Close()
		return nil, fmt.Errorf("local port %s is already in use; kill the stale tunnel or service holding it before running", localPort)
	}
	home, err := os.UserHomeDir()
	if err != nil {
		return nil, err
	}
	sshConfig := filepath.Join(home, ".lima", vm, "ssh.config")
	if !fileNonEmpty(sshConfig) {
		return nil, fmt.Errorf("SSH config not found for %s: %s", vm, sshConfig)
	}
	forward := fmt.Sprintf("127.0.0.1:%s:%s:%s", localPort, remoteHost, remotePort)
	cmd := exec.Command("ssh", "-F", sshConfig, "-o", "ControlMaster=no", "-o", "ControlPath=none", "-o", "ExitOnForwardFailure=yes", "-N", "-L", forward, "lima-"+vm)
	if activeLogger != nil {
		cmd.Stdout = activeLogger.writer()
		cmd.Stderr = activeLogger.writer()
	} else {
		cmd.Stdout = os.Stdout
		cmd.Stderr = os.Stderr
	}
	if err := cmd.Start(); err != nil {
		return nil, err
	}
	return cmd, nil
}

func (c *config) playwrightTunnelHealthCheck() error {
	healthURL := "https://" + c.WebHost + ":" + c.PlaywrightHostPort + "/health"
	resolve := fmt.Sprintf("%s:%s:127.0.0.1", c.WebHost, c.PlaywrightHostPort)
	return quietRun("curl", "--noproxy", "*", "-kfsS", "--resolve", resolve, healthURL)
}

func (c *config) stopPlaywrightTunnel() {
	for _, cmd := range c.PlaywrightTunnelCmds {
		if cmd == nil || cmd.Process == nil {
			continue
		}
		_ = cmd.Process.Kill()
		_, _ = cmd.Process.Wait()
	}
	c.PlaywrightTunnelCmds = nil
}

func (c *config) waitForPlaywrightWeb() error {
	logf("Waiting for Docker Playwright access to %s", c.PlaywrightBaseURL)
	healthURL := c.PlaywrightBaseURL + "/health"
	for i := 0; i < 120; i++ {
		if quietRun(append(c.playwrightDockerBaseArgs(), "bash", "-lc", c.playwrightDockerScript("curl -kfsS "+shellQuote(healthURL)+" >/dev/null"))...) == nil {
			return nil
		}
		time.Sleep(time.Second)
	}
	_ = run(append(c.playwrightDockerBaseArgs(), "bash", "-lc", c.playwrightDockerScript("curl -kv "+shellQuote(healthURL)))...)
	return fmt.Errorf("Docker Playwright could not reach %s; set OPD_PLAYWRIGHT_BASE_URL to a Docker-reachable URL if needed", healthURL)
}

func (c *config) copyPlaywrightResults() {
	_ = os.MkdirAll(c.ResultsDir, 0o755)
	_ = os.MkdirAll(c.ReportDir, 0o755)
}

func (c *config) playwrightDockerBaseArgs() []string {
	args := []string{"docker", "run", "--rm"}
	if !c.PlaywrightBaseURLSet {
		args = append(args, "--add-host", c.WebHost+":127.0.0.1", "--add-host", "host.docker.internal:host-gateway")
	}
	for _, host := range words(env("OPD_PLAYWRIGHT_ADD_HOSTS", "")) {
		args = append(args, "--add-host", host)
	}
	args = append(args, c.PlaywrightDockerImage)
	return args
}

func (c *config) playwrightDockerScript(command string) string {
	if c.PlaywrightBaseURLSet {
		return command
	}
	proxy := fmt.Sprintf(`node -e 'const net=require("net"); const port=%s; const server=net.createServer((client)=>{const upstream=net.connect(port,"host.docker.internal"); client.pipe(upstream); upstream.pipe(client); client.on("error",()=>upstream.destroy()); upstream.on("error",()=>client.destroy());}); server.listen(443,"0.0.0.0");' &`, shellQuote(c.PlaywrightHostPort))
	return proxy + " sleep 1 && " + command
}

func (c *config) startIPv4EgressListener() error {
	script := fmt.Sprintf(`set -euo pipefail
cat > /tmp/opendeploy-ipv4-egress-listener.py <<'PY'
from http.server import BaseHTTPRequestHandler, HTTPServer

class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        body = self.client_address[0].encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, format, *args):
        pass

HTTPServer(("0.0.0.0", %d), Handler).serve_forever()
PY
if [[ -f /tmp/opendeploy-ipv4-egress-listener.pid ]]; then
  kill "$(cat /tmp/opendeploy-ipv4-egress-listener.pid)" 2>/dev/null || true
fi
nohup python3 /tmp/opendeploy-ipv4-egress-listener.py >/tmp/opendeploy-ipv4-egress-listener.log 2>&1 &
echo $! >/tmp/opendeploy-ipv4-egress-listener.pid
sleep 1
curl -fsS http://127.0.0.1:%d/ >/dev/null`, ipv4EgressListenerPort, ipv4EgressListenerPort)
	return c.vmBash(c.Secondary2Name, script)
}

// kernelChecks runs the post-flow assertions that read kernel state directly.
// They only need the workload ids the flows left in the results dir, so they
// can be rerun on a live cluster with the kernel-checks subcommand. The
// WireGuard checks come first because the last two network policy checks
// deliberately break kernel state.
func (c *config) kernelChecks() error {
	if err := c.step("wireguard transport checks", "device config, key custody, no leftover tunnels, transfer", c.wireGuardTransportChecks); err != nil {
		return err
	}
	return c.step("network policy kernel checks", "anti-spoofing, IPv4 close, drop counters, netaudit", c.networkPolicyKernelChecks)
}

func (c *config) runPlaywrightFlows() error {
	flowArgs := []string{}
	for _, flow := range strings.Split(env("FLOWS", "bootstrap-enroll-nixdocker"), ",") {
		flow = strings.TrimSpace(flow)
		if flow != "" {
			flowArgs = append(flowArgs, "flows/"+flow+".spec.js")
		}
	}
	if len(flowArgs) == 0 {
		return errors.New("no flows selected")
	}
	envFile, _ := loadShellEnvFile(c.E2EEnvFile)
	worker1IPv4, err := c.vmIPv4(c.SecondaryName)
	if err != nil {
		return err
	}
	primaryIPv4, err := c.vmIPv4(c.PrimaryName)
	if err != nil {
		return err
	}
	worker2IPv4, err := c.vmIPv4(c.Secondary2Name)
	if err != nil {
		return err
	}
	tlsIngressEnv, err := c.tlsIngressPlaywrightEnv()
	if err != nil {
		return err
	}
	nodeProfileUser, nodeProfileLimaKey, nodeProfileTestKey, err := c.prepareNodeProfileKeys()
	if err != nil {
		return err
	}
	upgradeVersion := c.UpgradeVersion
	secondaryHost := c.SecondaryName
	tlsIngressHost := c.Secondary2Name
	tlsIngressPort := c.PlaywrightTLSIngressPort
	httpIngressPort := c.PlaywrightHTTPIngressPort
	listenIngressPort := c.PlaywrightListenIngressPort
	if !c.PlaywrightBaseURLSet {
		secondaryHost = "host.docker.internal"
		tlsIngressHost = "host.docker.internal"
	} else {
		tlsIngressPort = "443"
		httpIngressPort = "80"
		listenIngressPort = "443"
		if ip, err := c.vmIPv4(c.SecondaryName); err == nil && ip != "" {
			secondaryHost = ip
		}
		if secondary2IP, secondErr := c.vmIPv4(c.Secondary2Name); secondErr == nil && secondary2IP != "" {
			tlsIngressHost = secondary2IP
		}
	}
	logf("Upgrade target version: %s", upgradeVersion)
	envPairs := map[string]string{
		"OPD_BASE_URL":                    c.PlaywrightBaseURL,
		"OPD_BACKEND_S3_ENDPOINT":         "http://" + c.SecondaryName + ":9000",
		"OPD_IGNORE_HTTPS_ERRORS":         "true",
		"OPD_SECONDARY_HOST":              secondaryHost,
		"OPD_TLS_INGRESS_HOST":            tlsIngressHost,
		"OPD_TLS_INGRESS_PORT":            tlsIngressPort,
		"OPD_HTTP_INGRESS_PORT":           httpIngressPort,
		"OPD_LISTEN_INGRESS_HOST":         secondaryHost,
		"OPD_LISTEN_INGRESS_PORT":         listenIngressPort,
		"OPD_WORKER_1_INGRESS_ADDRESS":    worker1IPv4,
		"OPD_WORKER_2_INGRESS_ADDRESS":    worker2IPv4,
		"OPD_WORKER_MACHINES_STATE":       "/work/" + workerMachinesStateFile,
		"OPD_NODE_INVITE_STATE":           "/work/test-results/" + nodeInviteStateFile,
		"OPD_IPV4_EGRESS_URL":             fmt.Sprintf("http://%s:%d/", worker2IPv4, ipv4EgressListenerPort),
		"OPD_IPV4_EGRESS_EXPECTED_SOURCE": worker1IPv4,
		"OPD_FILTERED_PORT_CLIENT_IP":     primaryIPv4,
		"OPD_PRIMARY_ADDRESS":             primaryIPv4,
		"OPD_INSTALL_VERSION":             envFile["OPD_INSTALL_VERSION"],
		"OPD_UPGRADE_VERSION":             upgradeVersion,
		"OPD_BACKUP_RESTORE":              boolString(c.BackupRestore),
		"OPD_BACKUP_RESTORE_STATE":        "/work/test-results/backup-restore.env",
		"OPD_NETPOLICY_STATE":             "/work/test-results/netpolicy.env",
		"OPD_ARCHIVE_STATE":               "/work/test-results/archive.env",
		"OPD_VOLUME_OWNER_STATE":          "/work/test-results/volume-owner.env",
		"OPD_NODE_PROFILE_STATE":          "/work/test-results/node-profile.env",
		"OPD_CONTAINER_RESOURCES_STATE":   "/work/test-results/container-resources.env",
		"OPD_NODE_PROFILE_USER":           nodeProfileUser,
		"OPD_NODE_PROFILE_LIMA_KEY":       nodeProfileLimaKey,
		"OPD_NODE_PROFILE_TEST_KEY":       nodeProfileTestKey,
		"OPENDEPLOY_GITHUB_TOKEN":         c.OpenDeployGitHubToken,
	}
	// Pin the manifest served by the fixture registry. Copying the source
	// image to the registry can change the manifest encoding and digest.
	for _, fixture := range []struct{ variable, registry, image string }{
		{"OPD_POSTGRES_IMAGE", "docker.io", c.PostgresImage},
		{"OPD_DECLARATIVE_POSTGRES_IMAGE", "ghcr.io", c.DeclarativePostgresImage},
		{"OPD_MINIO_IMAGE", "docker.io", c.MinioImage},
	} {
		ref := c.publicImage(fixture.registry, fixture.image)
		if c.repoMirrorEnabled() && !strings.Contains(ref, "@") {
			digest, err := c.vmOutput(c.RepoMirrorName, "sudo", "skopeo", "inspect", "--format", "{{.Digest}}", "docker://"+fixture.image)
			if err != nil {
				return fmt.Errorf("resolve %s manifest: %w", fixture.image, err)
			}
			ref += "@" + strings.TrimSpace(digest)
		}
		envPairs[fixture.variable] = ref
	}
	for key, value := range tlsIngressEnv {
		envPairs[key] = value
	}
	if fileNonEmpty(c.RootPhraseFile) {
		envPairs["OPD_ROOT_PHRASE_FILE"] = playwrightRootPhraseFile
	}
	for _, key := range []string{"OPD_KEEP_GOING", "OPD_TEST_TIMEOUT_MINUTES", "OPD_CASES"} {
		if value := os.Getenv(key); value != "" {
			envPairs[key] = value
		}
	}
	if err := c.step("playwright container preparation", "Docker runner and E2E dependencies", func() error {
		if err := c.substep("prepare", "output directories and Docker access", c.preparePlaywrightE2E); err != nil {
			return err
		}
		if err := c.substep("health", c.PlaywrightBaseURL+"/health", c.waitForPlaywrightWeb); err != nil {
			return err
		}
		if err := c.substep("dependencies", "npm install", func() error {
			return c.runPlaywrightDocker(envPairs, "set -euo pipefail && cp -R /src/. /work && npm install")
		}); err != nil {
			c.copyPlaywrightResults()
			return err
		}
		return nil
	}); err != nil {
		return err
	}
	defer c.stopPlaywrightTunnel()
	c.startIngressPacketCapture()
	defer c.stopIngressPacketCapture()
	testCmd := []string{"npx", "playwright", "test"}
	for _, arg := range flowArgs {
		testCmd = append(testCmd, shellQuote(arg))
	}
	if err := os.Remove(filepath.Join(c.ResultsDir, nodeInviteStateFile)); err != nil && !errors.Is(err, os.ErrNotExist) {
		return err
	}
	flowsDone := make(chan struct{})
	defer close(flowsDone)
	// The workers of an earlier run are installed already.
	if err := c.publishWorkerMachineIDs(); err != nil {
		go c.installWorkersFromInvite(flowsDone)
	}
	logf("Running Playwright flows: %s", strings.Join(flowArgs, " "))
	err = c.step("flows", strings.Join(flowArgs, " "), func() error {
		return c.runPlaywrightDockerFiltered(envPairs, "set -euo pipefail && "+strings.Join(testCmd, " "))
	})
	if err != nil {
		c.captureIngressDiagnostics()
	}
	c.copyPlaywrightResults()
	return err
}

func (c *config) backupRestore() error {
	stateFile := env("OPD_BACKUP_RESTORE_STATE_HOST", filepath.Join(c.ResultsDir, "backup-restore.env"))
	restoreInstallVersion := c.SelfVersion
	state := map[string]string{}
	if err := c.substep("load restore state", stateFile, func() error {
		loaded, err := loadShellEnvFile(stateFile)
		if err != nil {
			return fmt.Errorf("backup restore state file not found or invalid: %s: %w", stateFile, err)
		}
		for _, k := range []string{"OPD_RESTORE_S3_ACCESS_KEY_ID", "OPD_RESTORE_S3_SECRET_ACCESS_KEY", "OPD_RESTORE_S3_BUCKET", "OPD_RESTORE_S3_PATH", "OPD_RESTORE_S3_REGION", "OPD_RESTORE_S3_ENDPOINT", "OPD_RESTORE_GENESIS"} {
			if loaded[k] == "" {
				return fmt.Errorf("%s is required in %s", k, stateFile)
			}
		}
		if !fileNonEmpty(c.RootPhraseFile) {
			return fmt.Errorf("the root phrase file %s is missing", c.RootPhraseFile)
		}
		state = loaded
		return nil
	}); err != nil {
		return err
	}
	if err := c.substep("check host tools", "limactl, curl, openssl", c.requireHostTools); err != nil {
		return err
	}
	if err := c.substep("destroy source primary", "delete primary VM after Playwright verified backup replication", func() error {
		_ = c.vmQuietRun(c.PrimaryName, "sudo", "systemctl", "stop", "opendeploy-node.service")
		c.deleteVM(c.PrimaryName)
		return nil
	}); err != nil {
		return err
	}
	if err := c.substep("create replacement primary", "fresh Lima VM", func() error {
		return c.startVM(c.PrimaryName, "node")
	}); err != nil {
		return err
	}
	if err := c.substep("sync cluster hosts", "update primary/secondary/repo-mirror names after primary replacement", c.syncHostsAll); err != nil {
		return err
	}
	if err := c.substep("install test CA", c.PrimaryName, func() error {
		return c.installTestCA(c.PrimaryName)
	}); err != nil {
		return err
	}
	if err := c.substep("wait replacement systemd", c.PrimaryName, func() error {
		return c.waitForSystemd(c.PrimaryName)
	}); err != nil {
		return err
	}
	if err := c.substep("install opendeploy binary", restoreInstallVersion, func() error {
		return c.copyPrimary()
	}); err != nil {
		return err
	}
	const restoreBlocksDir, restorePhraseFile = "/tmp/opendeploy-blocks", "/tmp/opendeploy-root-phrase"
	if err := c.substep("copy backup blocks", "the block files of the bucket to "+restoreBlocksDir, func() error {
		return c.copyBackupBlocks(c.PrimaryName, state, restoreBlocksDir)
	}); err != nil {
		return err
	}
	if err := c.substep("copy root phrase file", restorePhraseFile, func() error {
		if err := run("limactl", "copy", c.RootPhraseFile, c.PrimaryName+":"+restorePhraseFile); err != nil {
			return err
		}
		return c.vmRun(c.PrimaryName, "chmod", "600", restorePhraseFile)
	}); err != nil {
		return err
	}
	if err := c.vmSudoScript(c.PrimaryName, `set -eu
trap 'rm -f /tmp/opendeploy-root-phrase' EXIT
set -- /tmp/opendeploy-blocks/physical-v1/*
[[ $# == 1 && -d $1 ]]
replace=(/opt/stage/opendeploy-node root replace-leader-identity --trusted-genesis `+shellQuote(state["OPD_RESTORE_GENESIS"])+` --phrase-file `+restorePhraseFile+`)
if output=$("${replace[@]}" --backup "$1" 2>&1); then echo 'the backup was accepted without its head' >&2; exit 1; fi
printf '%s\n' "$output"
head=$(sed -n 's/^Head block .*, core head //p' <<<"$output")
[[ $head =~ ^[0-9a-f]{64}$ ]]
"${replace[@]}" --accept-head "$head"
`); err != nil {
		return err
	}
	args, err := c.primaryArgs()
	if err != nil {
		return err
	}
	if err := c.vmRun(c.PrimaryName, args...); err != nil {
		return err
	}
	if err := c.substep("post-restore primary setup", "GitHub token and Nix build image", func() error {
		if err := c.configureGithubToken(c.PrimaryName); err != nil {
			return err
		}
		if err := c.configureNixBuild(c.PrimaryName); err != nil {
			return err
		}
		return c.configureAcmeDirectory(c.PrimaryName)
	}); err != nil {
		return err
	}
	if err := c.substep("restart restored primary", "apply post-restore setup", func() error {
		return c.vmRun(c.PrimaryName, "sudo", "systemctl", "restart", "opendeploy-node.service")
	}); err != nil {
		return err
	}
	if err := c.substep("verify restored primary", "service active, healthz OK, and opendeploy-net running", func() error {
		if err := c.waitForService(c.PrimaryName, "opendeploy-node.service"); err != nil {
			return err
		}
		if err := c.waitForHealthz(c.PrimaryName); err != nil {
			return err
		}
		return c.waitForPrimaryNetproxy(c.PrimaryName)
	}); err != nil {
		return err
	}
	return nil
}

func (c *config) vmRun(name string, args ...string) error {
	return run(append([]string{"limactl", "shell", "--tty=false", name}, args...)...)
}

func (c *config) vmQuietRun(name string, args ...string) error {
	return quietRun(append([]string{"limactl", "shell", "--tty=false", name}, args...)...)
}

func (c *config) vmOutput(name string, args ...string) (string, error) {
	return output(append([]string{"limactl", "shell", "--tty=false", name}, args...)...)
}

var nodeFingerprint = regexp.MustCompile(`^[0-9a-f]{4}(-[0-9a-f]{4}){7}$`)

// workerEnrollmentMachineID is the fingerprint of the signing key of a
// worker, which the node states in its journal at each start, ahead of
// the key itself. A machine without keys has no identity yet.
func (c *config) workerEnrollmentMachineID(name string) (string, error) {
	out, err := c.vmOutput(name, "bash", "-lc", `sudo test -f /var/lib/opendeploy/node.keys || exit 0
for _ in $(seq 60); do
  id=$(sudo journalctl -u opendeploy-node --no-pager -o cat | sed -n 's/^.*Worker identity \([0-9a-f-]*\).*$/\1/p' | tail -n 1)
  if [ -n "$id" ]; then echo "$id"; exit 0; fi
  sleep 1
done`)
	if err != nil {
		return "", err
	}
	id := strings.TrimSpace(out)
	if !nodeFingerprint.MatchString(id) {
		return "", fmt.Errorf("secondary %s has no enrollment identity: %q", name, id)
	}
	return id, nil
}

func (c *config) vmIPv4(name string) (string, error) {
	out, err := c.vmOutput(name, "hostname", "-I")
	if err != nil {
		return "", err
	}
	for _, field := range strings.Fields(out) {
		if strings.Contains(field, ".") {
			return field, nil
		}
	}
	return "", fmt.Errorf("no IPv4 address found for %s", name)
}

func (c *config) vmCombinedOutput(name string, args ...string) (string, error) {
	return combinedOutput(append([]string{"limactl", "shell", "--tty=false", name}, args...)...)
}

func (c *config) vmBash(name, script string) error {
	return c.vmRun(name, "bash", "-lc", script)
}

func (c *config) vmEnvRun(name string, envs map[string]string, script string) error {
	args := []string{"env"}
	for _, k := range sortedKeys(envs) {
		args = append(args, k+"="+envs[k])
	}
	args = append(args, "bash", "-lc", script)
	return c.vmRun(name, args...)
}

func (c *config) vmSudoScript(name, script string) error {
	return runStdin(script, "limactl", "shell", "--tty=false", name, "sudo", "bash", "-s")
}

func (c *config) vmEnvSudoScript(name string, envs map[string]string, script string) error {
	args := []string{"shell", "--tty=false", name, "sudo", "env"}
	for _, k := range sortedKeys(envs) {
		args = append(args, k+"="+envs[k])
	}
	args = append(args, "bash", "-s")
	return runStdin(script, append([]string{"limactl"}, args...)...)
}

func downloadFile(url, dst string) error {
	if fileNonEmpty(dst) {
		return nil
	}
	if err := os.MkdirAll(filepath.Dir(dst), 0o755); err != nil {
		return err
	}
	logf("Downloading %s", url)
	return run("curl", "-fL", "--retry", "3", "--retry-delay", "2", url, "-o", dst)
}

func loadShellEnvFile(path string) (map[string]string, error) {
	if !fileNonEmpty(path) {
		return map[string]string{}, os.ErrNotExist
	}
	script := "set -a; source " + shellQuote(path) + "; env -0"
	cmd := exec.Command("bash", "-lc", script)
	out, err := cmd.Output()
	if err != nil {
		return nil, err
	}
	result := map[string]string{}
	for _, part := range bytes.Split(out, []byte{0}) {
		if len(part) == 0 {
			continue
		}
		k, v, ok := bytes.Cut(part, []byte("="))
		if ok {
			result[string(k)] = string(v)
		}
	}
	return result, nil
}

func env(name, fallback string) string {
	if v := os.Getenv(name); v != "" {
		return v
	}
	return fallback
}

func envBool(name string, fallback bool) bool {
	v := strings.ToLower(os.Getenv(name))
	if v == "" {
		return fallback
	}
	return v == "true" || v == "1" || v == "yes"
}

func envInt(name string, fallback int) int {
	var out int
	if _, err := fmt.Sscanf(os.Getenv(name), "%d", &out); err == nil {
		return out
	}
	return fallback
}

func requireCmd(name string) error {
	if !cmdExists(name) {
		return fmt.Errorf("%s is required", name)
	}
	return nil
}

func cmdExists(name string) bool {
	_, err := exec.LookPath(name)
	return err == nil
}

func run(args ...string) error {
	if len(args) == 0 {
		return nil
	}
	cmd := exec.Command(args[0], args[1:]...)
	return runCommand(cmd, nil, args...)
}

func quietRun(args ...string) error {
	if len(args) == 0 {
		return nil
	}
	cmd := exec.Command(args[0], args[1:]...)
	cmd.Stdout = io.Discard
	cmd.Stderr = io.Discard
	return cmd.Run()
}

func runDir(dir string, args ...string) error {
	cmd := exec.Command(args[0], args[1:]...)
	cmd.Dir = dir
	return runCommand(cmd, nil, args...)
}

func runStdin(stdin string, args ...string) error {
	cmd := exec.Command(args[0], args[1:]...)
	cmd.Stdin = strings.NewReader(stdin)
	return runCommand(cmd, nil, args...)
}

func output(args ...string) (string, error) {
	cmd := exec.Command(args[0], args[1:]...)
	tail := newTailBuffer(16 * 1024)
	if activeLogger != nil {
		activeLogger.detail("$ %s", shellJoin(args))
		cmd.Stderr = io.MultiWriter(activeLogger.writer(), tail)
	} else {
		cmd.Stderr = io.MultiWriter(os.Stderr, tail)
	}
	out, err := cmd.Output()
	if activeLogger != nil && len(out) > 0 {
		_, _ = activeLogger.writer().Write(out)
		if out[len(out)-1] != '\n' {
			_, _ = activeLogger.writer().Write([]byte("\n"))
		}
	}
	if err != nil && activeLogger != nil {
		activeLogger.commandFailed(err, tail.String())
	}
	return string(out), err
}

// outputWithoutLog is output for a command that prints a secret: the log
// records the command line and its stderr, and no stdout.
func outputWithoutLog(args ...string) (string, error) {
	cmd := exec.Command(args[0], args[1:]...)
	tail := newTailBuffer(16 * 1024)
	if activeLogger != nil {
		activeLogger.detail("$ %s", shellJoin(args))
		cmd.Stderr = io.MultiWriter(activeLogger.writer(), tail)
	} else {
		cmd.Stderr = io.MultiWriter(os.Stderr, tail)
	}
	out, err := cmd.Output()
	if err != nil && activeLogger != nil {
		activeLogger.commandFailed(err, tail.String())
	}
	return string(out), err
}

func outputInDir(dir string, args ...string) (string, error) {
	cmd := exec.Command(args[0], args[1:]...)
	cmd.Dir = dir
	tail := newTailBuffer(16 * 1024)
	if activeLogger != nil {
		activeLogger.detail("$ %s", shellJoin(args))
		cmd.Stderr = io.MultiWriter(activeLogger.writer(), tail)
	} else {
		cmd.Stderr = io.MultiWriter(os.Stderr, tail)
	}
	out, err := cmd.Output()
	if activeLogger != nil && len(out) > 0 {
		_, _ = activeLogger.writer().Write(out)
		if out[len(out)-1] != '\n' {
			_, _ = activeLogger.writer().Write([]byte("\n"))
		}
	}
	if err != nil && activeLogger != nil {
		activeLogger.commandFailed(err, tail.String())
	}
	return string(out), err
}

func combinedOutput(args ...string) (string, error) {
	cmd := exec.Command(args[0], args[1:]...)
	if activeLogger != nil {
		activeLogger.detail("$ %s", shellJoin(args))
	}
	out, err := cmd.CombinedOutput()
	if activeLogger != nil && len(out) > 0 {
		_, _ = activeLogger.writer().Write(out)
		if out[len(out)-1] != '\n' {
			_, _ = activeLogger.writer().Write([]byte("\n"))
		}
	}
	if err != nil && activeLogger != nil {
		tail := string(out)
		if len(tail) > 16*1024 {
			tail = tail[len(tail)-16*1024:]
		}
		activeLogger.commandFailed(err, tail)
	}
	return string(out), err
}

func runFilteredOutput(args []string, prefix string) error {
	if len(args) == 0 {
		return nil
	}
	cmd := exec.Command(args[0], args[1:]...)
	tail := newTailBuffer(16 * 1024)
	if activeLogger != nil {
		activeLogger.detail("$ %s", shellJoin(args))
		writer := &filteredConsoleWriter{logger: activeLogger, tail: tail, prefix: prefix}
		cmd.Stdout = writer
		cmd.Stderr = writer
	} else {
		cmd.Stdout = os.Stdout
		cmd.Stderr = os.Stderr
	}
	err := cmd.Run()
	if err != nil && activeLogger != nil {
		activeLogger.commandFailed(err, tail.String())
	}
	return err
}

type filteredConsoleWriter struct {
	logger *runLogger
	tail   *tailBuffer
	prefix string
	buf    []byte
	mu     sync.Mutex
}

func (w *filteredConsoleWriter) Write(p []byte) (int, error) {
	w.mu.Lock()
	defer w.mu.Unlock()
	if w.logger != nil {
		_, _ = w.logger.writer().Write(p)
	}
	if w.tail != nil {
		_, _ = w.tail.Write(p)
	}
	w.buf = append(w.buf, p...)
	for {
		idx := bytes.IndexByte(w.buf, '\n')
		if idx < 0 {
			break
		}
		line := strings.TrimRight(string(w.buf[:idx]), "\r")
		w.buf = w.buf[idx+1:]
		if strings.HasPrefix(line, w.prefix) {
			fmt.Println(strings.TrimPrefix(line, w.prefix))
		}
	}
	return len(p), nil
}

func runCommand(cmd *exec.Cmd, stdin io.Reader, displayArgs ...string) error {
	if stdin != nil {
		cmd.Stdin = stdin
	}
	tail := newTailBuffer(16 * 1024)
	if activeLogger != nil {
		activeLogger.detail("$ %s", shellJoin(displayArgs))
		writer := io.MultiWriter(activeLogger.writer(), tail)
		cmd.Stdout = writer
		cmd.Stderr = writer
	} else {
		cmd.Stdout = os.Stdout
		cmd.Stderr = os.Stderr
	}
	err := cmd.Run()
	if err != nil && activeLogger != nil {
		activeLogger.commandFailed(err, tail.String())
	}
	return err
}

type tailBuffer struct {
	max int
	buf []byte
}

func newTailBuffer(maxBytes int) *tailBuffer {
	return &tailBuffer{max: maxBytes}
}

func (b *tailBuffer) Write(p []byte) (int, error) {
	b.buf = append(b.buf, p...)
	if len(b.buf) > b.max {
		b.buf = append([]byte(nil), b.buf[len(b.buf)-b.max:]...)
	}
	return len(p), nil
}

func (b *tailBuffer) String() string {
	return string(b.buf)
}

func shellJoin(args []string) string {
	quoted := make([]string, 0, len(args))
	for _, arg := range args {
		quoted = append(quoted, shellQuote(arg))
	}
	return strings.Join(quoted, " ")
}

func fileNonEmpty(path string) bool {
	st, err := os.Stat(path)
	return err == nil && st.Size() > 0
}

func isDir(path string) bool {
	st, err := os.Stat(path)
	return err == nil && st.IsDir()
}

func fileSHA256(path string) (string, error) {
	f, err := os.Open(path)
	if err != nil {
		return "", err
	}
	defer f.Close()
	h := sha256.New()
	if _, err := io.Copy(h, f); err != nil {
		return "", err
	}
	return fmt.Sprintf("%x", h.Sum(nil)), nil
}

func words(s string) []string { return strings.Fields(s) }

func wordListContains(list, want string) bool {
	for _, item := range words(list) {
		if item == want {
			return true
		}
	}
	return false
}

func boolString(v bool) string {
	if v {
		return "true"
	}
	return "false"
}

func sortedKeys(m map[string]string) []string {
	keys := make([]string, 0, len(m))
	for k := range m {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	return keys
}

func shellQuote(s string) string {
	if s == "" {
		return "''"
	}
	return "'" + strings.ReplaceAll(s, "'", "'\\''") + "'"
}

func logf(format string, args ...any) {
	if activeLogger != nil {
		activeLogger.detail(format, args...)
		return
	}
	fmt.Printf(format+"\n", args...)
}
