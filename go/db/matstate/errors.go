package matstate

import "fmt"

type CorruptReason uint8

const (
	notCorrupt CorruptReason = iota
	Checksum
	Malformed
	WrittenPages
)

func (r CorruptReason) String() string {
	switch r {
	case Checksum:
		return "does not match its checksum"
	case Malformed:
		return "does not decode"
	case WrittenPages:
		return "states pages that do not match their checksum"
	}
	panic("no reason")
}

type Corrupt struct {
	Page   uint32
	Reason CorruptReason
}

func (c *Corrupt) Error() string {
	return fmt.Sprintf("state file: page %d %s", c.Page, c.Reason)
}

type NoValidRoot struct {
	SlotA CorruptReason
	SlotB CorruptReason
}

func (e *NoValidRoot) Error() string {
	return fmt.Sprintf("state file: no valid root (slot A %s; slot B %s)", e.SlotA, e.SlotB)
}

type PageSizeMismatch struct {
	OpenedWith uint32
	RootStates uint32
}

func (e *PageSizeMismatch) Error() string {
	return fmt.Sprintf(
		"state file: opened with pages of %d bytes, and the root states %d",
		e.OpenedWith, e.RootStates,
	)
}

func ioError(err error) error {
	return fmt.Errorf("state file: %w", err)
}
