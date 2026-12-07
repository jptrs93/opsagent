package versionprovider

import (
	"context"
	"encoding/hex"
	"fmt"
	"strings"
	"sync"

	"github.com/jptrs93/opsagent/backend/apigen"
	githubrepo "github.com/jptrs93/opsagent/backend/lib/repo/github"
)

// GithubReleaseVersionProvider lists the releases of OpenDeploy from the
// GitHub API, each with the hash of its binary for each architecture.
type GithubReleaseVersionProvider struct {
	client *githubrepo.Client
	mu     sync.Mutex
	sums   map[string][]apigen.ReleaseBinary
}

func NewGithubReleaseVersionProvider(client *githubrepo.Client) *GithubReleaseVersionProvider {
	return &GithubReleaseVersionProvider{client: client, sums: map[string][]apigen.ReleaseBinary{}}
}

const sumsAsset = "sha256sums.txt"

// Releases lists the releases of repo, newest first, or the release version
// alone when it is not empty. The hashes of a release are read once: a
// release asset does not change.
func (p *GithubReleaseVersionProvider) Releases(ctx context.Context, repo, version string) ([]apigen.SoftwareReleaseInfo, error) {
	if repo == "" {
		return nil, fmt.Errorf("github release repo missing")
	}
	var releases []githubrepo.Release
	if version != "" {
		release, err := p.client.ReleaseByTag(ctx, repo, version)
		if err != nil {
			return nil, err
		}
		releases = []githubrepo.Release{*release}
	} else {
		var err error
		if releases, err = p.client.ListReleases(ctx, repo, 50); err != nil {
			return nil, err
		}
	}
	out := make([]apigen.SoftwareReleaseInfo, 0, len(releases))
	for _, r := range releases {
		label := r.Name
		if label == "" {
			label = r.TagName
		}
		binaries, err := p.binaries(ctx, r)
		if err != nil {
			return nil, fmt.Errorf("the hashes of %s: %w", r.TagName, err)
		}
		out = append(out, apigen.SoftwareReleaseInfo{Version: r.TagName, Label: label, Author: r.Author.Login, Time: r.PublishedAt, Binaries: binaries})
	}
	return out, nil
}

func (p *GithubReleaseVersionProvider) binaries(ctx context.Context, r githubrepo.Release) ([]apigen.ReleaseBinary, error) {
	p.mu.Lock()
	held, ok := p.sums[r.TagName]
	p.mu.Unlock()
	if ok {
		return held, nil
	}
	var binaries []apigen.ReleaseBinary
	for _, asset := range r.Assets {
		if asset.Name != sumsAsset {
			continue
		}
		data, err := p.client.FetchAsset(ctx, asset.URL, 64<<10)
		if err != nil {
			return nil, err
		}
		if binaries, err = ParseReleaseSums(string(data)); err != nil {
			return nil, err
		}
	}
	p.mu.Lock()
	p.sums[r.TagName] = binaries
	p.mu.Unlock()
	return binaries, nil
}

// ReleaseBinaryName is the name of the binary of a release for an
// architecture.
func ReleaseBinaryName(arch apigen.CpuArchitecture) string {
	switch arch {
	case apigen.CpuArchitecture_CPU_ARCHITECTURE_AMD64:
		return "opendeploy-linux-amd64"
	case apigen.CpuArchitecture_CPU_ARCHITECTURE_ARM64:
		return "opendeploy-linux-arm64"
	}
	return ""
}

// ParseReleaseSums reads the hashes of the binaries from a sha256sums.txt
// of lines `<hex>  <name>`, in the order of the architectures.
func ParseReleaseSums(sums string) ([]apigen.ReleaseBinary, error) {
	var out []apigen.ReleaseBinary
	for _, arch := range []apigen.CpuArchitecture{apigen.CpuArchitecture_CPU_ARCHITECTURE_AMD64, apigen.CpuArchitecture_CPU_ARCHITECTURE_ARM64} {
		for _, line := range strings.Split(sums, "\n") {
			fields := strings.Fields(line)
			if len(fields) != 2 || strings.TrimPrefix(fields[1], "*") != ReleaseBinaryName(arch) {
				continue
			}
			sum, err := hex.DecodeString(fields[0])
			if err != nil || len(sum) != 32 {
				return nil, fmt.Errorf("the hash of %s is not a SHA-256", fields[1])
			}
			out = append(out, apigen.ReleaseBinary{Architecture: arch, Sha256: sum})
			break
		}
	}
	return out, nil
}
