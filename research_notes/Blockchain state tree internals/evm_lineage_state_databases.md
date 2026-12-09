# EVM-lineage authenticated state trees and state databases: internals (as of December 2026)

Conventions used in these notes:

- **[vendor]** marks a number or claim that comes only from the project that built the system, with no independent reproduction found.
- **[shipped]**, **[experimental]**, **[proposed]** mark status as the cited source states it.
- "Reader's design" in the Inferences means: one writer, a binary trie over key bytes held in memory, a few million leaves, a signed root per block, pruned subtrees sent to many clients as a snapshot and then deltas.
- Everything under "Cited Findings" was read from the linked page in this research pass. Things I recall but did not verify in this pass are listed under "Gaps" and marked unverified.

## Objective: internal design of each system (tree shape, hashing, memory, disk, batching, proofs, history, numbers)

### Takeaway

Every fast system since the hexary MPT makes the same three moves: (1) serve reads from a flat key-value layer and treat the tree as a commitment-only structure, (2) store tree nodes by position (path, page id, file offset, array index) and never by hash, and (3) defer and batch hashing to once per block (or later), over a sorted or sharded set of dirty keys. The designs then split on where the inner nodes live: on disk in SSD-page-shaped groups (NOMT, Base TrieDB, MonadDb, Firewood, Carmen) or wholly in RAM because the structure was made small on purpose (SALT, QMDB, AlDBaran, Sei memiavl).

### Cited Findings

#### Baseline: Ethereum hexary Merkle Patricia Trie and why it is slow

- A hexary branch proof carries up to 15 sibling hashes per level: for a tree of 2^32 entries the EIP-7864 rationale computes one branch as `15 * 32 * log_16(2^32) = 3840` bytes, and gives the approximation `32 * (k-1) * log(N) / log(k)` for arity k; at N = 2^24 this is 768 bytes for k=2, 1152 for k=4, 1792 for k=8, 2880 for k=16 — [EIP-7864](https://eips.ethereum.org/EIPS/eip-7864)
- Worst-case MPT block witness is put at about 330 MB (30M gas spent reading one byte each of unchunked contract code) — [EIP-7864](https://eips.ethereum.org/EIPS/eip-7864)
- EIP-6800 estimates about 3 kB of witness per account access in the Patricia tree (worst case about 3x), so about 18 MB for 6,000 accesses per block, against about 200 bytes per account for Verkle — [EIP-6800](https://eips.ethereum.org/EIPS/eip-6800)
- When trie nodes are stored as independent items in a generic KV store, reading or writing one account or slot is estimated at about 50 disk operations, scaling as O(log N x log N) (tree depth times the KV store's own index depth); a page-based layout that follows the trie is estimated at about 8, or about 4 when several trie levels share a page (design-doc estimates, not benchmarks) — [triedb README (fork of base/triedb)](https://github.com/cffls/triedb)
- Paradigm reported that computing the state root took ">75% of the end to end time to seal a block" in Reth (2024) — [Reth's path to 1 gigagas](https://www.paradigm.xyz/2024/04/reth-perf)
- Reth's engine docs put the full state trie at "150GB+", which is why only touched paths are loaded per block — [reth engine tree docs, root.md](https://github.com/paradigmxyz/reth/blob/main/crates/engine/tree/docs/root.md)
- Nethermind's path-keyed "HalfPath" layout still traverses about 4 to 6 trie nodes per account lookup, each a potential disk read — [Nethermind Flat DB blog](https://nethermind.io/blog/flat-db-a-new-state-storage-architecture-in-nethermind)
- MegaETH states that updating the state root is responsible for "up to 10x" slowdown when building EVM blocks, and that MPT sparsity inflates the structure by hundreds of times over the theoretical optimum **[vendor]**; measured on an early Reth over 100,000 historical blocks, timings only in a figure — [MegaETH SALT blog](https://megaeth.com/blog-news/endgame-how-salt-breaks-the-bottleneck-thats-been-strangling-blockchains)
- Longer-term fixes Paradigm listed for the protocol itself: compute the root every T blocks, let the root trail execution by a few blocks, replace RLP+Keccak with plain concatenation and a faster hash such as BLAKE3, use a wider trie to cut IO amplification — [Reth's path to 1 gigagas](https://www.paradigm.xyz/2024/04/reth-perf)

#### Reth (Paradigm) **[shipped]**

- Tables: `PlainAccountState`, `PlainStorageState` (unhashed keys), `HashedAccounts`, `HashedStorages` (keccak keys), `AccountsTrie` keyed by nibble path (`StoredNibbles`) with value `BranchNodeCompact`, `StoragesTrie` keyed by hashed address plus nibble sub-key, plus `AccountChangeSets`/`StorageChangeSets` (value before each block's transition) and history index tables of block-number lists — [reth docs/design/database.md](https://github.com/paradigmxyz/reth/blob/main/docs/design/database.md)
- State-root computation runs apart from transaction execution, which is what lets Reth use a standard KV store with no trie-specific logic — [Reth's path to 1 gigagas](https://www.paradigm.xyz/2024/04/reth-perf)
- Prefix sets: `PrefixSetMut` collects changed keys as an unsorted `Vec<Nibbles>` with no sort or dedup on insert, plus an `all` flag meaning "every entry should be considered changed"; `freeze()` sorts and deduplicates once into an immutable `PrefixSet` whose `contains(prefix)` relies on the sorted, unique layout — [reth PrefixSetMut docs](https://reth.rs/docs/reth_trie_common/prefix_set/struct.PrefixSetMut.html)
- Engine pipeline per `newPayload` ("state root task"): (1) prewarming executes every transaction optimistically in parallel on the parent state without committing, caches what it touched and sends the touched keys as `PrefetchProofs`; (2) sequential execution sends `StateUpdate` messages and a final `FinishedStateUpdates`; (3) the state root task dedups proof targets against those already fetched so each account or slot is proven once, and hands them to a multiproof manager; (4) proofs finish out of order, so a `ProofSequencer` releases only consecutive runs; (5) a sparse trie task reveals each multiproof into a sparse trie that holds only touched paths, with everything else left as hash nodes — [root.md](https://github.com/paradigmxyz/reth/blob/main/crates/engine/tree/docs/root.md)
- Multiproof concurrency is capped at `NUM_THREADS / 2 - 2` (30 on 64 threads); excess requests queue — [root.md](https://github.com/paradigmxyz/reth/blob/main/crates/engine/tree/docs/root.md)
- Sparse trie batching: messages accumulate until the channel is empty, then one batch reveals proofs, applies storage updates and computes storage roots in parallel, then applies account updates. Hashes are computed only below `SPARSE_TRIE_INCREMENTAL_LEVEL` during the block, because "the top 2–3 levels change in almost every transaction"; the full `trie.root()` runs once after the channel closes — [root.md](https://github.com/paradigmxyz/reth/blob/main/crates/engine/tree/docs/root.md)
- v1.11.0: the sparse trie is preserved across payload validations as a cache (no rebuild per block), with pruning controls and a `memory_size` heuristic; the serial sparse trie was removed and the parallel one is always used; proofs v2 on by default; proof workers get a dedicated rayon pool; storage proofs dispatched in lexicographic order for cache locality; a state-root-task timeout falls back to sequential computation — [reth v1.11.0 release notes](https://github.com/paradigmxyz/reth/releases/tag/v1.11.0)
- v1.11.0 numbers: mean `newPayload` 42.9 ms to 32.4 ms, P90 72.4 ms to 53.1 ms, throughput 700M to 1G gas/s; hardware and workload not stated **[vendor]** — [reth v1.11.0 release notes](https://github.com/paradigmxyz/reth/releases/tag/v1.11.0)
- Current sparse-trie types: `ArenaParallelSparseTrie` ("an arena-based sparse trie whose subtries can be mutated in parallel"), `ArenaParallelismThresholds`, `TrieNodeEpoch` ("a modification epoch assigned to cached sparse trie nodes"), `DeferredDrops` ("data to be dropped after any locks are released"), `SparseStateTrie` (lazy-loaded state trie) — [reth_trie_sparse docs](https://reth.rs/docs/reth_trie_sparse/index.html)
- `--storage.v2` **[experimental]**: hashed state becomes the canonical representation and the plain state tables are dropped; changesets move to static files; history indices and tx-hash lookups move to RocksDB; needs a fresh sync. Disk at block 24,396,823: full 1.46 TB to 1.02 TB, minimal 449 GB to 224 GB, archive 2.99 TB to 2.31 TB — [reth v1.11.0 release notes](https://github.com/paradigmxyz/reth/releases/tag/v1.11.0)
- The state root task only runs when the trie input's prefix sets are empty; otherwise a legacy path is used — [reth issue #17637](https://github.com/paradigmxyz/reth/issues/17637)
- 2024 baseline: only storage tries of changed accounts were recomputed in parallel; live sync 100–200 Mgas/s — [Reth's path to 1 gigagas](https://www.paradigm.xyz/2024/04/reth-perf)

#### Ress (stateless Reth) **[shipped as opt-in, Reth v1.3.1+]**

- A fully validating stateless execution node with 14 GB of disk; per block it fetches a state witness (the Merkle proofs for accessed accounts and storage against the parent header), fetches and persists missing bytecodes, then verifies the payload and computes the new root in memory with no random disk IO — [Ress post](https://www.paradigm.xyz/2025/03/stateless-reth-nodes)
- Witnesses were made practical by leaving contract bytecode out of them; bytecode (about 10 GB on mainnet) is kept locally and fetched by hash. No witness-size numbers are given. P99 validation under 1 s per block on Holesky **[vendor]** — [Ress post](https://www.paradigm.xyz/2025/03/stateless-reth-nodes)

#### Erigon 3 **[shipped]**

- The commitment package's default variant is `hex-patricia-hashed`: "commitment based on patricia merkle tree with radix 16, with keys pre-hashed by keccak256". A `bin-patricia-hashed` variant (binary key representation) is marked experimental — [erigon-lib commitment package docs (v1.0.0, 2023)](https://pkg.go.dev/github.com/ledgerwatch/erigon-lib/commitment)
- The trie is not a stored node graph but a calculator fed by callbacks: constructors take `branchFn(prefix)`, `accountFn(plainKey, *Cell)`, `storageFn(plainKey, *Cell)`; `ProcessUpdates(plainKeys, hashedKeys, updates)` returns the root and a `map[string]BranchData` of changed branch records keyed by prefix — [commitment package docs](https://pkg.go.dev/github.com/ledgerwatch/erigon-lib/commitment)
- `BranchData` is a byte record encoded from a `bitmap`, a `touchMap` (child "modified or deleted") and an `afterMap` (child "present in the tree or not"), each a `uint16` over the 16 children; `MergeHexBranches`/`BranchMerger.Merge` combine two records with the second shadowing the first — [commitment package docs](https://pkg.go.dev/github.com/ledgerwatch/erigon-lib/commitment)
- Branch records hold plain (unhashed) account and storage keys: `ExtractPlainKeys` returns them in order and `ReplacePlainKeys(accountPlainKeys, storagePlainKeys, newData)` rewrites them — [commitment package docs](https://pkg.go.dev/github.com/ledgerwatch/erigon-lib/commitment)
- `EncodeCurrentState` / `SetState` serialise and restore the calculator's working state, so a commitment computation can stop and resume — [commitment package docs](https://pkg.go.dev/github.com/ledgerwatch/erigon-lib/commitment)
- Erigon 3 has four domains: account, storage, code, commitment (from an Erigon repository README mirrored on a fork; secondary) — [erigon fork README](https://github.com/flcl42/erigon)
- Erigon keeps flat key-value state and uses merkleisation only for commitments (third-party description) — [Polygon CDK-Erigon docs](https://docs.polygon.technology/cdk/getting-started/cdk-erigon)
- Erigon 3 vs 2: history is per transaction, not per block; most data lives in immutable segment files, with latest state and history placeable on different drives; `chaindata` (the mutable DB) is about 22 GB on an archive mainnet node and "safe to delete"; initial sync downloads "99%" of latest state and history instead of re-executing; the old `stage_hash_state` and `stage_trie` stages are folded into execution; receipts are not stored and are regenerated by re-execution — [Erigon README](https://cdn.jsdelivr.net/gh/erigontech/erigon@main/README.md)
- Domain file triple as documented by a third-party reader crate: `.kv` holds alternating sorted keys and values; `.bt` is an index whose payload is an Elias-Fano array of `.kv` byte offsets for O(log n) point lookup; `.kvei` is an existence filter for negative lookups — [erigon-seg crate docs](https://docs.rs/erigon-seg)

#### Monad / MonadDb **[shipped; mainnet]**

- "Implements a Patricia Trie … natively, both on-disk and in-memory", with its own index and no filesystem dependency; runs on regular files or directly on block devices (block devices recommended) — [MonadDb docs](https://docs.monad.xyz/monad-arch/execution/monaddb)
- Async IO through io_uring, which "avoids spawning a large number of kernel threads to handle pending I/O requests" — [MonadDb docs](https://docs.monad.xyz/monad-arch/execution/monaddb)
- Persistent (immutable) trie: "When a branch in the trie is updated, new versions of the nodes on that branch are created, and the previous version of the trie is preserved"; one writer (execution), many readers (consensus, RPC) — [MonadDb docs](https://docs.monad.xyz/monad-arch/execution/monaddb)
- Because nodes are never overwritten, writes are sequential; compaction runs "inline with updates"; history length is adjusted dynamically to the available disk — [MonadDb docs](https://docs.monad.xyz/monad-arch/execution/monaddb)
- Full nodes overwrite the oldest data when storage reaches 80% of capacity — [Monad data waterfall docs](https://docs.monad.xyz/node-ops/archive-data/data-waterfall)
- MIP-8 page storage: the storage trie stores `{page_index, page_commitment}` pairs; a page is 128 contiguous storage slots (4096 bytes); each trie leaf is a 32-byte BLAKE3 Merkle root built over the occupied slots of the page alone; keys are keccak-hashed and the trie otherwise follows MPT branch/extension/leaf rules — [MonadDb docs](https://docs.monad.xyz/monad-arch/execution/monaddb)
- "MonadDB is a database of merkle trie diffs": speculative execution of a proposed block yields a pointer to a new trie that is discarded if the block is not finalised; each trie node carries a version — [How Monad Works](https://monad.xyz/blog/how-monad-works)
- Delayed root: consensus agrees on ordering only; a proposal for block N carries the state root of block N−D with D = 3 on testnet and mainnet; "delayed merkle root validity is part of block validity"; a node whose root differs rolls back to the end of N−D−1 and re-executes — [Monad asynchronous execution docs](https://docs.monad.xyz/monad-arch/consensus/asynchronous-execution)
- A key-value cache sits above the trie: an ordered map of undecided blocks keyed by (block number, block id), and two LRU caches (accounts, storage) for finalised state. A hit costs "100s of nanoseconds" against "100s of microseconds" for a trie lookup; disabling it halved execution throughput **[vendor]** — [Category Labs KV cache post](https://www.category.xyz/blogs/designing-a-robust-key-value-cache-for-monad)
- Recommended hardware: 32 GB RAM, 2 x 2 TB SSD, 16 cores — [How Monad Works](https://monad.xyz/blog/how-monad-works)

#### MegaETH SALT **[shipped; mainnet since February 2026 per press]**

- Two tiers: a static main trie that is a "4-level complete 256-ary trie" (1 root, 256, 65,536, and 16,777,216 leaf nodes), and one bucket per leaf. Buckets start at 256 slots — [SALT repo](https://github.com/megaeth-labs/salt)
- Commitments are IPA / Pedersen vector commitments over the Bandersnatch curve (Banderwagon group), i.e. homomorphic; each key-value pair is hashed to a 32-byte value and placed in a slot — [SALT repo](https://github.com/megaeth-labs/salt)
- Buckets are open-addressing "strongly history-independent" hash tables with linear probing, where smaller keys displace larger ones on insert, so the slot layout (and so the commitment) depends only on the set of keys, not the insertion order — [SALT repo](https://github.com/megaeth-labs/salt)
- A bucket doubles when more than 80% full, in powers of two from 256 to 2^40 slots; above 256 slots it becomes 256-slot segments under its own complete 256-ary bucket tree whose root is the main-trie leaf — [SALT repo](https://github.com/megaeth-labs/salt)
- Update cost: one key costs 4 EC multiplications (bucket commitment plus three parent levels); sibling changes are batched at shared parents, so "updating 200,000 random keys" needs about 460,000 ECMuls, about 2.3 per key — [SALT repo](https://github.com/megaeth-labs/salt)
- Memory: "for up to 3 billion key-value pairs" the authentication layer needs "only a 1 GB memory footprint" **[vendor]** — [SALT repo](https://github.com/megaeth-labs/salt). The blog gives MPT about 16.8 GB for about 1.5 billion keys against SALT about 1 GB for about 4.3 billion keys, about 0.25 bytes per key **[vendor; the two data points have different key counts and no stated conditions]** — [MegaETH SALT blog](https://megaeth.com/blog-news/endgame-how-salt-breaks-the-bottleneck-thats-been-strangling-blockchains)
- One I/O to the leaf store per state update; no disk I/O for the path recomputation; commitment work is CPU-bound and scales near-linearly with cores **[vendor]** — [MegaETH SALT blog](https://megaeth.com/blog-news/endgame-how-salt-breaks-the-bottleneck-thats-been-strangling-blockchains)
- Proofs: membership = bucket slot + path + IPA proof for the bucket; non-membership = every slot in the probe sequence up to an empty slot or a slot with a lexicographically smaller key — [SALT repo](https://github.com/megaeth-labs/salt)
- Bucket capacity feeds gas: multiplier = bucket_capacity / 256, and storage gas scales with it, so crowding a bucket is priced — [MegaETH glossary](https://docs.megaeth.com/spec/reference/glossary)
- On-disk layout is not specified; the repo abstracts storage behind `StateReader` / `TrieReader` with an in-memory `RwLock<HashMap>` reference backend — [SALT repo](https://github.com/megaeth-labs/salt)

#### Avalanche Firewood **[beta; experimental C-Chain state scheme, LevelDB still default]**

- Trie nodes are stored directly in one file: "The root address of a node is simply the disk offset within the database file"; branch nodes hold their children's disk offsets; hashes do not decide location; no LSM or B-tree underneath and "compaction is not required to maintain the index" — [Firewood README](https://github.com/ava-labs/firewood)
- Allocation: "Storage is divided into 23 predefined area sizes from 16 bytes to 16MB" (16, 32, 64, 96, 128, 256, 512, 768, 1024 bytes, then powers of two from 2 KB to 16 MB). A stored area is `[AreaIndex:1][AreaType:1][NodeData:n]`; a free area holds a varint pointer to the next free area of its class. Allocation pops the class's free-list head, else bumps the end of file; the waste (class size minus node size) is recorded as a metric — [Firewood alloc.rs](https://github.com/ava-labs/firewood/blob/main/storage/src/nodestore/alloc.rs)
- Revisions: each commit makes a new root that shares unchanged subtrees; nodes made obsolete by a revision go on a future-delete log held in memory and on disk, and return to the free lists when that revision expires. Recoverability comes from "not referencing the new nodes in a new revision before they are flushed to disk". Archival mode keeps roots in a `RootStore` — [Firewood README](https://github.com/ava-labs/firewood)
- Node store states: `Committed` -> `Mutable<Propose>` -> `ImmutableProposal` (hashing and address assignment happen at this conversion) -> `Committed`; proposals chain on a parent proposal or a committed revision and are re-parented on commit; a `Reconstructed` read-only view computes its root lazily and pins its base revision against reaping — [Firewood nodestore/mod.rs](https://github.com/ava-labs/firewood/blob/main/storage/src/nodestore/mod.rs)
- A commit succeeding "does not guarantee that the state has been persisted"; a bounded number of committed revisions may be ahead of the last persisted one — [Firewood README](https://github.com/ava-labs/firewood)
- Hash scheme is chosen per database: SHA-256 (MerkleDB-compatible) or Keccak-256 with Ethereum account handling "at the cost of some performance"; in Ethereum mode an account is a node of the one trie at a set depth and the storage-root value inside the account RLP is not used for hashing — [Firewood README](https://github.com/ava-labs/firewood)
- Native key proofs, range proofs ("can be validated independently of an actual database") and change proofs (all changes between two revisions) — [Firewood README](https://github.com/ava-labs/firewood)
- Status on the C-Chain: experimental scheme (`"state-scheme": "firewood"`), stores only the EVM state trie (blocks stay in LevelDB/PebbleDB), and a Firewood C-Chain node cannot state sync and must execute from genesis. No benchmark numbers on the docs page — [Avalanche Firewood docs](https://docs.avax.network/docs/nodes/architecture/execution/firewood)
- Archival C-Chain node about 3 TB with Firewood against about 16 TB with LevelDB **[vendor; from a search excerpt of the page]** — [Avalanche primary-network Firewood page](https://docs.avax.network/docs/primary-network/firewood)

#### NOMT (Thrum) **[shipped as a library; crate 1.0.x]**

- "A novel binary Merkle trie and DB" with a many-readers, one-writer API; one live `Session` at a time. Two stores: **Beatree**, a B-tree variant for raw key-values tuned for random access and high-entropy keys, and **Bitbox**, an on-disk hash table of trie pages. io_uring on Linux — [NOMT README](https://github.com/thrumdev/nomt)
- Node kinds (all 256-bit): internal = hash of the two children with MSB set to 0; leaf = hash of (256-bit key path, value hash) with MSB set to 1; terminator = all zeros, standing for an empty subtree at any height. All lookup paths are 256 bits — [nomt-core trie docs](https://docs.rs/nomt-core/latest/nomt_core/trie/index.html)
- Page tree: "a tree of pages with branching factor 2^6 and a maximum depth of 42"; a page id is the list of child indices (0..63) from the root page, also representable in 256 bits by repeatedly shifting left 6 bits, adding the child index and adding 1 — [nomt-core page_id docs](https://docs.rs/nomt-core/latest/nomt_core/page_id/index.html)
- Page content as described in the design post that NOMT derives from: "Nodes are stored in pages of 126 nodes" of 32 bytes each plus a 32-byte page identifier = 4064 bytes, "just 32 bytes shy of 4096". The pages a key needs are a pure function of the key, so they can be prefetched in parallel ("No hopping around") — [Nearly Optimal State Merklization in Polkadot-SDK](https://www.rob.tech/blog/nearly-optimal-polkadot-merklization/)
- Bitbox probing: triangular probing (bucket count a power of two) chosen over 3-ary cuckoo and Robin Hood; with meta-data bits held in memory it averages under 2 probes for a present key and under 1 for an absent key at 0.9 load with 4 or more meta-bits; an insert or delete is a single page write — [NOMT design decisions note](https://hackmd.io/wL-w03mWSMCpu9_C1JKa0A)
- The hash table is sized by the operator at creation with no online resize; each bucket is a preallocated 4 KB page (about 1.45 billion buckets, about 5.5 TB, estimated for a 2^32-account run) — [NOMT design decisions note](https://hackmd.io/wL-w03mWSMCpu9_C1JKa0A); [NOMT issue #611](https://github.com/thrumdev/nomt/issues/611)
- mmap was rejected (no control over eviction and flush timing, weak error handling, TLB shootdowns, single-threaded eviction); io_uring chosen over linux-aio and SPDK; a WAL records flat key-value updates and page diffs — [NOMT design decisions note](https://hackmd.io/wL-w03mWSMCpu9_C1JKa0A)
- Update and commit are split: `update` returns a set of page diffs and can build on a previous set (short-lived forks); `commit` writes page diffs and key-value changes. The crate exposes `Overlay` ("an in-memory overlay of merkle tree and b-tree changes"), `WitnessMode` and `Witness` ("for proving the correctness of state trie retrievals and updates") — [NOMT design decisions note](https://hackmd.io/wL-w03mWSMCpu9_C1JKa0A); [nomt crate docs](https://docs.rs/nomt/latest/nomt/)
- A 2024 talk describes Bitbox as keeping the top 4 levels of the page tree in memory (secondary: search excerpt of the slides; may not match current code) — [NOMT Sub0 talk slides](https://hackmd.io/@Xo-wxO7bQkKidH1LrqACsw/rkG0lmjWyg)
- Numbers: "over 75K transfers per second" (2 reads + 2 writes each) on one consumer SSD **[vendor]** — [NOMT README](https://github.com/thrumdev/nomt). Third-party run on AWS i3en.metal (96 vCPU, 768 GB, 8 SSD RAID0): about 81k transfers/s at 4M accounts with mean read latency 56 µs; 16K–18.5K transfers/s at 2^32 accounts; maintainer's own machines "high 30k to low 40k TPS" — [NOMT issue #611](https://github.com/thrumdev/nomt/issues/611)

#### QMDB (LayerZero) **[shipped as a library; paper claims partly extrapolated]**

- Append-only entries grouped into **twigs**: a twig is a fixed-depth Merkle subtree over 2048 entries; in RAM a full twig is its 32-byte root plus a 2048-bit (256-byte) `ActiveBits` bitmap = 288 bytes, standing in for at least 256 KB of entries and inner nodes — [QMDB paper v3](https://arxiv.org/html/2501.05262v3)
- Twig states: Fresh (under 2048 entries, in DRAM, exactly one per shard), Full (flushed to SSD in one sequential write, root in DRAM), Inactive (no active entries), Pruned (replaced by its hash). Upper nodes holding only pruned twigs are pruned recursively — [QMDB paper v3](https://arxiv.org/html/2501.05262v3)
- Upper tree nodes are never written to disk: on start they are rebuilt from the twig roots. For 2^30 entries: about 2^19 twigs x 288 bytes plus about 2^19 upper nodes x 32 bytes, "totaling around 160 megabytes" — [QMDB paper v3](https://arxiv.org/html/2501.05262v3)
- Entry fields: Id (8 B), Version (8 B), Key, Value, NextKey, OldId, OldNextKeyId. `NextKey` forms a sorted linked list across the unordered log, so an exclusion proof is an inclusion proof of the predecessor entry with Key < K < NextKey; `OldId`/`OldNextKeyId` chain back through history for proofs at an older height — [QMDB paper v3](https://arxiv.org/html/2501.05262v3)
- Indexer (key to file offset): in-memory variant about 15.4 bytes of DRAM per key (9 bytes of key hash, 6-byte offset, overhead; B-tree maps sharded on the first two bytes); "hybrid" variant about 2.3 bytes per entry (about 3 at 1B entries, 2.2 at 15B) by keeping the map in immutable SSD files with an in-memory overlay, at the cost of one extra SSD read per lookup — [QMDB paper v3](https://arxiv.org/html/2501.05262v3)
- The headline "2.3 bytes per entry" in the abstract is therefore the hybrid-indexer figure, and "one SSD read per state access" is the in-memory-indexer figure — [QMDB abstract](https://arxiv.org/abs/2501.05262); [QMDB paper v3](https://arxiv.org/html/2501.05262v3)
- Compaction: a worker re-appends old live entries to the fresh twig so old twigs go inactive and can be pruned; it must be deterministic because the append position is part of the committed structure — [QMDB paper v3](https://arxiv.org/html/2501.05262v3)
- Pipeline: prefetch -> update -> flush across shards split by the top key-hash bits; the prefetcher for block N cannot start until the updater has finished block N−1 — [QMDB paper v3](https://arxiv.org/html/2501.05262v3)
- Numbers **[vendor]**: 601K updates/s at 6B entries on AWS c7gd.metal (6x an unsharded default-parameter RocksDB); 2.28M updates/s on i8g.metal-24xl (96 cores, 6 SSDs RAID0) after 14B entries; on a roughly US$540 mini PC 150K updates/s up to 1B entries and 63K at 15B with the hybrid indexer; against NOMT 4x at 4M keys and 8x at 256M and 4096M keys; read latency 30.7 µs against 55.9 µs — [QMDB paper v3](https://arxiv.org/html/2501.05262v3)
- Limits the paper itself states: evaluation "preliminary"; NOMT was a pre-release and a definitive comparison is "impossible at this point"; the tested QMDB had no direct I/O or io_uring; RAID0 stood in for a single fast SSD; the RocksDB baseline may not be tuned; spatial and temporal locality are not preserved; reorgs are left to a buffering layer above; 280B entries is extrapolated, with experiments to 15B — [QMDB paper v3](https://arxiv.org/html/2501.05262v3)
- Outside criticism: AlDBaran's authors claim "at least ten times faster" than QMDB on an identical machine configuration and note QMDB's 21 external dependencies against their 3 **[vendor, competing]** — [AlDBaran paper](https://arxiv.org/html/2508.10493v1)

#### Sonic (Fantom) LiveDB / ArchiveDB **[shipped]**

- LiveDB holds only the latest block's state for validators and observers; ArchiveDB holds all historical states — [Sonic database storage docs](https://docs.soniclabs.com/technology/database-storage); [Efficient Forkless Blockchain Databases](https://arxiv.org/html/2508.20686v1)
- LiveDB persistence: nodes are flattened into file-mapped arrays, "organized into distinct files based on their type: inner, branch, leaf" because each type has a fixed size; file position = id x record size (a seek, no key search); child references are 6-byte indices in place of 32-byte hashes; hashes live in separate files; freed ids go on a free list and are reused before a file grows — [A Fast Ethereum-Compatible Forkless Database](https://arxiv.org/html/2512.04735v1)
- Hashing is lazy and dirty-flag driven: commit walks only dirty subtrees bottom-up, and hashes are computed only when a root is needed, which "can even be performed asynchronously to block processing". RLP is used only to hash, never to store — [A Fast Ethereum-Compatible Forkless Database](https://arxiv.org/html/2512.04735v1)
- Pruning is intrinsic in LiveDB: updates overwrite in place, which is safe because the chain does not fork. An LRU node cache is the largest memory consumer; evicted nodes go to a write buffer sorted by file index and flushed in batches by another thread; a separate state cache answers key-value reads — [A Fast Ethereum-Compatible Forkless Database](https://arxiv.org/html/2512.04735v1)
- ArchiveDB: nodes are frozen at block boundaries; frozen nodes are copied on write and unfrozen ones are changed in place; hashes are copied from LiveDB, not recomputed; recovery uses two-phase checkpoints and truncates files back to the last checkpoint — [A Fast Ethereum-Compatible Forkless Database](https://arxiv.org/html/2512.04735v1)
- Numbers (32 vCPU, 128 GB RAM, NVMe, about 34M blocks) **[vendor]**: LiveDB 27 GB and ArchiveDB 730 GB against over 2 TB for Geth; about 1,479 tx/s against about 165 tx/s at block 17M; full sync about 22 hours against over six days — [A Fast Ethereum-Compatible Forkless Database](https://arxiv.org/html/2512.04735v1)
- SonicDB S6 (2026): a Rust Verkle-trie database with the same live/archive split; occupancy-aware node specialisations chosen by a dynamic program cut live storage by 97.8%, delta nodes that store only changed slots cut archive storage by 95%, and batched updates with multi-threaded commitment and cached Pedersen values give 3.2x the throughput of a persistent Geth Verkle baseline **[vendor]** — [SonicDB S6 abstract](https://arxiv.org/abs/2604.06579)

#### Ethereum: EIP-7864 unified binary tree **[proposed; Draft]** and EIP-6800 Verkle **[Stagnant]**

- EIP-7864 key = 31-byte stem + 1-byte subindex; keys sharing a stem form a group of 256 values. Node types: `InternalNode(left_hash, right_hash)`, `StemNode(stem, left_hash, right_hash)` over a 256-leaf subtree, `LeafNode(value)`, `EmptyNode` — [EIP-7864](https://eips.ethereum.org/EIPS/eip-7864)
- Hashing rules: `hash([0x00]*64) = [0x00]*32` (an empty pair hashes to zero at no cost), `internal = hash(left || right)`, `stem_node = hash(stem || 0x00 || hash(left || right))`, `leaf = hash(value)`; inputs are always 32 or 64 bytes — [EIP-7864](https://eips.ethereum.org/EIPS/eip-7864)
- No extension nodes: inserting a stem creates only as many internal nodes as are needed to separate it from stems sharing a prefix, so depth is about log2(number of stems), not 248 — [EIP-7864](https://eips.ethereum.org/EIPS/eip-7864)
- Layout for locality: account basic data (version, code size, nonce, balance packed in one 32-byte leaf), code hash, the first storage slots and the first code chunks share the account's stem; code is split into 31-byte chunks; later storage slots are grouped 256 to a stem — [EIP-7864](https://eips.ethereum.org/EIPS/eip-7864)
- Hash function is open: BLAKE3 is a placeholder ("Do not assume BLAKE3 is a final decision"); candidates are BLAKE3 (fast out of circuit), Keccak (already used, poor in circuit), Poseidon2 (best in circuit, security analysis ongoing, needs a field and a 32-byte encoding) — [EIP-7864](https://eips.ethereum.org/EIPS/eip-7864)
- Why binary and hash-only over Verkle: Verkle "relies on elliptic curves that aren't post-quantum secure"; a shallow hash tree reduces the hashing load in proving systems, where hashing is "currently a throughput bottleneck on commodity hardware" — [EIP-7864](https://eips.ethereum.org/EIPS/eip-7864)
- Keys must be hashed to keep the tree balanced: raw addresses would let 21,000-gas transfers to chosen addresses build long branches; a non-sparse tree was preferred to avoid extension-node rules; sync for the binary tree and loss of per-account storage iteration were raised as unsolved by a Geth developer (thread of January–February 2025) — [EIP-7864 discussion](https://ethereum-magicians.org/t/eip-7864-ethereum-state-using-a-unified-binary-tree/22611)
- EIP-6800 Verkle: width 256, 31-byte stems, extension-and-suffix nodes with two sub-commitments C1 and C2, Pedersen commitments on Bandersnatch, keys from a Pedersen hash of address and tree index. Status **Stagnant** — [EIP-6800](https://eips.ethereum.org/EIPS/eip-6800)
- Estimated block witness at 5,000 keys: Verkle about 0.8 MB, binary Merkle about 2.6 MB, MPT "tens of megabytes" (academic estimate; its binary-tree SNARK prototype used Poseidon and was inconclusive) — [Towards Stateless Clients in Ethereum](https://arxiv.org/html/2504.14069v1)
- No source found showing EIP-7864 scheduled for a fork, and no decision on the hash function, as of the searches run in December 2026 — [EIP-7864](https://eips.ethereum.org/EIPS/eip-7864)

#### Newer or adjacent systems (2025–2026)

- **Nethermind Flat DB [shipped; default in 2.0.0]**: seven RocksDB columns (Metadata, Account, Storage, StateTopNodes, StateNodes, StorageNodes, FallbackNodes); top-level trie nodes get their own column to cut compaction pressure and raise cache hits; flat keys use 20 bytes of the hashed address. The trie is kept only for root computation. In-memory layers: per-block snapshots plus compacted snapshots whose size is the largest power of two dividing the block number, capped at 32, so about 7 layers cover 128 blocks; compacted snapshots are persisted in the background. About 20% more MGas/s than HalfPath, 40% under stress **[vendor]**; a `TrieNodeCache` and `TrieNodeWarmer` are needed or the gain mostly disappears — [Nethermind Flat DB blog](https://nethermind.io/blog/flat-db-a-new-state-storage-architecture-in-nethermind)
- **Base TrieDB [design spec with code; no production claim]**: 4 KB pages with an 8-byte snapshot id; pages 0 and 1 are alternating root pages (the larger snapshot id wins after fsync, so no WAL); subtrie pages are slotted pages (1-byte cell count, 3-byte pointers of 12-bit offset + 12-bit size, cells written from the page end, up to 255 cells). A branch child slot is a 33-byte hash plus a 4-byte location, where 1–255 means a cell in the same page and larger values a page number. Copy-on-write with an orphan-page list that is itself copy-on-write. Compact custom encoding on disk; RLP only for hashing — [triedb README (fork of base/triedb)](https://github.com/cffls/triedb)
- **AlDBaran [research prototype]**: a sparse binary Merkle tree wholly in memory with snapshots as the only persistence. See the answers below for layout and numbers — [AlDBaran paper](https://arxiv.org/html/2508.10493v1)
- **Sei [partly shipped]**: current SeiDB splits state commitment (memiavl: an in-memory IAVL tree with a WAL and periodic tree snapshots) from state storage (a read-optimised store for history) — [Sei storage-layer post](https://blog.sei.io/research-scaling-the-evm-from-first-principles-reimagining-the-storage-layer/). Giga's plan removes the Merkle tree from the hot path: a flat LSM key-value store, hot state in RAM, a homomorphic lattice hash (LtHash) over each block's write log attested by a two-thirds quorum in a later block, and per-block "Block Update Digests" for proofs. FlatKV and LtHash are a later phase, operator-gated and off by default; first Giga storage pieces shipped in v6.6 (4 August 2026) — [Sei Giga docs](https://docs.sei.io/learn/sei-giga)
- **Besu Bonsai [shipped]**: stores leaf values in a trie log separate from the branches, and stores nodes by location, not by hash, so old branches are pruned inherently — [Besu data storage formats](https://besu.hyperledger.org/public-networks/concepts/data-storage-formats)
- **bonsai-trie (Starknet / Madara)**: a key-value store over a Starknet-compatible Merkle trie, modelled on Besu's Bonsai — [bonsai-trie repo](https://github.com/massalabs/bonsai-trie)

### Inferences

- NOMT's page is a rootless subtree of depth 6: 2 + 4 + 8 + 16 + 32 + 64 = 126 nodes, and 64 child pages matches the page tree's branching factor of 2^6. The root of each subtree lives in the parent page, which is why the page is "rootless". (Derived from the 126-node figure and the 2^6 branching factor in the two cited sources; neither states "depth 6" in words.)
- SALT's "1 GB" is consistent with 16.8 million leaf commitments at about 64 bytes each (1.07 GB); the inner three levels (65,793 nodes) are negligible. The cost per key is small because the unit of authentication is a bucket of hundreds of keys, not a key.
- QMDB's Merkle state in RAM is about 0.15 bytes per entry (160 MB per 2^30 entries); the rest of its memory figure is the key index, not the tree. The "2.3 bytes" headline mixes the two.
- For the reader's design, a few million leaves in a path-compressed binary trie need on the order of one inner node per leaf. At 32 bytes of hash per inner node that is roughly 100–200 MB for 4 million leaves, so a 10 GB heap estimate is dominated by leaf bodies, pointers, allocator overhead and per-client scope, not by hashes. The systems above suggest attacking those (arrays and indices in place of pointers, leaf bodies outside the tree) before the hashes.
- Erigon and Reth store only branch records, keyed by path prefix, and take leaf data from the flat tables through callbacks or cursors. The commitment is then a derived index that can be dropped and rebuilt, which matches how the reader's system already treats its tree.

### Gaps

- Erigon: I could not fetch the current `HexPatriciaHashed` source or docs.erigon.tech. Unverified recollection: the calculator holds a fixed grid of cells (rows by 16 columns) and folds/unfolds rows along the current key, processes updates sorted by hashed key, and in snapshot files replaces plain keys in branch records with short file offsets to shrink the commitment domain. The package docs I did read are from 2023 (v1.0.0).
- Reth: the meaning of `BranchNodeCompact` (state/tree/hash masks, hashes only for children that are themselves stored) and how the trie walker uses a prefix set to skip unchanged subtrees and reuse stored hashes were not on the pages fetched; this is my unverified understanding. The depth split of the parallel sparse trie (upper subtrie and lower subtries) and the value of `SPARSE_TRIE_INCREMENTAL_LEVEL` were not found.
- MonadDb: no source found for the on-disk node format, the allocator (chunk lists), how many upper trie levels are held in memory, or node-cache sizing. The docs say only that the trie exists "both on-disk and in-memory". No independent throughput numbers.
- SALT: the hash that maps a key to a bucket, the on-disk bucket layout, and witness sizes are not in the repo README or blog. A BlockSec audit exists but was not read.
- Firewood: no benchmark numbers on any page read; io_uring use, cache design and default revision count not found. The README read says beta; a search excerpt of the same repo said alpha, so the label changed recently.
- NOMT: Beatree's node layout, the page cache, commit parallelism and the multiproof encoding were not on the pages fetched. The original design post (Sovereign) could not be fetched (TLS error). The design note mentions a RocksDB WAL hook, which predates Beatree and may be stale.
- Carmen: the two arXiv papers describe LiveDB and ArchiveDB without naming Carmen; I did not confirm that the Carmen repository is the same code. Record sizes per node type are not given.
- EIP-7864: no measured witness sizes for the binary tree, no out-of-circuit hash benchmarks, and no fork scheduling were found. Whether Verkle is formally dropped is not stated in any primary source read; EIP-6800 is "Stagnant".
- Ress witness sizes: the post gives none.

## Which designs keep the whole authentication structure in RAM and leave only values on disk? Bytes per entry and layout?

### Takeaway

SALT, QMDB, AlDBaran and Sei's memiavl keep every inner node in RAM; they get there by making the unit of authentication coarse (a bucket of 256+ slots, a twig of 2048 entries) or by accepting RAM proportional to state. Reported costs run from about 0.15–0.25 bytes per key for the Merkle part (SALT, QMDB twigs) up to tens of bytes when a key index is included.

### Cited Findings

- SALT: fixed complete 256-ary tree of 4 levels with about 16.8 million commitments held in memory; about 1 GB for 3 billion (repo) or 4.3 billion (blog) keys, about 0.25 bytes per key **[vendor]**; values in on-disk buckets, one I/O per update — [SALT repo](https://github.com/megaeth-labs/salt); [MegaETH SALT blog](https://megaeth.com/blog-news/endgame-how-salt-breaks-the-bottleneck-thats-been-strangling-blockchains)
- QMDB: 288 bytes per 2048-entry twig (32-byte root + 256-byte active bitmap) plus 32 bytes per upper node, about 160 MB per 2^30 entries; upper nodes never persisted and rebuilt from twig roots on start; the key index adds 15.4 bytes per key in memory or about 2.3 bytes with the hybrid on-SSD index — [QMDB paper v3](https://arxiv.org/html/2501.05262v3)
- AlDBaran: nodes come from two slab allocators per instance (one for inner nodes, one for leaves); the tree is "flattened in memory, meaning that siblings' locations can be computed with pointer arithmetic"; leaf keys and values are not inline but in an append-only journal that leaves point into by offset; the fixed upper levels are never instantiated as objects; proof entries pack into 64 bits; tested on a machine with 1,536 GB of RAM at 1–8 billion keys — [AlDBaran paper](https://arxiv.org/html/2508.10493v1)
- Sei memiavl: the commitment tree is in memory, persisted by a WAL and periodic tree snapshots; validators keep only latest state in memory — [Sei storage-layer post](https://blog.sei.io/research-scaling-the-evm-from-first-principles-reimagining-the-storage-layer/)
- Partial-RAM designs: Reth keeps a sparse trie of recently touched paths across blocks as a cache with pruning and a memory-size heuristic — [reth v1.11.0 release notes](https://github.com/paradigmxyz/reth/releases/tag/v1.11.0); NOMT holds hash-table meta-bits in memory so most probes need no disk read — [NOMT design decisions note](https://hackmd.io/wL-w03mWSMCpu9_C1JKa0A); Nethermind gives the top trie levels their own column to keep them cached — [Nethermind Flat DB blog](https://nethermind.io/blog/flat-db-a-new-state-storage-architecture-in-nethermind); Sonic LiveDB uses an LRU node cache over file-mapped arrays — [A Fast Ethereum-Compatible Forkless Database](https://arxiv.org/html/2512.04735v1)
- Index-not-pointer layouts: Sonic uses 6-byte node ids with position = id x record size and one file per node type — [A Fast Ethereum-Compatible Forkless Database](https://arxiv.org/html/2512.04735v1); Base TrieDB uses a 4-byte location per child where small values mean "cell in this page" — [triedb README](https://github.com/cffls/triedb); Firewood uses file offsets — [Firewood README](https://github.com/ava-labs/firewood)

### Inferences

- Three layout patterns recur and all translate to Go without unsafe tricks: (a) typed arenas, one slice per node kind with fixed-size records and integer ids (Sonic, AlDBaran's slabs, Reth's arena sparse trie); (b) leaf bodies kept out of the tree, behind an offset or handle (AlDBaran's journal, QMDB's entry log, NOMT's Beatree); (c) implicit addressing for the dense top of the tree so the first levels cost no pointers at all (AlDBaran's fixed upper levels, SALT's complete tree). Pattern (a) also removes per-node GC scanning cost in Go, since slices of pointer-free structs are not traced.
- Coarse leaves are the cheapest memory trick: authenticating a group (page, bucket, twig, 256-value stem) with one inner hash divides inner-node count by the group size, at the price of sending or re-hashing the whole group when one member changes. Monad's MIP-8 pages (128 slots under one BLAKE3 root) and EIP-7864 stems are the same trade.
- QMDB's choice not to persist upper nodes at all (rebuild from the lowest stored layer at start) fits a system whose tree is a pure function of its log: only leaf-level digests need to survive a restart.

### Gaps

- No source gives a per-entry byte cost for AlDBaran's in-memory tree; the paper excerpt read was truncated at about 100,000 characters.
- No independent measurement of SALT's memory figure was found.

## How do they compute a new root after a block touching N keys?

### Takeaway

The common recipe is: collect the block's writes, sort or shard them by key, mark the dirty paths, recompute independent subtrees in parallel bottom-up, and hash the shared top levels once at the end. The best-engineered variants also start fetching the needed nodes before execution has finished (Reth) and hash many nodes per SIMD call (AlDBaran).

### Cited Findings

- Reth: changed keys go into a prefix set that is sorted and deduplicated once at `freeze()` — [reth PrefixSetMut docs](https://reth.rs/docs/reth_trie_common/prefix_set/struct.PrefixSetMut.html). Proof fetching begins from optimistic parallel pre-execution, targets are deduplicated, storage roots are computed in parallel, hashes below a fixed level are updated incrementally in batches drained from a channel, and the top levels are hashed once at the end because they "change in almost every transaction" — [root.md](https://github.com/paradigmxyz/reth/blob/main/crates/engine/tree/docs/root.md)
- Reth also parallelises hashing of the post-state keys themselves and dispatches storage proofs in lexicographic order for cache locality — [reth v1.11.0 release notes](https://github.com/paradigmxyz/reth/releases/tag/v1.11.0)
- Erigon: `ProcessUpdates(plainKeys, hashedKeys, updates)` takes the whole batch and returns the root plus only the changed branch records; per-branch `touchMap`/`afterMap` bitmaps say which of 16 children changed and which exist afterwards — [commitment package docs](https://pkg.go.dev/github.com/ledgerwatch/erigon-lib/commitment)
- Sonic: per-node dirty flags; commit walks only dirty subtrees bottom-up; hashing is deferred until a root is requested and can run asynchronously to block processing — [A Fast Ethereum-Compatible Forkless Database](https://arxiv.org/html/2512.04735v1)
- AlDBaran: the first six key bits pick the worker thread (64 cores) and the next ten bits pick a subtree inside the thread; subtree hashing happens per update, the top levels are recomputed at commit, and the root is produced "once per block". Software prefetch of each node's computed address gives "approximately 60%"; BLAKE2s with a transposed SIMD layout hashes sixteen branches at once on AVX-512 for "approximately 16x". Results: over 48M updates/s at 1B keys on 96 cores without snapshots, 24M with them; 0.64M on a single core; about 8M on an Apple M4 Pro laptop **[vendor]** — [AlDBaran paper](https://arxiv.org/html/2508.10493v1)
- SALT: homomorphic commitments mean a change is applied as a delta with no need to read siblings; changes from sibling children are summed at the shared parent, giving about 2.3 EC multiplications per key for 200,000 random keys against 4 for a lone key — [SALT repo](https://github.com/megaeth-labs/salt)
- QMDB: only the fresh twig is re-hashed per insert, and a full twig only when its active bits change; shards split by top key bits run a prefetch/update/flush pipeline — [QMDB paper v3](https://arxiv.org/html/2501.05262v3)
- Firewood: hashing and address assignment happen once, when a mutable proposal is converted to an immutable one — [Firewood nodestore/mod.rs](https://github.com/ava-labs/firewood/blob/main/storage/src/nodestore/mod.rs)
- Monad: the root is not needed until D = 3 blocks later, taking root computation off the consensus critical path — [Monad asynchronous execution docs](https://docs.monad.xyz/monad-arch/consensus/asynchronous-execution)
- EIP-7864 fixes hash inputs at 32 or 64 bytes and makes an all-zero 64-byte input hash to zero for free — [EIP-7864](https://eips.ethereum.org/EIPS/eip-7864)
- NOMT: `update` produces page diffs for a batch; `--commit-concurrency` up to 64 workers — [NOMT design decisions note](https://hackmd.io/wL-w03mWSMCpu9_C1JKa0A); [NOMT issue #611](https://github.com/thrumdev/nomt/issues/611)

### Inferences

- For a single writer with the whole tree in memory, the portable parts are: (1) an append-only dirty list sorted once per commit (Reth's prefix set); (2) a fixed split depth, with subtrees below it owned by one goroutine each and the levels above hashed serially at the end (AlDBaran's 6+10 bit split, Reth's incremental level); (3) fixed-width hash inputs so that many nodes can be hashed per call (BLAKE3 and BLAKE2s both have multi-buffer SIMD forms; SHA-256 does too with SHA-NI or AVX-512).
- With no disk in the path, Reth's proof prefetching and NOMT's page prefetch have no direct use, but AlDBaran's finding that explicit CPU prefetch of computed node addresses gave about 60% suggests memory latency is the next cost after hashing once the tree exceeds cache. That needs arithmetic addressing, which pointer-linked nodes cannot give.
- The reader's dirty set per commit already equals a prefix set. What the chains add is using the same set three ways: to choose what to re-hash, to choose what to send (Monad statesync, Firewood change proofs), and to choose what to persist (NOMT page diffs).

### Gaps

- No source read gives a measured breakdown of hashing time against memory time for an in-memory tree of a few million leaves. AlDBaran's per-core figure (0.64M updates/s single core at 1B keys) is the closest data point.
- Whether Erigon parallelises commitment across subtrees in the current release was not found.

## How are multi-key proofs encoded compactly? Typical witness sizes

### Takeaway

The shared idea is to send each inner node at most once: a multiproof is the union of the paths, or equivalently a pruned copy of the tree with hashes at the cut points. Published sizes are about 3 kB per access for the hexary MPT, about 32 x log2(N) bytes per lone binary branch, and estimates of 0.8 MB (Verkle) to 2.6 MB (binary) per 5,000-key block.

### Cited Findings

- Reth's sparse trie is the "pruned tree with hashes at the cut" form: paths touched are revealed from MPT multiproofs and "nodes needed only for hashing stay as hash nodes"; proof targets are deduplicated across requests so each account or slot is proven once per block — [root.md](https://github.com/paradigmxyz/reth/blob/main/crates/engine/tree/docs/root.md)
- Ress sends, per block, one witness of the Merkle proofs for all accessed accounts and storage, with bytecode excluded and fetched by hash — [Ress post](https://www.paradigm.xyz/2025/03/stateless-reth-nodes)
- NOMT "generates Merkle multiproofs for large batches of changes" and its `Witness` proves both reads and updates — [NOMT README](https://github.com/thrumdev/nomt); [nomt crate docs](https://docs.rs/nomt/latest/nomt/)
- Binary against hexary branch size at N = 2^24: 768 bytes against 2,880 bytes — [EIP-7864](https://eips.ethereum.org/EIPS/eip-7864)
- Block witness estimates at 5,000 keys: Verkle about 0.8 MB, binary Merkle about 2.6 MB, MPT tens of MB — [Towards Stateless Clients in Ethereum](https://arxiv.org/html/2504.14069v1)
- MPT about 3 kB per account access; Verkle about 200 bytes — [EIP-6800](https://eips.ethereum.org/EIPS/eip-6800); the SonicDB S6 authors cite Verkle witnesses "below 150 bytes" with IPA aggregation — [SonicDB S6 abstract](https://arxiv.org/abs/2604.06579)
- Range proofs need only two boundary branches however many leaves are returned: in snap, "the left-side proof must be for the requested origin hash" (even when no account exists there) and "the right-side proof must be for the last returned account"; a response covering the whole state carries no proof — [devp2p snap protocol](https://github.com/ethereum/devp2p/blob/master/caps/snap.md)
- Firewood offers range proofs and change proofs (all changes between two revisions) as first-class outputs — [Firewood README](https://github.com/ava-labs/firewood)
- QMDB exclusion proofs reuse the inclusion-proof format by proving the predecessor entry whose `NextKey` exceeds the target — [QMDB paper v3](https://arxiv.org/html/2501.05262v3)
- SALT non-membership proofs reveal the probe sequence of the bucket up to an empty slot or a smaller key — [SALT repo](https://github.com/megaeth-labs/salt)
- AlDBaran salts each hash with version and depth and includes the left/right direction to stop permutation attacks; leaves have an implicit depth marker — [AlDBaran paper](https://arxiv.org/html/2508.10493v1)
- EIP-7864 groups co-accessed values (account header, first slots, first code chunks) under one stem so one branch covers them — [EIP-7864](https://eips.ethereum.org/EIPS/eip-7864)

### Inferences

- The reader's "pruned subtree with sibling hashes" is the same object as Reth's sparse trie and NOMT's witness. Two encodings from this space would shrink it: (1) for a contiguous key range, send only the two boundary branches and let the client rebuild the inside (snap range proofs), which suits a client whose scope is whole subtrees; (2) order the frame as a depth-first walk with a tag per position (hash / descend / leaf), so no paths or node ids are sent.
- A binary trie's lone branch costs 32 x depth bytes; for a few million leaves with good path compression that is about 22 levels, about 700 bytes. With 100,000 clients the dominant cost is the shared top of the tree, which every client needs on every commit because the top levels always change. Grouping (stems, pages) and a wider fan-out for the top few levels are the two known ways to cut it; the reader's "spine every frame carries" is this cost.
- Domain separation is cheap and every hash-based design here does it differently (NOMT's MSB tag, EIP-7864's `stem || 0x00`, AlDBaran's depth salt). A content-only hash needs at least a leaf/inner distinction to stop a leaf being passed off as an inner node.

### Gaps

- No source read specifies a byte-level multiproof format for Reth, NOMT or the EIP-7864 witness.
- No measured (as opposed to estimated) witness sizes for the EIP-7864 tree were found.

## Path-compression choices: extension nodes, sparse-Merkle default hashes, stems

### Takeaway

The trend is away from extension nodes. Newer binary designs place a leaf (or stem) at the shallowest depth where its prefix is unique and use a single zero value for every empty subtree, which gives depth about log2(N) for well-spread keys with no per-level default-hash table. Hashing keys is what keeps such a tree shallow; designs that keep keys unhashed need extension nodes or accept deep paths.

### Cited Findings

- EIP-7864: no extension nodes; a stem is placed after only as many internal nodes as are needed to separate it from its neighbours; an empty subtree is 32 zero bytes at any height and `hash(0^64) = 0^32`; the full 248-bit depth of a sparse Merkle tree is avoided to reduce hashing in provers — [EIP-7864](https://eips.ethereum.org/EIPS/eip-7864)
- EIP-7864 keys must be hashed "to balance the tree and resist filling attacks"; the cost is that an account's storage is no longer contiguous or iterable — [EIP-7864 discussion](https://ethereum-magicians.org/t/eip-7864-ethereum-state-using-a-unified-binary-tree/22611)
- NOMT: three node kinds told apart by the top bit (internal 0, leaf 1) with all-zero as the terminator for an empty subtree at any height; the leaf preimage includes the full 256-bit path, so no extension node is needed to bind a leaf to its key — [nomt-core trie docs](https://docs.rs/nomt-core/latest/nomt_core/trie/index.html)
- The Polkadot variant of the same design, which must support unhashed keys with long shared prefixes, adds extension nodes: a 9-bit length and up to 503 bits of partial path stored in the two otherwise empty child slots beneath the extension. It notes extensions create gaps in the predictable page sequence and proposes an in-memory cache of known shared prefixes (about 550 for a typical runtime; intractable "somewhere in the millions") — [Nearly Optimal State Merklization in Polkadot-SDK](https://www.rob.tech/blog/nearly-optimal-polkadot-merklization/)
- The same post pads variable-length keys to a fixed length (zeros to a multiple of N, then the length, then zeros) so that no key is a prefix of another, at the cost of not fully preserving lexicographic order — [Nearly Optimal State Merklization in Polkadot-SDK](https://www.rob.tech/blog/nearly-optimal-polkadot-merklization/)
- SALT avoids compression altogether: the tree is complete and fixed, and sparsity is pushed into hash-table buckets — [SALT repo](https://github.com/megaeth-labs/salt)
- QMDB has no key-ordered tree: entries are in append order, and key order exists only as the `NextKey` linked list — [QMDB paper v3](https://arxiv.org/html/2501.05262v3)
- AlDBaran: sparse binary tree with no rebalancing; because a sparse tree can map several keys to one leaf position, keys are stored beside hashes — [AlDBaran paper](https://arxiv.org/html/2508.10493v1)
- Monad MIP-8 and Verkle/EIP-7864 stems group 128 or 256 adjacent values under one leaf — [MonadDb docs](https://docs.monad.xyz/monad-arch/execution/monaddb); [EIP-6800](https://eips.ethereum.org/EIPS/eip-6800)
- Erigon and Monad keep the hexary MPT's extension and leaf rules for Ethereum compatibility — [commitment package docs](https://pkg.go.dev/github.com/ledgerwatch/erigon-lib/commitment); [MonadDb docs](https://docs.monad.xyz/monad-arch/execution/monaddb)

### Inferences

- The reader's tree is over unhashed, structured keys (integer path elements), which is the Polkadot case, not the Ethereum one. Integer ids that count up share long prefixes and differ in low bits, so a plain binary trie over the key bytes is deep along the high bytes. The options seen here are: (1) "leaf at the shallowest unique prefix" with the full key in the leaf preimage (NOMT, EIP-7864), which removes single-child chains below the last branching point but not above it; (2) extension nodes for the chains above (Polkadot variant); (3) hash the key bytes within each level of the keyed array, which gives log2(n) depth per level but loses key order and so range proofs within the level. The reader states adversarial keys are not a concern, which is the only reason hashing is mandatory on chains.
- Since the reader's paths are lists of integers with a trie per level, option (1) per level already bounds the depth of a level with n keys to about log2(n) plus the length of shared prefixes among neighbours; with sequential ids the shared prefix is the high bytes and compresses to one chain. A fixed-width big-endian integer encoding (so no key is a prefix of another) removes the need for NOMT-style padding.
- A zero value for "empty" with `hash(0,0)=0` is worth copying: it makes empty subtrees free at any height without a table of default hashes per depth.

### Gaps

- No source read measures actual depth distributions for a binary trie over unhashed sequential keys.

## How do they separate "commit to state" from "serve reads"?

### Takeaway

Every production client now answers reads from a flat table or cache and consults the tree only to compute or prove the root. The split is sharp enough that several systems (Reth, Erigon, Nethermind, Sei) treat the commitment as a derived index that can be dropped and rebuilt.

### Cited Findings

- Reth: plain and hashed flat tables serve reads; trie tables hold only what root computation needs; root calculation is "a separate process from transaction execution" — [database.md](https://github.com/paradigmxyz/reth/blob/main/docs/design/database.md); [Reth's path to 1 gigagas](https://www.paradigm.xyz/2024/04/reth-perf)
- Erigon: commitment is its own domain beside accounts, storage and code — [erigon fork README](https://github.com/flcl42/erigon); the commitment calculator reads accounts and storage through callbacks, not from its own node store — [commitment package docs](https://pkg.go.dev/github.com/ledgerwatch/erigon-lib/commitment)
- Nethermind Flat DB: "The trie is still maintained separately for root computation and verification, but it is no longer the primary read path" — [Nethermind Flat DB blog](https://nethermind.io/blog/flat-db-a-new-state-storage-architecture-in-nethermind)
- NOMT: Beatree for values, Bitbox for the trie, written together under one WAL — [NOMT README](https://github.com/thrumdev/nomt); [NOMT design decisions note](https://hackmd.io/wL-w03mWSMCpu9_C1JKa0A)
- QMDB: index (key to offset) for reads, twigs for commitment, one entry log under both — [QMDB paper v3](https://arxiv.org/html/2501.05262v3)
- SALT: main trie in RAM for authentication, flat buckets on disk for data — [MegaETH SALT blog](https://megaeth.com/blog-news/endgame-how-salt-breaks-the-bottleneck-thats-been-strangling-blockchains)
- Sonic: a state cache answers key-value lookups directly, separate from the node cache — [A Fast Ethereum-Compatible Forkless Database](https://arxiv.org/html/2512.04735v1)
- Monad: stores state only in the trie but adds a key-value cache above it; without the cache, execution throughput halved — [Category Labs KV cache post](https://www.category.xyz/blogs/designing-a-robust-key-value-cache-for-monad)
- Sei: state commitment (lightweight, consensus-critical) and state storage (read-heavy, historical) are separate components; Giga goes further and replaces the per-block tree with a hash over the block's write log — [Sei storage-layer post](https://blog.sei.io/research-scaling-the-evm-from-first-principles-reimagining-the-storage-layer/); [Sei Giga docs](https://docs.sei.io/learn/sei-giga)
- Besu Bonsai: leaf values in a flat store with trie logs, branches by location — [Besu data storage formats](https://besu.hyperledger.org/public-networks/concepts/data-storage-formats)

### Inferences

- The reader's layering (entity tables as the read path, projection tree as a derived commitment held by the writer) matches where the chains ended up. The chains' experience says to keep the tree free of anything a read needs, so its layout can be chosen for hashing and delta extraction alone.
- Sei Giga's "commit to the write log, not the state" is the far end of this axis: it gives up state proofs for clients. It does not fit a system whose clients verify pruned subtrees, but its Block Update Digest idea (a small Merkle tree over just one block's changes) is a cheap extra commitment that lets a client check a delta before applying it to its tree.

### Gaps

- None specific; Erigon's exact read path through domain files was sourced only from a third-party crate.

## How are snapshots and state sync done?

### Takeaway

Sync is by key range, not by tree node: the server streams flat leaves in key order with a boundary proof per chunk, the client rebuilds inner nodes locally, and a moving target is handled by applying per-block diffs on top (snap/2 block access lists, Monad's versioned diffs, Firewood change proofs). Local snapshots are either copy-on-write roots (Firewood, TrieDB, Monad) or a persisted lowest layer from which upper nodes are recomputed (QMDB, AlDBaran, memiavl).

### Cited Findings

- snap protocol (current master text): ranges of accounts are requested in key order from a pivot root, capped by response bytes; each response carries boundary proofs for the origin and the last returned key; storage for many small accounts is batched in one response with a proof only for the last, partial one; "the state iteration does not restart when the pivot moves". Catch-up is by fetching and applying block access lists (EIP-7928) from the pivot onward, then rebuilding tries locally and checking the root; the older trie-node healing messages (`GetTrieNodes`/`TrieNodes`) are removed. Servers must serve the last 128 blocks of state — [devp2p snap protocol](https://github.com/ethereum/devp2p/blob/master/caps/snap.md)
- Monad statesync: state is split into chunks by key prefix, each assigned to one server; every trie node stores the version at which it last changed, so a server can find the subtries changed between the client's version and the target and send diffs, not full state; requests carry `prefix`, `i`, `j`, `target`, `last_target` (the last lets the server work out deletions). The root is checked only after the whole transfer, so one faulty server cannot be identified; per-server verification is planned — [Monad statesync docs](https://docs.monad.xyz/monad-arch/consensus/statesync)
- Firewood: range proofs and change proofs exist for trustless sync, but a Firewood C-Chain node cannot state sync today — [Firewood README](https://github.com/ava-labs/firewood); [Avalanche Firewood docs](https://docs.avax.network/docs/nodes/architecture/execution/firewood)
- Erigon 3: initial sync downloads immutable snapshot files for 99% of state and history, with no re-execution from genesis — [Erigon README](https://cdn.jsdelivr.net/gh/erigontech/erigon@main/README.md)
- QMDB: restart reads all twig roots and rebuilds the upper nodes with 2 hashes per twig, "milliseconds" for 1 billion entries — [QMDB paper v3](https://arxiv.org/html/2501.05262v3)
- AlDBaran: snapshots are the only persistent storage; a snapshot entry is a "compact 40-byte value"; a 500 ms snapshot period roughly halves throughput; historical inclusion and exclusion proofs are built from snapshot files by a separate component — [AlDBaran paper](https://arxiv.org/html/2508.10493v1)
- Sei memiavl: WAL plus periodic tree snapshots — [Sei storage-layer post](https://blog.sei.io/research-scaling-the-evm-from-first-principles-reimagining-the-storage-layer/)
- Base TrieDB: two alternating root pages with a snapshot id; keeping more root pages (128 or 1024 are suggested) would allow rollback — [triedb README](https://github.com/cffls/triedb)
- Sonic ArchiveDB: two-phase checkpoints; recovery truncates the node files back to the last checkpoint — [A Fast Ethereum-Compatible Forkless Database](https://arxiv.org/html/2512.04735v1)
- Nethermind: snap sync supported on the flat layout; about 7 in-memory layers cover the 128-block window — [Nethermind Flat DB blog](https://nethermind.io/blog/flat-db-a-new-state-storage-architecture-in-nethermind)

### Inferences

- Monad's per-node "last changed at version" stamp turns "what changed between version i and j under this prefix" into a pruned walk that skips any subtree whose stamp is at or below i. For the reader this is a way to serve a reconnecting client the delta since its last applied commit without replaying each commit's dirty set, and without keeping old dirty sets: the tree answers the question itself. The cost is one integer per inner node kept outside the hash preimage, and deletions need separate handling (Monad's `last_target`).
- Monad's stated weakness (root checked only at the end, so a bad chunk cannot be attributed) is avoided by snap's design, where every chunk carries its boundary proof against a signed root. The reader's frames already carry sibling hashes, so each frame is checkable alone.
- For persistence of an in-memory tree, QMDB and AlDBaran show the cheap form: persist leaves (or the lowest layer of digests) and recompute everything above at start. At a few million leaves and about 1–2 million hashes per second per core, a full rebuild is seconds.

### Gaps

- The snap text fetched describes block-access-list catch-up; whether mainnet clients have deployed this version as of December 2026 was not verified.
- No sync algorithm has been specified for the EIP-7864 tree; the gap was raised in the EIP thread and left open.

## Copy-on-write and versioning so readers see a stable root while the writer advances

### Takeaway

Three mechanisms cover every system read: persistent (path-copying) tries with reclaim lists (MonadDb, Firewood, TrieDB, Sonic ArchiveDB), a mutable base with in-memory diff layers on top (Reth, Nethermind, NOMT overlays, Monad's cache), and in-place mutation with no old versions at all where the chain cannot fork (Sonic LiveDB). All assume one writer.

### Cited Findings

- MonadDb: path-copying trie; old versions stay readable until the disk ring overwrites them; speculative blocks are just extra roots that are dropped if not finalised — [MonadDb docs](https://docs.monad.xyz/monad-arch/execution/monaddb); [How Monad Works](https://monad.xyz/blog/how-monad-works)
- Firewood: each commit records the nodes it made obsolete in a future-delete log; when the revision that still needed them expires, they go to the size-class free lists. Readers take no locks. A read-only view holds a strong reference that stops its base revision being reaped. A process-local monotonic `CommittedId` distinguishes revisions that share a root hash (an A -> B -> A round trip) — [Firewood README](https://github.com/ava-labs/firewood); [Firewood nodestore/mod.rs](https://github.com/ava-labs/firewood/blob/main/storage/src/nodestore/mod.rs); [Avalanche Firewood docs](https://docs.avax.network/docs/nodes/architecture/execution/firewood)
- Base TrieDB: copy-on-write pages, an orphan-page list reclaimed after commit, dual root pages switched by snapshot id; the doc argues the write amplification of path copying costs little because recursive hashing rewrites every ancestor anyway — [triedb README](https://github.com/cffls/triedb)
- Sonic ArchiveDB: nodes are frozen at block boundaries; a frozen node is copied on write, an unfrozen one is changed in place, so a node touched many times in one block is copied once — [A Fast Ethereum-Compatible Forkless Database](https://arxiv.org/html/2512.04735v1)
- Sonic LiveDB: in-place overwrite, no versions, justified by the absence of forks — [A Fast Ethereum-Compatible Forkless Database](https://arxiv.org/html/2512.04735v1)
- NOMT: `update` yields page diffs that later updates can build on, and overlays hold uncommitted tree and B-tree changes in memory — [NOMT design decisions note](https://hackmd.io/wL-w03mWSMCpu9_C1JKa0A); [nomt crate docs](https://docs.rs/nomt/latest/nomt/)
- Nethermind: per-block snapshots merged into compacted snapshots of power-of-two size (up to 32 blocks), so the number of layers a read crosses grows logarithmically with depth — [Nethermind Flat DB blog](https://nethermind.io/blog/flat-db-a-new-state-storage-architecture-in-nethermind)
- Monad's cache: undecided blocks in an ordered map by (number, id); finalised state in LRU caches that are never invalidated because lookups always check the undecided tier first — [Category Labs KV cache post](https://www.category.xyz/blogs/designing-a-robust-key-value-cache-for-monad)
- Reth: `TrieNodeEpoch` assigns a modification epoch to cached sparse-trie nodes, and `DeferredDrops` moves deallocation outside locks — [reth_trie_sparse docs](https://reth.rs/docs/reth_trie_sparse/index.html)
- QMDB: append-only entries with `OldId` links give old versions without copying tree nodes — [QMDB paper v3](https://arxiv.org/html/2501.05262v3)
- AlDBaran: 52-bit versions used as hash salts — [AlDBaran paper](https://arxiv.org/html/2508.10493v1)
- Firewood: commit and persist are decoupled; a bounded number of committed revisions can be ahead of disk — [Firewood README](https://github.com/ava-labs/firewood)

### Inferences

- Sonic's "freeze at the block boundary, copy on first write after that" is the cheapest copy-on-write for a single writer with per-commit readers: a per-node epoch number compared with the current commit's epoch decides copy or mutate, and nodes touched repeatedly within a commit are copied once. Reth's `TrieNodeEpoch` appears to be the same device. In Go, with arena slices and integer ids, the "copy" is an append to the arena and the old slot goes on a reclaim list tagged with the commit that retired it (Firewood's future-delete log).
- Readers that build frames for clients need a stable version only for the length of one frame build. If frames for commit N are built from the dirty set while holding root N, the writer needs to retain only the versions with a frame build still in flight, which is the same bound Firewood enforces with a strong reference from a view to its base revision.
- Firewood's `CommittedId` point applies to any system that identifies versions by root hash: a state that returns to an earlier content has the same root, so retention and reclaim must be keyed by a sequence number, not by the hash.
- Deferred frees (Reth's `DeferredDrops`) matter in Go as well: releasing large node sets inside the write lock stalls the writer; handing them to a background goroutine or to a free list avoids it.

### Gaps

- No source read quantifies the memory overhead of path copying per commit for an in-memory tree (nodes copied per changed leaf is the depth, but allocator and reclaim costs are not reported).
- MonadDb's mechanism for readers pinning a version against the ring overwrite was not found.
