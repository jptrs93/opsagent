package founding

import (
	"crypto/rand"
	"errors"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
)

// NodeKeyPath is where the Rust worker reads its signing seed, relative to
// the data directory.
const NodeKeyPath = "member/signing.key"

func EstablishNodeKey(dataDir string) ([]byte, error) {
	path := filepath.Join(dataDir, NodeKeyPath)
	seed, err := os.ReadFile(path)
	if err == nil {
		if len(seed) != KeyLen {
			return nil, fmt.Errorf("%s holds %d bytes, not a signing seed", path, len(seed))
		}
		return seed, nil
	}
	if !errors.Is(err, fs.ErrNotExist) {
		return nil, err
	}
	dir := filepath.Dir(path)
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return nil, err
	}
	seed = make([]byte, KeyLen)
	rand.Read(seed)
	tmp, err := os.CreateTemp(dir, "signing.key.*")
	if err != nil {
		return nil, err
	}
	defer os.Remove(tmp.Name())
	if _, err := tmp.Write(seed); err != nil {
		tmp.Close()
		return nil, err
	}
	if err := tmp.Sync(); err != nil {
		tmp.Close()
		return nil, err
	}
	if err := tmp.Close(); err != nil {
		return nil, err
	}
	if err := os.Rename(tmp.Name(), path); err != nil {
		return nil, err
	}
	return seed, nil
}
