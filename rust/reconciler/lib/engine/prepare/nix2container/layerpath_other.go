//go:build !linux

package nix2container

import (
	"os"
	"syscall"
)

func openBeneath(root, rel string) (*os.File, error) {
	dir, err := os.OpenRoot(root)
	if err != nil {
		return nil, err
	}
	defer dir.Close()
	return dir.OpenFile(rel, os.O_RDONLY|syscall.O_NONBLOCK, 0)
}
