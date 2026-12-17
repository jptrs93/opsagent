package opendeployrelease

import (
	"crypto/sha256"
	"os"
	"path/filepath"
	"testing"
)

func TestImageRequiresTheSelectedLocalBinary(t *testing.T) {
	file := filepath.Join(t.TempDir(), "proxy")
	original := []byte("held proxy")
	sum := sha256.Sum256(original)
	var p Preparer
	p.Want(Release{Version: "v1", Binary: file, Sha256: sum[:]})
	if _, err := p.binary("v1"); err == nil {
		t.Fatal("accepted a missing proxy")
	}
	if err := os.WriteFile(file, original, 0600); err != nil {
		t.Fatal(err)
	}
	if _, err := p.binary("v2"); err == nil {
		t.Fatal("accepted another version")
	}
	if _, err := p.binary("v1"); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(file, []byte("changed"), 0600); err != nil {
		t.Fatal(err)
	}
	if _, err := p.binary("v1"); err == nil {
		t.Fatal("accepted a changed binary")
	}
}
