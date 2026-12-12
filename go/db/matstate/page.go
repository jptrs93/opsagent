package matstate

import "os"

type Slot uint8

const (
	SlotA Slot = iota
	SlotB
)

func (s Slot) Page() uint32 {
	return uint32(s)
}

func (s Slot) Other() Slot {
	return 1 - s
}

type PageFile struct {
	File      *os.File
	PageSize  uint32
	PageCount uint32
}

func openPageFile(path string, pageSize uint32) (PageFile, error) {
	file, err := os.OpenFile(path, os.O_RDWR, 0)
	if err != nil {
		return PageFile{}, err
	}
	info, err := file.Stat()
	if err != nil {
		file.Close()
		return PageFile{}, err
	}
	pageCount := uint32(info.Size() / int64(pageSize))
	return PageFile{File: file, PageSize: pageSize, PageCount: pageCount}, nil
}

func (f *PageFile) ReadPage(page uint32) ([]byte, error) {
	return readAtPage(f.File, f.PageSize, page, int(f.PageSize))
}

func readAtPage(file *os.File, pageSize uint32, page uint32, byteLength int) ([]byte, error) {
	bytes := make([]byte, byteLength)
	if _, err := file.ReadAt(bytes, offset(pageSize, page)); err != nil {
		return nil, ioError(err)
	}
	return bytes, nil
}

func writeAtPage(file *os.File, pageSize uint32, page uint32, bytes []byte) error {
	if _, err := file.WriteAt(bytes, offset(pageSize, page)); err != nil {
		return ioError(err)
	}
	return nil
}

func offset(pageSize uint32, page uint32) int64 {
	return int64(page) * int64(pageSize)
}
