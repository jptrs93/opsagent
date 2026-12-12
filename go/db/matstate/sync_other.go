//go:build !linux

package matstate

import "os"

func syncData(file *os.File) error {
	return file.Sync()
}
