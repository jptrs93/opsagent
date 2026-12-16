import "entities/core"

/// Proposed, and not built. See The layers of the storage in
/// docs/engineering/refining-the-engine.md.
///
/// The records of a series and its chunks. Every chunk has a root, and the
/// root of a chunk is how its blob is reached, what is known of it, and the
/// newest bytes of its data. The chunk indexes of a series are how the roots
/// of its chunks are reached.
///
/// - A series holds records. A record is a number, a key and bytes.
/// - The storage gives the number: a counter in the head of the series
/// (SeriesHead.next_number), from 1, that every record added takes the next
/// value of. A number is of one record for the life of the series, and a
/// record is read by it. It is a fact of the storage and not of what the
/// record holds: a state that is written again from its log can give its
/// records other numbers.
/// - The key is bytes of one length for the series (SeriesHead.key_length).
/// The caller gives it, and it is whatever the caller finds a record by:
/// the parts of a key one after the other, each in a form whose bytes sort
/// as the part does. The storage finds the records whose key starts with
/// given bytes. It does not keep a key to one record: two records of a
/// series can have one key, and their numbers tell them apart.
/// - The bytes are the caller's, and the storage does not read them. The key
/// and the bytes of a record together hold a byte.
/// - A record is encoded as its number as a variable-length integer, then
/// its key, then its bytes. Nothing states where the bytes start: the
/// length of the key is of the series. That form is the same in every
/// scheme, so a chunk can be written again in another scheme with its
/// records as they are. How the records are laid out in a blob is for the
/// scheme.
/// - The root of a series (SeriesRoot) is one page. It holds the state of the
/// series and the root of one chunk.
/// - The root of every other chunk (ChunkRoot) is one page of its own. A
/// chunk root is never in a list: a page holds one chunk root.
/// - A chunk index (ChunkIndex) states where chunk roots are. It is two lists
/// of page numbers: the pages of chunk roots (ChunkIndex.chunks), and the
/// pages of other chunk indexes (ChunkIndex.chunk_indexes), which state
/// where more chunk roots are.
/// - The head of a series holds one chunk index (SeriesHead.chunk_index).
/// Every other chunk index of the series is one page of its own, a chunk
/// index page.
/// - The chunk indexes of a series are a tree under the one in the head. A
/// chunk index page is in the list of one chunk index. A chunk root is in
/// the list of one chunk index, except the chunk root in the root of the
/// series, which is in none. So every chunk root of the series is reached
/// from its head, and a chunk root references no other chunk root.
/// - A chunk index page holds a reference: one of its lists is not empty. A
/// chunk index page with no reference left is removed. The chunk index of
/// the head can be empty.
/// - A chunk gets its reference when it leaves the root of the series for a
/// page of its own. The reference is removed where it is when the chunk is
/// removed.
/// - Which chunk index takes a new reference, when references move from one
/// chunk index to another, how many each holds and how deep the tree goes
/// are for an engine and are not defined here.
/// - The order of a list states nothing, and neither does which chunk index
/// holds a reference.
/// - The references in the head take room in the root of the series from the
/// newest bytes of its chunk.
/// - While a series holds a record, its root holds a chunk root. Where the
/// chunk there is removed and the series has other chunks, one of them
/// takes its place and its reference is removed.
/// - The chunk indexes are not a search tree. They find nothing by a key, and
/// a chunk has no number. The storage gives no order across the chunks of a
/// series, and no one scheme. A chunk states its scheme, and its root may
/// state a range that lets a query leave the chunk out. No rule keeps the
/// ranges of two chunks apart: a query planner sees whether they overlap.
/// A query is right with no range.
/// - An engine holds what every chunk root states in memory, and a query
/// planner walks the roots, with whatever sorted lists of its own it builds
/// from them.
/// - The blob of a chunk is in two parts, one after the other. Its older
/// bytes are in data pages of the chunk (ChunkRoot.data_ext_pages), and its
/// newest bytes are in its root (ChunkRoot.data). Either part can be
/// absent. The data pages of a chunk need not follow one another, and a
/// chunk takes as many as its blob needs.
/// - A chunk grows at its end. New bytes go to the root. When the root has no
/// room for them, the bytes of the root and the new bytes move to data
/// pages. They fill the last data page first, where it is filled in part,
/// and then take new pages. What is left after the last full page stays in
/// the root where the root has room for it, and is a data page filled in
/// part where it has not. So the one data page that can be filled in part
/// is the last, and the root can hold bytes while it is.
/// - An add does not write a full data page again. A data page that is
/// filled in part is written again, to a free page, when bytes are added to
/// it.
/// - A remove takes a record out of a chunk. How is for the scheme of the
/// chunk: one scheme leaves the bytes of the record in the blob and
/// states them dead, another can mark the record beside the blob or
/// write the blob again. What a scheme states of the removed records of a
/// chunk is in its facts, and no field of the root is of them.
/// - A chunk whose last record is removed is removed, with its root, its
/// pages and its reference in a chunk index.
/// - A chunk that is small is its root alone. A series that is small is then
/// its root alone, state and data in one page.
/// - A root is the header of its chunk. The blob has no header, and every
/// byte of it is of the scheme.
/// - A data page starts with its checksum, as every page of the file does
/// (state_file.dm). A scheme can state facts of the page after the
/// checksum, before the bytes of the blob. A data page is full when it
/// holds as many bytes of the blob as it has room for after them.
/// - What a scheme states of the parts of a blob beside that is in the root,
/// next to the list of the data pages (ChunkRoot.scheme_facts). The list
/// of the data pages is the same for every scheme, so the pages of a chunk
/// are found with no knowledge of its scheme.
/// - A reference to a root is the number of its page. The checksum of a page
/// that holds a root is part of how a root is packed into a page, and is
/// not a field here.
/// - A change to a chunk changes its root, which goes to a new page. So the
/// chunk index that references the root changes. A chunk index page that
/// changes goes to a new page, and so does each chunk index page on the
/// path from it to the head. A change to a chunk writes its root, those
/// chunk index pages and the root of the series. Each is written at the
/// next sync (state_file.dm).
/// - A root holds as many of the newest bytes as its page has room for beside
/// the rest of the root.
/// - A chunk index page is not the encoding of a ChunkIndex. Its form is
/// stated here: the checksum of the page (state_file.dm), the number of
/// references to chunk index pages in 4 bytes, the number of references to
/// chunk roots in 4 bytes, the references to chunk index pages, the
/// references to chunk roots, and zeros to the end of the page. A reference
/// is a page number in 4 bytes, and every number is little-endian. So a
/// page holds as many references as its bytes after the first 16 hold, at
/// 4 bytes each, whatever the page numbers are, and a reference that
/// changes does not change the bytes the page needs.
/// - The chunk index in the head of a series is in the encoding of its type,
/// with the rest of the root of the series.
/// - The types state the logical form of a page. How a root is packed into a
/// page is not defined. The data pages of a chunk are a list of page
/// numbers here, and a more compact form of a list is for when the format
/// is more fixed, as are variable-length integers and numbers as
/// differences from the one before.
/// The root of a series: the state of the series, with its chunk index, and
/// the root of one of its chunks.
type SeriesRoot@M {
    /// the state of the series, and where its chunks are
    head@1: type SeriesHead {
        /// the length in bytes of the key of every record of the series, as
        /// the table of the open gave it at the first write of the series
        key_length@1: u32
        /// the number that the next record of the series takes. It counts the
        /// records that were added, from 1, and no remove lowers it
        next_number@2: core.PositiveU64
        /// what the caller states of the series, as the caller gave it at its
        /// newest write of the series. The storage does not read it. Absent
        /// where the caller states nothing. In the state of a tenant it is an
        /// EntitySeriesFacts (state_content.dm)
        facts@3: ?core.NonEmptyBytes
        /// where the roots of the chunks of the series are: the chunk index
        /// that every other chunk index of the series is under. Both lists
        /// are empty while the series has no chunk but the one in its root
        chunk_index@4: ChunkIndex
    }
    /// the root of one chunk of the series. Every other chunk of the series
    /// has a reference in a chunk index. Absent while the series holds no
    /// record
    chunk@2: ?ChunkRoot
}

/// Where chunk roots of one series are: the pages of chunk roots, and the
/// pages of other chunk indexes, which state where more are. The head of a
/// series holds one chunk index. A chunk index page holds one and nothing
/// else, in the form of a chunk index page and not in the encoding of this
/// type, and is of that series alone.
type ChunkIndex@M {
    /// the number of the page of one chunk root each
    chunks@1: []u32
    /// the number of one chunk index page each, which holds a ChunkIndex
    chunk_indexes@2: []u32
}

/// How many records a series holds is not stated. It is the sum of the
/// records of its chunks, and how many were removed is the records that were
/// added (SeriesHead.next_number less 1) less that sum.
/// The root of one chunk: where its blob is, and what is known of it without
/// a read of the blob. A query chooses its chunks by these facts.
///
/// The blob is the bytes of data_ext_pages, in the order of the list,
/// followed by the bytes of data. A blob holds a byte, so one of the two is
/// present. The last page of data_ext_pages can be filled in part, whether
/// data is present or not: it holds the bytes of the blob that are in
/// neither the pages before it nor data.
///
/// The pages of a chunk are of that chunk alone. A change that adds bytes to
/// a chunk keeps its full pages. All pages of a chunk are freed together when
/// the chunk is removed.
type ChunkRoot@M {
    scheme@1: ChunkScheme
    /// how many records the chunk holds. A removed record is not counted
    records@2: core.PositiveU32
    /// the length of the blob in bytes, the bytes in data pages and the bytes
    /// in the root together, with whatever bytes the scheme leaves of removed
    /// records. It does not count the checksum of a data page or what a
    /// scheme states of a data page before the bytes of the blob
    byte_length@3: core.PositiveU64
    /// the newest bytes of the blob, which the root holds. Absent where the
    /// whole blob is in data pages
    data@4: ?core.NonEmptyBytes
    /// the numbers of the data pages, which hold the older bytes of the
    /// blob, in the order of the bytes. Every page is full but the last,
    /// which can be filled in part. Empty where the whole blob is in the root
    data_ext_pages@5: []u32
    /// what the scheme states of data and of the data pages, in a form the
    /// scheme gives. It is beside the list of the data pages and is no part
    /// of it. Absent where the scheme states nothing
    scheme_facts@6: ?core.NonEmptyBytes
    /// the range of the chunk, in a form the scheme gives. The bytes are read
    /// in the context of the scheme, which states what the range is of and
    /// how long its start and its end are. A query leaves the chunk out by
    /// it. Absent where the scheme states no range
    range@7: ?core.NonEmptyBytes
}

/// The layout of the blob of a chunk. A reader refuses a scheme it does not
/// know. A changed layout is a new case, and so is a compressed form of a
/// layout. The scheme names the layout, and the series gives the length of
/// the key.
enum ChunkScheme {
    /// the records of the chunk in the order of their numbers, one after the
    /// other, each with its length before it. The blob has no tag and no
    /// count of its records, so that records are added at its end.
    /// - A record in the blob is the length in bytes of what follows, as a
    /// variable-length integer, and then the record as every scheme holds
    /// it: its number, its key, its bytes. A record can start in one data
    /// page and end in a later one, or in the root.
    /// - A data page states, after its checksum, where its first record
    /// starts: the offset in the page of the first byte of the first record
    /// that starts in the page, as 4 bytes with the low byte first. Where no
    /// record starts in the page it states the size of a page. The bytes of
    /// the blob follow.
    /// - ChunkRoot.range is 16 bytes: the number of the first record of the
    /// chunk and of the last, each as 8 bytes with the high byte first. A
    /// remove does not change it, so it can be wider than the records the
    /// chunk holds. The ranges of two chunks of a series do not overlap.
    /// - ChunkRoot.scheme_facts is a WriteOrderedFacts
    /// - A removed record is a dead record: a record of the length it had,
    /// with the length before it as it was. Its bytes after the length are
    /// one zero byte, then the number of the record as a variable-length
    /// integer, then zero bytes to its end. A record starts with its
    /// number, which is not 0, and holds a byte after it, so a dead record
    /// is told from a record by its first byte and fits every record.
    /// - A dead record is a record for what is stated of the pages: the start
    /// of the first record of a data page, and the facts in the root. No
    /// read gives it, and no count of records holds it.
    /// - A remove moves no byte of the blob. The data pages that hold the
    /// record are written again, to free pages, and the root of the chunk
    /// changes with them. The length of the blob, the places of its other
    /// records and what the root states of its pages stay as they were.
    /// - The dead records stay in the blob until the chunk is written again
    /// without them. No rule here says when.
    WriteOrdered@1
}

/// What the scheme WriteOrdered states in the root of a chunk of its data
/// pages and of the bytes in the root. A query planner picks the pages of a
/// chunk to read by it, with no read of a page.
type WriteOrderedFacts@M {
    /// for each data page, in the order of ChunkRoot.data_ext_pages: the
    /// number of the first record that starts in the page. For a page in
    /// which no record starts, the number of the record that runs through it
    first_numbers@1: []u64
    /// the offset in ChunkRoot.data of the first byte of the first record
    /// that starts in it. The length of data where no record starts in it,
    /// and 0 where data is absent
    data_record_start@2: u32
    /// how many bytes of the blob are dead records, each with the length
    /// before it. A chunk is worth writing again without them when they are
    /// a share of its blob that frees pages
    dead_bytes@3: u64
}
