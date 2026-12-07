// Package opendeployrelease fetches the binary of a release of OpenDeploy,
// checked against the hash the node states, for the upgrade of the agent and
// for the image of opendeploy-net, which it builds.
package opendeployrelease

import (
	"bytes"
	"context"
	"crypto/sha256"
	"fmt"
	"io"
	"os"
	"path/filepath"
	"strings"
	"sync"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/engine/ctrd"
	"github.com/jptrs93/opsagent/backend/lib/engine/prepare/preparerlog"
	"github.com/jptrs93/opsagent/backend/lib/nodesoftware"
	"github.com/jptrs93/opsagent/backend/lib/repo/github"
)

type Preparer struct {
	releasesDir string
	client      *github.Client

	mu     sync.Mutex
	hashes map[string][]byte
}

func New(releasesDir string, client *github.Client) *Preparer {
	return &Preparer{
		releasesDir: filepath.Clean(releasesDir),
		client:      client,
		hashes:      map[string][]byte{},
	}
}

// Want records the hash a release states for the binary of this
// architecture. The image of the proxy is built from a binary with that
// hash.
func (p *Preparer) Want(version string, sha256 []byte) {
	p.mu.Lock()
	defer p.mu.Unlock()
	if len(sha256) == 0 {
		delete(p.hashes, version)
		return
	}
	p.hashes[version] = sha256
}

func (p *Preparer) wanted(version string) []byte {
	p.mu.Lock()
	defer p.mu.Unlock()
	return p.hashes[version]
}

func (p *Preparer) PrepareImage(ctx context.Context, dep *apigen.DeploymentRecord, log *preparerlog.Log) (string, apigen.ImageStatus) {
	version := dep.WorkloadVersion()
	assetPath, err := p.FetchBinary(ctx, version, p.wanted(version), log.Write)
	if err != nil {
		log.Error("fetching the OpenDeploy release binary: %v", err)
		return "", apigen.ImageStatus_IMAGE_STATUS_FAILED
	}
	binary, err := os.ReadFile(assetPath)
	if err != nil {
		log.Error("reading OpenDeploy release binary: %v", err)
		return "", apigen.ImageStatus_IMAGE_STATUS_FAILED
	}

	ref := nodesoftware.NetproxyImage + ":" + imageTag(version)
	reader, err := opendeployBinaryOCI(ref, binary)
	if err != nil {
		log.Error("building opendeploy-net image: %v", err)
		return "", apigen.ImageStatus_IMAGE_STATUS_FAILED
	}
	resolved, err := ctrd.Default.Import(ctx, ctrd.ImageStream{Reader: reader, Ref: ref})
	if err != nil {
		log.Error("importing opendeploy-net image: %v", err)
		return "", apigen.ImageStatus_IMAGE_STATUS_FAILED
	}
	log.Write("imported opendeploy-net image %s from %s", resolved, assetPath)
	return resolved, apigen.ImageStatus_IMAGE_STATUS_READY
}

// BinaryPath is where the binary of a release for this architecture is
// held.
func (p *Preparer) BinaryPath(version string) (string, error) {
	ownerRepo, err := github.RepoOwnerName(nodesoftware.Repo)
	if err != nil {
		return "", fmt.Errorf("parsing repo: %w", err)
	}
	return filepath.Join(p.releasesDir, ownerRepo, version, nodesoftware.ReleaseAsset), nil
}

// FetchBinary returns the path of the binary of a release for this
// architecture whose SHA-256 is sha256, downloading it when the node does
// not hold it. With no hash, it returns a binary the node holds already and
// downloads none.
func (p *Preparer) FetchBinary(ctx context.Context, version string, sha256 []byte, logf func(string, ...any)) (string, error) {
	dstPath, err := p.BinaryPath(version)
	if err != nil {
		return "", err
	}
	unlock := p.client.LockAssetDownload()
	defer unlock()
	if len(sha256) == 0 {
		if info, err := os.Stat(dstPath); err == nil && info.Mode().Perm()&0o111 != 0 {
			logf("using the binary held for %s, which states no hash", version)
			return dstPath, nil
		}
		return "", fmt.Errorf("the release %s states no hash and the node holds no binary of it", version)
	}
	if held, err := FileSHA256(dstPath); err == nil && bytes.Equal(held, sha256) {
		logf("using the binary held for %s", version)
		return dstPath, nil
	}

	logf("fetching release %s", version)
	release, err := p.client.ReleaseByTag(ctx, nodesoftware.Repo, version)
	if err != nil {
		return "", fmt.Errorf("fetching release: %w", err)
	}
	asset := findAsset(release.Assets)
	if asset == nil {
		return "", fmt.Errorf("asset %q not found in release %s; available: %v", nodesoftware.ReleaseAsset, version, assetNames(release.Assets))
	}
	if _, err := p.prepareReleaseDir(filepath.Dir(dstPath)); err != nil {
		return "", fmt.Errorf("creating release dir: %w", err)
	}
	logf("downloading asset %s (%d bytes) to %s", asset.Name, asset.Size, dstPath)
	staged := dstPath + ".staged"
	if err := p.client.DownloadAsset(ctx, asset.URL, staged); err != nil {
		return "", fmt.Errorf("download failed: %w", err)
	}
	got, err := FileSHA256(staged)
	if err != nil {
		_ = os.Remove(staged)
		return "", err
	}
	if !bytes.Equal(got, sha256) {
		_ = os.Remove(staged)
		return "", fmt.Errorf("the binary of %s has the SHA-256 %x, and the release states %x", version, got, sha256)
	}
	if err := os.Chmod(staged, 0o755); err != nil {
		_ = os.Remove(staged)
		return "", fmt.Errorf("chmod failed: %w", err)
	}
	if err := os.Rename(staged, dstPath); err != nil {
		_ = os.Remove(staged)
		return "", err
	}
	return dstPath, nil
}

// FileSHA256 is the SHA-256 of the content of a file.
func FileSHA256(path string) ([]byte, error) {
	f, err := os.Open(path)
	if err != nil {
		return nil, err
	}
	defer f.Close()
	h := sha256.New()
	if _, err := io.Copy(h, f); err != nil {
		return nil, err
	}
	return h.Sum(nil), nil
}

// prepareReleaseDir creates the per-release download dir and keeps every new
// component traversable so non-owner runAs users can execute the artifact.
func (p *Preparer) prepareReleaseDir(dstDir string) (string, error) {
	if err := os.MkdirAll(dstDir, 0o755); err != nil {
		return "", err
	}
	for dir := dstDir; ; dir = filepath.Dir(dir) {
		if err := ensureReleaseDirMode(dir); err != nil {
			return "", err
		}
		if dir == p.releasesDir {
			break
		}
	}
	return dstDir, nil
}

func ensureReleaseDirMode(dir string) error {
	info, err := os.Stat(dir)
	if err != nil {
		return err
	}
	// Existing release dirs may be root-owned from installer-driven upgrades.
	if info.Mode().Perm()&0o755 == 0o755 {
		return nil
	}
	return os.Chmod(dir, 0o755)
}

func findAsset(assets []github.Asset) *github.Asset {
	for i := range assets {
		if assets[i].Name == nodesoftware.ReleaseAsset {
			return &assets[i]
		}
	}
	return nil
}

func assetNames(assets []github.Asset) []string {
	names := make([]string, len(assets))
	for i, asset := range assets {
		names[i] = asset.Name
	}
	return names
}

func imageTag(version string) string {
	version = strings.TrimSpace(version)
	if version == "" {
		return "unknown"
	}
	var b strings.Builder
	for _, r := range version {
		if r >= 'a' && r <= 'z' || r >= 'A' && r <= 'Z' || r >= '0' && r <= '9' || r == '.' || r == '_' || r == '-' {
			b.WriteRune(r)
		} else {
			b.WriteByte('-')
		}
	}
	if b.Len() == 0 {
		return "unknown"
	}
	return b.String()
}
