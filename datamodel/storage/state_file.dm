import "entities/core"

// Proposed, and not built. See The layers of the storage in
// docs/future-work/refining-the-engine.md, which states for each point
// whether the user stated it, agreed to it, or has not confirmed it.
//
// The state file of a tenant: the minimum materialised state of the
// materialised module as an engine in Rust keeps it on disk. The log of the
// tenant is apart from it and is what makes a write durable. The state file
// is behind the log, and a start replays the blocks after the block of its
// root.
//
// - A tenant has one state file. It is a sequence of pages of one size, and
//   a page is named by its number: page n is at the offset n times the page
//   size.
// - Pages 0 and 1 are the two root slots. Every other page is the root of a
//   series, a chunk index page of a series, the root of a chunk, a data page
//   of a chunk, or free.
// - A read goes from a root slot to the root of a series, and from there to
//   the roots of its chunks. The root of a series holds the root of one
//   chunk and a chunk index, which lists the pages of other chunk roots and
//   the pages of other chunk indexes, each a page that lists more of both
//   (chunk_table.dm). The root of a chunk holds the newest bytes of its blob
//   and lists the data pages of the older bytes.
// - The storage reads nothing of what it holds. A series holds records, and
//   a record is a number that the storage gives, a key and bytes
//   (chunk_table.dm). What the caller states of the state as a whole
//   (Root.facts) and of a series (SeriesHead.facts) are bytes too. What the
//   engine of a tenant puts in them is in state_content.dm.
// - The series of a file are given at its open: a table of the id of each
//   series and the length of its key. A file is not opened with a table
//   that lacks a series it holds, or that states another length for its
//   key. A series of the table has no page until its first write.
// - The size of a page is a parameter and a field of the root. Nothing
//   depends on one size.
// - The file is written copy on write. A commit writes the data pages that
//   it fills, each to a free page and whole, and changes the roots that an
//   engine holds in memory. It writes no root. A read of a data page that
//   was written and not synced gives what was written.
// - A root of a series or of a chunk that a commit changes takes a free
//   page at that commit and is written at the next sync. Until then the root
//   is in memory alone, and a later commit changes it there and takes no
//   other page for it. So a root is written once a sync, however many
//   commits changed it.
// - A chunk index page is written as a root is. It takes a free page at the
//   commit that changes it, is in memory alone until the next sync, and is
//   written once a sync.
// - A sync writes each root and each chunk index page that changed since the
//   sync before, then the root of the newest commit to the slot that does
//   not hold the root of the sync before, and syncs the file once. A page
//   that the root of the sync before references is never written, and so a
//   page that a commit frees is not written again before the next sync.
// - A root in a slot states the pages written since the root of the sync
//   before, and a checksum of their checksums (Root.written). A crash can
//   leave the root in the file without some of its pages, and a page that
//   was not written holds what it held before, which can be a root of an
//   earlier time with a checksum that matches. So the checksum of a page of
//   its own does not tell, and the root states what its pages hold.
// - A sync whose list of pages does not fit the root slot syncs the pages
//   first, writes a root that states no pages, and syncs again.
// - An open reads both slots and leaves out a slot whose checksum does not
//   match. It takes the root with the higher root_seq when the pages that
//   root states match its checksum, and the other root when they do not.
//   The other root needs no check: its pages were whole before the first
//   page of the newer root was written.
// - The free pages are not stored. They are every page that the root does
//   not reference, which a start finds from the roots of the series, their
//   chunk index pages and the roots of the chunks, with no read of a data
//   page.
// - Every page of the file starts with a checksum of 8 bytes, of the bytes
//   of the page after it. That is a rule of the file: it holds for a root
//   slot, a page that holds a root, a chunk index page and a data page,
//   whatever the scheme of the chunk. The checksum finds a page that is
//   damaged or was written in part, and a reader chooses when it checks. It
//   does not find a page that holds what it held at an earlier time, which
//   Root.written is for. The function is not chosen.
// - A checksum in this module is of bytes of the file. None is a hash of the
//   state, and the storage computes no hash of the state. The set hash of a
//   series is among what the engine states of the series
//   (state_content.dm).
// - The elements of the state are under the state roots of the seal, which
//   are over the elements alone. Nothing of this module is under them: the
//   number of a record, the chunks it is in, their schemes and their pages
//   can change with no change to a state root.

// What a root slot holds: where each series is, and what the caller states
// of the state as a whole. The root slots are pages 0 and 1.
type Root@M {
    // counts the commits to the state, from 1. A slot holds the root of the
    // newest commit at a sync, so the numbers of the two slots need not
    // follow one another. It is apart from the number of the block, because
    // a commit can be made at the same block
    root_seq@1: core.PositiveU64
    // the format of the state file
    format@2: u32
    // the size of a page in bytes
    page_size@3: core.PositiveU32
    // what the caller states of the state as a whole, as the caller gave it
    // at the newest commit. The storage does not read it. Absent where the
    // caller states nothing. In the state of a tenant it is a StateFacts
    // (state_content.dm)
    facts@4: ?core.NonEmptyBytes
    // the series of the state that have a page, in the order of id
    series@5: []Series
    // the pages written since the root of the sync before. An open checks
    // them before it takes the root. Absent where the pages were synced
    // before the root was written, and in a root that is in no slot
    written@6: ?type WrittenPages {
        // the numbers of the pages, in the order they were written. A page
        // is in the list once
        pages@1: []u32
        // a checksum of the checksums of the pages, in the order of the
        // list: of the first 8 bytes of each page, one after the other. An
        // open reads each page, checks it against its own checksum, and
        // checks the checksums against this one
        checksum@2: u64
    }
}

// One series of the state: records that are found by a key of one length.
// A series has a page from its first write, and keeps it when it holds no
// record.
//
// The root states where the series is and nothing else of it. What changes
// with the series is in the head of the root of the series
// (SeriesRoot.head). So a root slot stays small, whatever the caller states
// of a series.
type Series {
    // the id of the series, which the table of the open gives. In the state
    // of a tenant it is the tag of a root type of the entities. A tag is of
    // one type across the core module and the reported module, so it names
    // the stream too
    id@1: u32
    // the number of the page of the root of the series, which holds a
    // SeriesRoot
    table@2: u32
}
