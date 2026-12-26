package nix2container

import (
	"bytes"
	"errors"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"testing"

	"github.com/containerd/containerd/v2/core/content"
	"github.com/containerd/containerd/v2/plugins/content/local"
	"github.com/containerd/errdefs"
	"github.com/opencontainers/go-digest"
	ocispec "github.com/opencontainers/image-spec/specs-go/v1"
)

const (
	layersName = "0123456789abcdfghijklmnpqrsvwxyz-layers.json"
	layerPath  = CanonicalStoreDir + "/" + layersName + "/layer.tar"
)

func newStore(t *testing.T) (Store, string) {
	t.Helper()
	root := filepath.Join(t.TempDir(), "nix")
	storeDir := filepath.Join(root, "store")
	if err := os.MkdirAll(storeDir, 0o755); err != nil {
		t.Fatal(err)
	}
	return Store{Root: root}, storeDir
}

func layerPathImage(t *testing.T, claimed digest.Digest, size int64) *Image {
	t.Helper()
	image := &Image{Version: ImageVersion, Arch: "arm64", Layers: []Layer{{
		Digest:    claimed.String(),
		DiffIDs:   claimed.String(),
		Size:      size,
		MediaType: MediaTypeLayer,
		LayerPath: layerPath,
	}}}
	if err := image.Validate(); err != nil {
		t.Fatal(err)
	}
	return image
}

func newTarget(t *testing.T) (content.Store, *Record) {
	t.Helper()
	cs, err := local.NewStore(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	record, err := OpenRecord(filepath.Join(t.TempDir(), "verified-layers.json"))
	if err != nil {
		t.Fatal(err)
	}
	return cs, record
}

func ingest(t *testing.T, store Store, image *Image) (content.Store, error) {
	t.Helper()
	cs, record := newTarget(t)
	_, err := Ingest(t.Context(), cs, store, image, record, nil)
	return cs, err
}

func requireRefused(t *testing.T, cs content.Store, claimed digest.Digest, err error) {
	t.Helper()
	if err == nil {
		t.Fatal("ingested the layer")
	}
	if _, infoErr := cs.Info(t.Context(), claimed); !errdefs.IsNotFound(infoErr) {
		t.Fatalf("the content store holds the layer: %v", infoErr)
	}
}

func TestIngestCommitsALayerPathThatIsARegularFile(t *testing.T) {
	store, storeDir := newStore(t)
	layer := []byte("layer made by the build")
	if err := os.Mkdir(filepath.Join(storeDir, layersName), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(storeDir, layersName, "layer.tar"), layer, 0o444); err != nil {
		t.Fatal(err)
	}
	claimed := digest.FromBytes(layer)
	cs, err := ingest(t, store, layerPathImage(t, claimed, int64(len(layer))))
	if err != nil {
		t.Fatal(err)
	}
	blob, err := content.ReadBlob(t.Context(), cs, ocispec.Descriptor{Digest: claimed, Size: int64(len(layer))})
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(blob, layer) {
		t.Fatalf("committed %q", blob)
	}
}

func TestIngestRefusesALayerPathThatIsALinkOutOfTheStore(t *testing.T) {
	store, storeDir := newStore(t)
	hostFile := filepath.Join(t.TempDir(), "host-file")
	held := []byte("held by the host")
	if err := os.WriteFile(hostFile, held, 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.Mkdir(filepath.Join(storeDir, layersName), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(hostFile, filepath.Join(storeDir, layersName, "layer.tar")); err != nil {
		t.Fatal(err)
	}
	claimed := digest.FromBytes(held)
	cs, err := ingest(t, store, layerPathImage(t, claimed, int64(len(held))))
	requireRefused(t, cs, claimed, err)
}

func TestIngestRefusesALayerPathBelowALinkOutOfTheStore(t *testing.T) {
	store, storeDir := newStore(t)
	hostDir := t.TempDir()
	held := []byte("held by the host")
	if err := os.WriteFile(filepath.Join(hostDir, "layer.tar"), held, 0o600); err != nil {
		t.Fatal(err)
	}
	if err := os.Symlink(hostDir, filepath.Join(storeDir, layersName)); err != nil {
		t.Fatal(err)
	}
	claimed := digest.FromBytes(held)
	cs, err := ingest(t, store, layerPathImage(t, claimed, int64(len(held))))
	requireRefused(t, cs, claimed, err)
}

func TestIngestRefusesALayerPathThatIsADirectory(t *testing.T) {
	store, storeDir := newStore(t)
	if err := os.MkdirAll(filepath.Join(storeDir, layersName, "layer.tar"), 0o755); err != nil {
		t.Fatal(err)
	}
	claimed := digest.FromString("claimed")
	cs, err := ingest(t, store, layerPathImage(t, claimed, 4096))
	requireRefused(t, cs, claimed, err)
}

func TestIngestRefusesALayerPathThatDoesNotMatchWithoutDescribingTheFile(t *testing.T) {
	claimed := []byte("claimed by the image")
	for name, file := range map[string][]byte{
		"size":    bytes.Repeat([]byte("x"), 77777),
		"content": bytes.Repeat([]byte("x"), len(claimed)),
	} {
		t.Run(name, func(t *testing.T) {
			store, storeDir := newStore(t)
			if err := os.Mkdir(filepath.Join(storeDir, layersName), 0o755); err != nil {
				t.Fatal(err)
			}
			if err := os.WriteFile(filepath.Join(storeDir, layersName, "layer.tar"), file, 0o444); err != nil {
				t.Fatal(err)
			}
			claimedDigest := digest.FromBytes(claimed)
			cs, err := ingest(t, store, layerPathImage(t, claimedDigest, int64(len(claimed))))
			requireRefused(t, cs, claimedDigest, err)
			if !errors.Is(err, ErrLayerMismatch) {
				t.Fatalf("not a layer mismatch: %v", err)
			}
			if strings.Contains(err.Error(), digest.FromBytes(file).Encoded()) {
				t.Fatalf("the error holds the digest of the file: %v", err)
			}
			if name == "size" && strings.Contains(err.Error(), strconv.Itoa(len(file))) {
				t.Fatalf("the error holds the size of the file: %v", err)
			}
		})
	}
}
