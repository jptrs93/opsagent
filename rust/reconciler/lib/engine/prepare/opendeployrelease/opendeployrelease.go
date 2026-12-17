// Package opendeployrelease builds the proxy image from the release
// selected and held by the Rust worker.
package opendeployrelease

import (
	"bytes"
	"context"
	"crypto/sha256"
	"fmt"
	"os"
	"strings"
	"sync"

	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/ctrd"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/engine/prepare/preparerlog"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/nodesoftware"
)

type Release struct {
	Version string `json:"version"`
	Binary  string `json:"binary"`
	Sha256  []byte `json:"sha256"`
}

type Preparer struct {
	mu   sync.Mutex
	held Release
}

func (p *Preparer) Want(proxy Release) {
	p.mu.Lock()
	defer p.mu.Unlock()
	p.held = proxy
}

func (p *Preparer) binary(version string) ([]byte, error) {
	p.mu.Lock()
	held := p.held
	p.mu.Unlock()
	if version == "" || held.Version != version {
		return nil, fmt.Errorf("proxy release %q is unavailable", version)
	}
	data, err := os.ReadFile(held.Binary)
	if err != nil {
		return nil, err
	}
	digest := sha256.Sum256(data)
	if !bytes.Equal(digest[:], held.Sha256) {
		return nil, fmt.Errorf("proxy release %s checksum mismatch", version)
	}
	return data, nil
}

func (p *Preparer) PrepareImage(ctx context.Context, dep *apigen.DeploymentRecord, log *preparerlog.Log) (string, apigen.ImageStatus) {
	version := dep.WorkloadVersion()
	binary, err := p.binary(version)
	if err != nil {
		log.Error("reading the local proxy release: %v", err)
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
	log.Write("imported opendeploy-net image %s for %s", resolved, version)
	return resolved, apigen.ImageStatus_IMAGE_STATUS_READY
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
