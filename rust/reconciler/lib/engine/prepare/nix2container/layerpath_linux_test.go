package nix2container

import (
	"os"
	"path/filepath"
	"testing"

	"github.com/opencontainers/go-digest"
)

func TestIngestRefusesALayerPathBelowALinkInsideTheStore(t *testing.T) {
	store, storeDir := newStore(t)
	const targetName = "zyxwvsrqpnmlkjihgfdcba9876543210-layers.json"
	layer := []byte("layer made by the build")
	if err := os.Mkdir(filepath.Join(storeDir, targetName), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(storeDir, targetName, "layer.tar"), layer, 0o444); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(targetName, filepath.Join(storeDir, layersName)); err != nil {
		t.Fatal(err)
	}
	claimed := digest.FromBytes(layer)
	cs, err := ingest(t, store, layerPathImage(t, claimed, int64(len(layer))))
	requireRefused(t, cs, claimed, err)
}
