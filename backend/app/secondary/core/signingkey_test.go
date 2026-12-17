package core

import (
	"bytes"
	"os"
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/lib/founding"
)

func TestAWorkerStatesItsSigningKeyInTheHello(t *testing.T) {
	dir := t.TempDir()
	c := newTestCore(t, 4, filepath.Join(dir, DBName))
	defer c.store.Close()
	if c.hello().ClusterHello.Value.SigningPublicKey.Present {
		t.Fatal("the node of a primary states a signing key")
	}
	seed, err := founding.EstablishNodeKey(dir)
	if err != nil {
		t.Fatal(err)
	}
	c.signingPublicKey = founding.NodeSigningPublicKey(seed)
	hello := c.hello()
	if err := hello.Validate(); err != nil {
		t.Fatal(err)
	}
	if got := hello.ClusterHello.Value.SigningPublicKey.Value; !bytes.Equal(got, founding.NodeSigningPublicKey(seed)) {
		t.Fatalf("the hello states %x", got)
	}
}

func TestAnEvictionRemovesTheSigningKey(t *testing.T) {
	dir := t.TempDir()
	c := newTestCore(t, 4, filepath.Join(dir, DBName))
	c.cfg.DataDir = dir
	if _, err := founding.EstablishNodeKey(dir); err != nil {
		t.Fatal(err)
	}
	c.store.Close()
	c.evict(t.Context())
	if _, err := os.Stat(filepath.Join(dir, founding.NodeKeyPath)); !os.IsNotExist(err) {
		t.Fatalf("the signing key outlived the eviction: %v", err)
	}
	if !EvictedMarkerExists(dir) {
		t.Fatal("the eviction left no marker")
	}
}
