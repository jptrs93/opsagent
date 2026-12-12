package matstate

import (
	"fmt"
	"math/bits"
)

type FreePages struct {
	used      []uint64
	PageCount uint32
	FreeCount uint32
}

func newFreePages(pageCount uint32) FreePages {
	pages := FreePages{
		used:      make([]uint64, (pageCount+63)/64),
		PageCount: pageCount,
		FreeCount: pageCount,
	}
	pages.claim(SlotA.Page())
	pages.claim(SlotB.Page())
	return pages
}

func (f *FreePages) claim(page uint32) {
	if page >= f.PageCount || !f.isFree(page) {
		panic(fmt.Sprintf("page %d of %d is not free", page, f.PageCount))
	}
	f.used[page/64] |= 1 << (page % 64)
	f.FreeCount--
}

func (f *FreePages) Take(pages int) []uint32 {
	if uint32(pages) > f.FreeCount {
		panic("a take of free pages")
	}
	taken := make([]uint32, 0, pages)
	word := 0
	for len(taken) < pages {
		free := ^f.used[word]
		if free == 0 {
			word++
			continue
		}
		page := uint32(word)*64 + uint32(bits.TrailingZeros64(free))
		f.claim(page)
		taken = append(taken, page)
	}
	return taken
}

func (f *FreePages) Free(pages []uint32) {
	for _, page := range pages {
		if f.isFree(page) {
			panic(fmt.Sprintf("page %d is free already", page))
		}
		f.used[page/64] &^= 1 << (page % 64)
		f.FreeCount++
	}
}

func (f *FreePages) Grow(addedPages uint32) {
	f.PageCount += addedPages
	f.FreeCount += addedPages
	for uint32(len(f.used)) < (f.PageCount+63)/64 {
		f.used = append(f.used, 0)
	}
}

func (f *FreePages) isFree(page uint32) bool {
	return f.used[page/64]&(1<<(page%64)) == 0
}
