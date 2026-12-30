//go:build unix

package nix2container

import (
	"os"
	"path/filepath"
	"syscall"
	"testing"
	"time"

	"github.com/opencontainers/go-digest"
)

func TestIngestRefusesALayerPathThatIsAFIFOWithoutBlocking(t *testing.T) {
	store, storeDir := newStore(t)
	if err := os.Mkdir(filepath.Join(storeDir, layersName), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := syscall.Mkfifo(filepath.Join(storeDir, layersName, "layer.tar"), 0o644); err != nil {
		t.Skipf("making a FIFO: %v", err)
	}
	claimed := digest.FromString("claimed")
	image := layerPathImage(t, claimed, 4096)
	cs, record := newTarget(t)
	done := make(chan error, 1)
	go func() {
		_, err := Ingest(t.Context(), cs, store, image, record, nil)
		done <- err
	}()
	select {
	case err := <-done:
		requireRefused(t, cs, claimed, err)
	case <-time.After(10 * time.Second):
		t.Fatal("blocked on the FIFO")
	}
}
