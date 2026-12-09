# Hyperliquid node binaries: static analysis of state, hashing and snapshots

Date of analysis: 2026-12-02. Binaries: Mainnet `hl-visor` and `hl-node` (index 121).

The purpose is design research: which data structures a production high-throughput chain uses to hold, hash, serialise and snapshot its state, and whether it has a Merkle state tree at all. This is not a search for vulnerabilities or keys.

## How to read this note

Every claim carries one of two grades.

- **Observed**: an exact string, relocation, constant or instruction sequence in the binary supports it. The address or file offset is given.
- **Inferred**: reasoning from observed facts. A confidence is given (low, medium, high).

Addresses written `0x27dfec0` are virtual addresses in `hl-node` unless the text says `hl-visor`. In `hl-node`, `.rodata` has virtual address equal to file offset (`0x438000`), and `.text` has file offset equal to virtual address minus `0x1000`.

Nothing was executed. The binaries are Linux x86-64 ELF files, the analysis machine is macOS arm64, and all work was done with `llvm-objdump`, `llvm-readelf`, `strings` and Python scripts run with `python3 -I`.

## Short answers

| Question | Answer | Grade |
|---|---|---|
| (a) Is the whole state one in-memory struct that is serialised whole? | Yes. `AbciState` has one field, `exchange`. `Exchange` has 58 fields and holds everything, including the HyperEVM handle. A snapshot is this struct serialised with MessagePack (`rmp-serde`) into one `.rmp` file. | Observed (struct inventory, serialiser path, file template); "everything" is Inferred, high |
| (b) How and how often is it hashed, with which hash? | BLAKE3. The whole `Exchange` is re-hashed from scratch, in parallel with rayon, at every height divisible by 10,000, at the freeze height, and at every multiple of an interval held in the state. No incremental structure for the L1 state. | Observed |
| (c) Any Merkle structure, and for what? | Not a keyed Merkle tree. The hash is a tree shaped by the Rust types: one BLAKE3 leaf per primitive "column", inner nodes per struct or map, and a final BLAKE3 over the serialised tree of leaf hashes. It proves nothing about a single key. `alloy-trie` is linked for the EVM side (block header roots). | Observed for the L1 hash; the `alloy-trie` use is Inferred, medium |
| (d) Which database holds what? | RocksDB is the only database linked. All evidence ties it to HyperEVM state and EVM blocks (`evm_db_hub_fast`, `evm_db_hub_slow`, `evm_kvs`). The L1 state is in memory and in `.rmp` files. | Observed strings; "EVM only" is Inferred, medium-high |
| (e) Bootstrap from snapshot and replay? | Yes. A node loads an abci state (from a file or from a peer over TCP, with the EVM RocksDB sent beside it), then applies blocks. Periodic states go to `periodic_abci_states/{date}/{height}.rmp`. | Observed strings; flow is Inferred, medium |
| (f) How is HyperEVM state held? | In RocksDB, outside the serialised `Exchange`. The `Exchange` carries three `LtHash` values (accounts, contracts, storage), each 2,064 bytes, which stand in for the EVM state in the L1 hash. RocksDB checkpoints serve as EVM snapshots. | Observed sizes and strings; lattice arithmetic Inferred, medium |

## 1. Acquisition and identification

### Where the files came from

The README of `hyperliquid-dex/node` (GitHub) gives `https://binaries.hyperliquid.xyz/Mainnet/hl-visor`, its `.asc` and the public key `pub_key.asc` in the repository. `hl-node` is not at a fixed URL (`/Mainnet/hl-node` returns 403). Its location was found by disassembling the download routine of `hl-visor` (`base/src/binary_download.rs`, code at `hl-visor` 0x4156af to 0x41595f):

- `{base}/{chain}/active` holds the current index (content `121` for Mainnet; Testnet was `1304`).
- `{base}/{chain}/{index}/hl-node`, `.../hl-node.asc`, `.../node_metadata.json`.
- Base URL table at `hl-visor` `.data.rel.ro` 0x7b2d10: two dummy URLs, `https://binaries.hyperliquid-testnet.xyz`, `https://binaries.hyperliquid.xyz`.

All requests used a generic `curl` user agent and public URLs only.

### Identification table

| | `hl-visor` | `hl-node` |
|---|---|---|
| URL | `https://binaries.hyperliquid.xyz/Mainnet/hl-visor` | `https://binaries.hyperliquid.xyz/Mainnet/121/hl-node` |
| Size (bytes) | 8,305,392 | 104,548,352 |
| SHA-256 | `89338207c793d80ac2fba75bb0d36c659e2cabc87a94e61a57ba532b8d212e31` | `9a250192f9b968657a44ad86a69ddd5f8f40d37a159fa03c3d5cbf9ef3803bb4` |
| Last-Modified (server) | 09 Sep 2026 | 28 Nov 2026 |
| Format | ELF 64-bit LSB PIE, x86-64, dynamically linked | same |
| GNU BuildID | `b55c82cd4de234f23c768e5adff1e84e6adbc9a6` | `6e134f286bf1f96b84aef05feb1e048e651ba7dc` |
| Symbols | stripped: `.dynsym` only, no `.symtab`, no `.debug_*` | stripped: `.dynsym` only (0x2f28 bytes), no `.symtab`, no `.debug_*` |
| Language and toolchain | Rust | Rust; `.comment`: `rustc version 1.95.0 (59807616e 2026-04-14)`, `Linker: LLD 22.1.2`, `clang version 22.1.0-rc2`, `GCC: (Ubuntu 13.3.0-6ubuntu2~24.04.1) 13.3.0` |
| Sections of note | `.text` 0x2bd180 size 0x4e9640; `.rodata` 0x5e580 size 0x17cc80 | `.text` 0x13fb500 size 0x4ea8700 (about 82 MB); `.rodata` 0x438000 size 0x754840; `.data.rel.ro` 0x62a6da0 size 0xefb48 |
| Packing | none | none |
| Embedded version | `c6b742f0456580eac0f90e9ecdd9a63a39f5540a\|2026-09-09 08:31:33 +0000\|uncommitted=false` | CLI about string `Reference implementation of Hyperliquid protocol`, version `0.1.0` |

Other files fetched:

| File | Size | SHA-256 |
|---|---|---|
| `hl-visor.asc` | 228 | `21c92eebdb66307ad4a41e4d38b78c7534ac21e2c1c62f6075bfb2645deb91ce` |
| `hl-node.asc` | 228 | `4293187e12c60150e4f04c82aa2c0a529ec9ae54889eefad819ea3e783e76a7e` |
| `pub_key.asc` | 656 | `586b5d1104da3b16df92f3901afa567231f813ae74f0660425c8dc07fb1a9872` |
| `node_metadata.json` | 1,169 | `d10ba6cba3143ea2d54ecac39d551f5d6af98b318e50557ed402189b797e4252` |
| `active` | 3 | content `121` |

### Verification done and not done

- **Not done**: the GPG signatures. `gpg` is not installed on the analysis machine. The SHA-256 values above are recorded in their place.
- **Observed**: `node_metadata.json` is `{"hvs":{"hyperliquid_index":121,"c":{"NodeMetadata":{"hv":115,"bh":"0xf1549f27...d73c0b"}}},"a":[4 signatures],"b":[1 signature]}`. The Keccak-256 of the downloaded `hl-node` is `f1549f278d40329f9463c966090cded7b4d58b4c4e8d0cd930e2366acdd73c0b`, equal to `bh`. So the binary hash that the validators sign is Keccak-256 of the file. The `r/s/v` signatures in the metadata were not verified.
- **Observed** (`hl-visor` strings): the visor checks `gpg --verify`, then a signature quorum (`signature quorum verification failed`, `invalid signatures (a)`, `invalid signatures (b)`), the hash (`binary hash mismatch`) and that the index grows (`download index did not increase`). The serde types are `SignedIndexedUpload(hvs,a,b)`, `PublisherBinaryMetadata(hyperliquid_index,c)`, `NodeMetadata(hv,bh)`, `VisorMetadata`, `HotfixMetadata`.

### Licence and terms

- Repository `hyperliquid-dex/node`: `LICENSE` is the Apache License 2.0 (GitHub API reports `apache-2.0`). `README.md`, `README_misc.md` and the `Dockerfile` hold no terms about inspecting or reverse engineering the binary.
- Download host `binaries.hyperliquid.xyz` (S3 behind CloudFront): `/`, `/Mainnet/`, `/LICENSE`, `/Mainnet/LICENSE`, `/terms` and `/robots.txt` all return 403 AccessDenied. No terms were found there.
- Inside the binaries: no occurrence of `reverse engineer`, `decompil` or `disassembl` in the extracted strings of either file.
- **No terms that forbid reverse engineering were found in the places the task named.** The Terms of Use of the main Hyperliquid website (a different host) were not examined. Whether the Apache 2.0 licence of the repository extends to binaries that the repository only links to is a legal question this note does not answer.

## 2. Dependencies

**Observed**: the binaries keep panic-location paths of the form `/home/ubuntu/hl/code_Mainnet/z_vendor/<crate>/src/...`, `z_forks/<crate>/...` and `/rust/deps/<crate>-<version>/...`. A crate appears only if one of its panic sites survived, so the list is a lower bound. Most vendored crates carry no version in the path; versions are given where the path has one. `hl-node` shows 141 crates.

### Storage, hashing, serialisation, EVM (up front)

| Area | Crates seen in `hl-node` |
|---|---|
| Database | `rocksdb` (Rust binding: `src/db.rs`, `src/db_iterator.rs`, `src/db_options.rs`), plus the embedded C++ RocksDB with its option strings and `checkpoint_impl.cc` |
| State serialisation | `rmp-serde` (`src/encode.rs`, `src/decode.rs`), `serde`, `serde_core`, `serde_json`, `serde_path_to_error`, `bincode-fork` (a first-party fork under `z_forks`: `src/enc/write.rs`, `src/de/decoder.rs`, `src/de/impls.rs`) |
| Compression | `lz4_flex` (block compress and decompress) |
| Hashes | `blake3` (with `ffi_sse2`, `ffi_sse41`, `ffi_avx2`, `ffi_avx512`, `portable`), `sha2`, `tiny-keccak`, `keccak-asm`, `ripemd`, `foldhash` |
| Tries | `alloy-trie` (`src/hash_builder/mod.rs`, `src/root.rs`, `src/mask.rs`, `src/nodes/branch.rs`, `src/proof/retainer.rs`), `nybbles` |
| EVM | `revm-bytecode`, `revm-context`, `revm-context-interface`, `revm-handler`, `revm-inspector`, `revm-interpreter`, `revm-state`, forked `revm-precompile`, `alloy-evm`, `alloy-consensus`, `alloy-eips`, `alloy-eip2930`, `alloy-eip7702`, `alloy-rlp`, `alloy-primitives`, `alloy-rpc-types-eth`, `alloy-sol-types`, `reth-chainspec`, `reth-ethereum-forks`, `reth-rpc-eth-types`, `reth-rpc-server-types`, `aurora-engine-modexp` |
| Signatures and curves | `secp256k1` (0.29.0 and 0.30.0), `secp256k1-sys` (0.10.0), `k256`, `blst`, `ark-bn254`, `ark-ec`, `ark-ff-0.5.0` |
| Collections | `indexmap`, `hashbrown-0.15.2`, `hashbrown-0.16.1`, `lru`, `smallvec`, `arrayvec`, `bitvec`, `slab`; std `alloc/collections/btree` paths |
| Concurrency | `rayon`, `rayon-core`, `crossbeam-deque`, `crossbeam-epoch`, `parking_lot`, `arc-swap`, `threadpool`, `tokio` |
| Numbers | `ruint`, `rust_decimal`, `primitive-types` |
| Network and RPC | `hyper` (and `hyper-fork`, `hyper-tls-fork`), `h2`, `axum`, `jsonrpsee-core`, `jsonrpsee-types`, `tower-0.4.13`, `openssl`, `native-tls` |

**No evidence found** (searched in the vendored crate paths and the strings of `hl-node`): `mdbx`, `lmdb`, `sled`, `redb`, `sqlite`, `borsh`, `rs_merkle`, `jmt`, any sparse Merkle crate, `im`, `imbl`, `rpds`, `dashmap`, `zstd`, `memmap2`, an AWS S3 SDK.

### Full list (`hl-node`)

`/rust/deps`: addr2line-0.25.1, gimli-0.32.3, hashbrown-0.16.1, miniz_oxide-0.8.9, rustc-demangle-0.1.27.

`z_forks`: bincode-fork, hyper-fork, hyper-tls-fork, reth-chainspec, reth-ethereum-forks, reth-rpc-eth-types, reth-rpc-server-types, revm-precompile.

`z_vendor`: alloy-consensus, alloy-eip2930, alloy-eip7702, alloy-eips, alloy-evm, alloy-primitives, alloy-rlp, alloy-rpc-types-eth, alloy-sol-types, alloy-trie, anyhow, arc-swap, ark-bn254, ark-ec, ark-ff-0.5.0, arrayvec, aurora-engine-modexp, axum, axum-core, axum-extra, base64-0.20.0, bitvec, blake3, blst, bs58, bytes, chrono, clap-2.34.0, const-hex, const-oid, crossbeam-deque, crossbeam-epoch, ethabi, ethers-core, foldhash, form_urlencoded, futures-channel, futures-core, futures-util, h2, hashbrown-0.15.2, hashbrown-0.16.1, http-0.2.12, http-body, httparse, httpdate, hyper, iana-time-zone, icu_collections, icu_normalizer, idna, idna_adapter, impl-serde, indexmap, itertools-0.13.0, itoa, jsonrpsee-core, jsonrpsee-types, k256, keccak-asm, log-mdc, log4rs, lru, lz4_flex, matchit, memchr, mime, mio, native-tls, num_cpus, nybbles, once_cell, openssl, openssl-sys, parking_lot, parking_lot_core, percent-encoding, primitive-types, rand-0.8.5, rand_chacha-0.3.1, rand_core-0.6.4, rayon, rayon-core, revm-bytecode, revm-context, revm-context-interface, revm-handler, revm-inspector, revm-interpreter, revm-state, ripemd, rmp-serde, rocksdb, ruint, rust_decimal, rustc-hex, sec1, secp256k1, secp256k1-0.29.0, secp256k1-0.30.0, secp256k1-sys, secp256k1-sys-0.10.0, serde, serde_core, serde_json, serde_path_to_error, sha2, shlex-1.3.0, signal-hook-registry, slab, smallvec, socket2, socket2-0.4.10, socket2-0.5.7, subtle, sysinfo, textwrap, threadpool, tiny-keccak, tokio, tokio-native-tls, tokio-util, tower-0.4.13, tracing-core, unicode-width, url, want, zmij.

`hl-visor` shows 72 crates (list in the extract file named in section 11); jemalloc statistic strings are present in the visor.

## 3. First-party module tree

**Observed** from panic-location paths (179 in `hl-node`). A file appears only if it has a panic site, so the tree is partial.

- `base/src/`: api_secrets, api_url, bucket_guard, build_mode, c_guard, chain_ext, cid, crit_msg, curl, daily_liner, data_cache, ema_tracker, file_mod_time_tracker, fodname, fu, http_client, `l1_map/entry`, lazy_mutex, liner, lock_id, log/handle, log/state, lu, production, quorum_policy, ren, shell, short_string, singleton_set, slack_alert, time, u, visor_version, wallet
- `db/src/`: block_reader, db_home, db_hub, owned_db_home, rocks_db
- `evm_rpc/src/`: evm_rpc, evm_store, evm_write_forwarder, expensive_call_limiter, method_router, reth_rpc_helpers_copied
- `global_constants/src/`: aws_name, static_config
- `info_server/src/`: abci_state_info_handler, f_types/position, handle_request, handler, router, save_l4_snapshots, user_ip
- `l1/src/abci/`: **abci_hash**, **engine**, **hash_signature_tracker**, **state**
- `l1/src/action/`: rmp_signable, user_outcome, vault_transfer, vote_global, withdraw3
- `l1/src/`: agent_tracker, asset/pdi, bole/user_state, book/book/{impl_insert_order, mod}, book/book_orders, book/level, books, bridge2, bridge_request, chain_ext, clearinghouse/{cl_trait, clearinghouse, impl_first_dex, margin_table, oracle/{oracle, oracle_kind, reference_oracle}, position}, dex_registry/{clearinghouses, dex_registry, perp_dex}, **evm/{evm_db, evm_state, hash, hyper_evm}**, exchange/{begin_block, end_block, exchange, impl_abstraction, impl_bole, impl_global, impl_ledger, impl_outcome, impl_outcome_deploy, impl_spot_deploy, impl_trading, impl_user, impl_vault, simulate_portfolio_margin, stake_requirement}, fee_settlement, fees/{compute, fees}, hyperliquidity, nonce_set, perp_meta, qtys/{impl_ntl, impl_sz, impl_wei, mod}, raw_vlm, scaled_vlm, simulate_panic, slab/slab, spot_clearinghouse/{cl_trait, impl_outcome, spot_clearinghouse, types}, spot_meta, staking, sub_account, utils, vault/mod, wire_qty
- `net_utils/src/`: async_sleep_retry, channel, ip_semaphore, rate_limiter, rw_lock, tcp/{lz4_stats, read, tcp_client, tcp_listener, tcp_stream, traffic_recorder, write}
- `node/src/`: abci_latency_sampler, abci_stream, artifact, aux, channel, connections, consensus/{config, execution_state, heartbeat_tracker, latency_samplers, liner, mempool, network, node_ips, rpc, server, signed, state, timer, types, validator_set, validator_stakes}, **evm_kvs**, firewall_ips, gossip_config, gossip_rpc, gossip_rpc_client, group_and_seq_sampler, hl_node, **local_abci_state**, node, node_port, nv_stream, pager_duty, resource_monitor, startup, stream_msg, utils, visor_time_lock

`hl-visor`: `base/src/` (a subset of the above plus `binary_download`, `recver`, `sender`), `global_constants/src/`, `net_utils/src/`, `node/src/{child, utils, visor, visor_server}`.

The naming `abci`, `begin_block`, `end_block` is a Tendermint vocabulary kept as names. No Tendermint or CometBFT crate is linked; consensus is first-party (`node/src/consensus/*`). Observed.

## 4. State structure

### The struct inventory

**Observed**: serde's `expecting` strings (`struct X with N elements`) give 449 struct names with their field counts. The ones that matter here:

| Struct | Fields | Struct | Fields |
|---|---|---|---|
| `AbciStateDe` | 1 | `HyperEvm` | 16 |
| `Exchange` | 58 | `EvmState` | 2 |
| `Locus` | 16 | `LtHashes` | 3 |
| `Context` | 13 | `LtHash` | 3 |
| `Clearinghouse` | 19 | `HashSignatureTracker` | 6 |
| `SpotClearinghouse` | 14 | `HardforkHashTracker` | 2 |
| `Book` | 8 | `HashHardQuorum` | 3 |
| `Level` | 6 | `ColdQuorumL1Hash` | 3 |
| `Slab` | 3 | `CStaking` | 26 |
| `UserStates` | 6 | `Bridge2` | 14 |
| `Vault` | 13 | `ExchangeMisc` | 13 |
| `Mempool` | 2 | `VisorTimeLock` | 4 |
| `Header` (EVM) | 23 | `EvmArchiveBlock` | 5 |

Field names are stored as one unterminated blob per struct and loaded by direct `lea`, so they were recovered by splitting each blob at the addresses the code references. The order is the blob order. A name the compiler deduplicated into another string can be missing.

**`AbciState`**: one field, `exchange` (string referenced at 0x23b4665 in the state writer). Observed.

**`Exchange`** (58 fields, 56 names recovered; eight copies of the blob, for example at file offset 0x5c94f0): `locus`, `perp_dexs`, `spot_books`, `agent_tracker`, `funding_distribute_guard`, `funding_update_guard`, `sub_account_tracker`, `allowed_liquidators`, `bridge2`, `staking`, `c_staking`, `funding_err_dur_guard`, `max_order_distance_from_anchor`, `scheduled_freeze_height`, `cancel_aggressive_orders_at_open_interest_cap_guard`, `last_hlp_cancel_time`, `post_only_until_time`, `post_only_until_height`, `spot_twap_tracker`, `user_to_display_name`, `book_empty_user_states_pruning_guard`, `user_to_scheduled_cancel`, `hyperliquidity`, `spot_disabled`, `prune_agent_idx`, `max_hlp_withdraw_fraction_per_day`, `hlp_start_of_day_account_value`, `pvs`, `register_token_gas_auction`, `perp_deploy_gas_auction`, `spot_pair_deploy_gas_auction`, `hyper_evm`, `vtg`, `begin_block_logic_guard`, `user_to_evm_state`, `multi_sig_tracker`, `reserve_accumulators`, `partial_liquidation_cooldown`, `evm_enabled`, `validator_l1_vote_tracker`, `staking_link_tracker`, `action_delayer`, `default_hip3_limits`, `hip3_stale_mark_px_guard`, `disabled_precompiles`, `hip3_no_cross`, `initial_usdc_evm_system_balance`, `validator_l1_stream_tracker`, `user_to_evm_to_l1_wei_remaining`, `hil`, `oh`, `pt`, `pmi`, `pmn`, `gat`, `msc`.

**`Locus`** (16 fields, abbreviated serde names): `ctx`, `cls`, `scl`, `ftr`, `ust`, `chn`, `pdl`, `uaR`, `blp`, `qus`, `ctr`, `uac`, `vlt`, `hcm`, `pmu`, `msc`. By the types that follow in the hash tree, `ctx` is the `Context` (13 fields: height, round, prev_time, next_twap_id, system_nonce, hardfork and others; 7 names recovered), `cls` the clearinghouses, `scl` the spot clearinghouse, `vlt` the vaults. The expansion of the other abbreviations is not established.

Other structs, partial: `Clearinghouse` (`oracle`, `total_net_deposit`, `total_non_bridge_deposit`, `perform_auto_deleveraging`, `adl_shortfall_remaining`, `bridge2_withdraw_fee`, `daily_exchange_scaled_and_raw_vlms`, `halted_assets`, ...), `Book` (`halfs`, `oid_to_key`, `cloid_tracker`, `bod`, `asset`, `last_trade_px`), `UserStates` (`user_to_state`, `users_with_positions`, `check_all_users_for_liquidatables`, `asset_to_oi_szi`, `open_order_tracker`, `ar`), `PerpDex` (`books`, `funding_tracker`, `twap_tracker`, `perp_to_annotation`), `Bridge2` (`eth_id_to_deposit_votes`, `finished_deposits_data`, `withdrawal_signatures`, `withdrawal_finalized_votes`, `finished_withdrawal_to_time`, ...), `CStaking` (`stakes`, `allowed_validators`, `broadcasters`, `validator_to_profile`, `delegations`, `proposals`, `jailed_signers`, `pending_withdrawals`, `validator_to_state`, ...).

**Inferred, high**: the whole L1 state (order books, positions, balances, vaults, staking, the bridge, validator vote trackers) is one owned tree of Rust values rooted at `Exchange`. Short serde names (`ctx`, `cls`, `hil`, `oh`) are a sign that field names are written into the snapshot (a map per struct) and were shortened to save space; confidence medium.

### Maps: BTreeMap or HashMap

There are no symbols, so type names are not available. Three pieces of evidence:

1. **Observed**: the hash routine of a map type in the state (0x41b3760, object size 0x20) reads two forms. If the first word is `0x8000000000000000` it iterates with 0x3819f20, which is the standard-library B-tree iterator (leaf length as `u16` at node offset 0xba, descent through edge pointers at offset 0xc0, parent link at offset 0). Otherwise it treats the object as `{cap, ptr, head, len}` and walks two slices with wrap-around, which is a `VecDeque`. Both are walked in stored order. The routine contains no call to a sort.
2. **Inferred, medium-high**: this two-form map is the first-party `base/src/l1_map` type: a sorted sequence for one case and a `BTreeMap` for the other, behind one interface. Which case uses which form (size threshold or construction path) was not determined.
3. **Observed**: the engine's table of computed hashes by height (0x24fcf90) is a `BTreeMap<u64, [u8; 32]>`: a linear key search over `u64` keys at node offset 0x168, length at 0x1c2, edges at 0x1c8, values of 32 bytes.

`hashbrown`, `indexmap` and `foldhash` are linked too, and the consensus side uses hash maps by name (`block_hash_to_signed_block`, `tx_hash_to_tx`). Whether any hash map sits inside the hashed `Exchange` was not determined. No hash-then-sort step was seen in the one map routine read; one routine is not the whole state.

The order book has its own containers: `l1/src/slab/slab.rs` (`Slab`, 3 fields), `Book.halfs`, `Level` (6 fields), `oid_to_key`.

## 5. State hash

All of this section is **Observed** by disassembly unless marked. The annotated listings of every function named here are saved (section 11).

### The call chain

| Address | Role |
|---|---|
| 0x27dfec0 | Engine step after a block (`l1/src/abci/engine.rs`). Decides whether to hash at this height, then stores, saves and reports. |
| 0x2cafa70 | `l1/src/abci/abci_hash.rs:28`. Times the work, builds the hash tree, reduces it to 32 bytes. |
| 0x2ba0c50 | Wrapper that enters tokio `block_in_place` (`base/src/u.rs:531`). |
| 0x2b574e0 | Collects 73 field pointers of the `Exchange` (16 `Locus` fields and 57 others), allocates 58 empty slots of 24 bytes, and logs `computed exchange abci hash` (string at 0x60b4fc) with height and elapsed time. |
| 0x2c72090 | Pairs each of the 58 groups with a trait vtable (0x6300ac8 for `Locus`, then 0x6300af0 to 0x63011d0, stride 0x28). |
| 0x2b2a160, 0x2da51f0 | rayon parallel bridge over the 58 (slot, group) pairs (`rayon/src/slice/mod.rs:984`, `rayon/src/vec.rs:221`). |
| 0x2c44f80 | Worker closure: create the slot through vtable `+0x20` if empty, then feed the object through vtable `+0x18`. |
| 0x13fc450 | Turns the builder tree into a tree of hashes: flush and finalise every leaf. |
| 0x44d36f0 | Serialises the tree of hashes and takes one BLAKE3 over it: the 32-byte result. |

### Leaves

- A leaf slot (constructor 0x13fb8d0) is a heap block of 0x798 bytes: a byte buffer with capacity 0x8000 (32 KiB), an error flag and a `blake3::Hasher` (0x778 bytes). The hasher is initialised from the BLAKE3 IV at 0x45ff80 (`6a09e667 bb67ae85 3c6ef372 a54ff53a 510e527f 9b05688c 1f83d9ab 5be0cd19`, little-endian words) with the SIMD platform chosen by 0x15f1810.
- The update function is 0x15f0cd0 and holds panic locations in `z_vendor/blake3/src/lib.rs` (lines 861, 863, 1240, 1258, 1283, 1300, 1301). Finalise is 0x15f1600. The hasher starts from the IV constant with zeroed counters, which is what `Hasher::new()` does. **Inferred, high**: plain BLAKE3 with no key and no derive-key context (a keyed hasher would load its key words from somewhere other than the IV, and no context string is hashed first).
- Feeding an 8-byte value (0x13fbbb0) appends the 8 raw bytes to the buffer and flushes to the hasher when the buffer is full. The error text is `hash error: {}`. So leaf input is a fixed-width binary encoding, not MessagePack. **Inferred, medium**: this is the encoder of `bincode-fork`.

### Inner nodes

- A struct is a node with one child per field. The node arity equals the serde field count for the four structs whose position among the 58 groups is known by field name: `Locus` 16, `HyperEvm` 16, `Bridge2` 14, `CStaking` 26. Two more nodes under `Locus` have the arity of `Context` (13) and `Clearinghouse` (19) and are taken to be those types on that basis alone.
- A map is a node with three children: every key in iteration order goes to child 0, every value to child 1, and the length to child 2 (0x41b3760 calling 0x44b90a0 with keys, values and length).
- All objects of one group feed the same slot, and a struct value inside a map spreads its fields over the persistent children of the value slot. **Inferred, medium-high**: the tree shape is fixed by the types and does not grow with the data. Each leaf hasher consumes one column: for example all values of one field across all users. A leaf is one sequential BLAKE3 stream, however many entries the map has.

### The 58 top-level groups

Classified from the slot constructor of each group's vtable. The pairing with field names assumes the group order is the serde field order; the arities above support it.

`locus` node(16), `perp_dexs` node(2), `spot_books` node(2), `agent_tracker` node(5), `funding_distribute_guard` node(2), `funding_update_guard` node(2), `sub_account_tracker` node(2), `allowed_liquidators` node(2), `bridge2` node(14), `staking` node(1), `c_staking` node(26), `funding_err_dur_guard` node(3), `max_order_distance_from_anchor` leaf, `scheduled_freeze_height` node(2), `cancel_aggressive_orders_at_open_interest_cap_guard` node(2), `last_hlp_cancel_time` leaf, `post_only_until_time` leaf, `post_only_until_height` leaf, `spot_twap_tracker` node(3), `user_to_display_name` node(3), `book_empty_user_states_pruning_guard` node(2), `user_to_scheduled_cancel` node(3), `hyperliquidity` node(2), `spot_disabled` leaf (1 byte), `prune_agent_idx` leaf, `max_hlp_withdraw_fraction_per_day` leaf, `hlp_start_of_day_account_value` node(2), `pvs` node(2), three gas auctions node(2) each, `hyper_evm` node(16) (object size 0x26d8), `vtg` node(3), `begin_block_logic_guard` node(2), `user_to_evm_state` node(3), `multi_sig_tracker` node(1), `reserve_accumulators` node(3), `partial_liquidation_cooldown` node(2), `evm_enabled` leaf (1 byte), `validator_l1_vote_tracker` node(4), `staking_link_tracker` node(1), `action_delayer` node(6), `default_hip3_limits` node(6), `hip3_stale_mark_px_guard` node(2), `disabled_precompiles` node(2), `hip3_no_cross` leaf (1 byte), `initial_usdc_evm_system_balance` node(2), `validator_l1_stream_tracker` node(1), `user_to_evm_to_l1_wei_remaining` node(3), `hil` node(4), `oh` node(2), `pt` node(5), `pmi` node(2), `pmn` leaf, `gat` node(1), `msc` node(6), two unnamed: node(6), node(13).

A node(2) on a small object is an `Option` or a two-field wrapper; a node(3) on a 0x20-byte object is a map.

### The root

- 0x13fc450 walks the builder tree. A leaf becomes its 32-byte BLAKE3 output (it panics with `hash error` if the leaf's error flag is set). A node becomes a list of (index, child) pairs.
- 0x44d36f0 serialises that tree into a byte vector with a serialiser whose depth limit is 0x400 (**Inferred, high**: `rmp-serde`, whose default depth is 1024). Each leaf is written as a 66-character string, `0x` and 64 hex digits (`const-hex` at 0x2e19c10). One BLAKE3 over those bytes gives the result.
- 0x2cafa70 then hands the tree, the height and the 32-byte result to 0x248c640, a recorder at engine offset 0x330. **Inferred, medium**: the per-field hashes are kept so that two nodes that disagree can find the field that differs. The names `abci_hashes` and a record with `height`, `abci_digest`, `exchange_abci_hash` (referenced at 0x27216cb to 0x2721717) fit this.

### When it runs

In 0x27dfec0 the height `h` is read from the state (`[state+0x28]`), then:

- `h * 0xd288ce703afb7e91`, rotated right by 4, is compared with `0x68db8bac710cc`. This is the compiler's test for `h % 10000 == 0` (the constant is the inverse of 625 modulo 2^64, and the bound is `(2^64 - 1) / 10000 + 1`).
- If a freeze height is set (`[state+0x10e0] == 1`) and equals `h`, the same path is taken. A freeze height below `h` fails `assertion failed: freeze_height >= self.locus.context.height()`.
- Otherwise the hash is computed only if `h % [state+0x39c0] == 0`. The divisor is a field of the state; its value is not in the binary.
- In one engine mode (`[engine] == 2`) the function returns without hashing.

So the full rehash runs at every multiple of 10,000 blocks, at a freeze, and at every multiple of a state-held interval. The README states that snapshots are written every 10,000 blocks, which matches the first condition.

### "exchange abci hash", "abci digest" and "L1 hash"

- **Observed**: after the tree hash, only on the 10,000-block and freeze paths, 0x23a5b70 saves the state (label `periodic` or `freeze`; log fields `desc`, `periodic_fln`, `fln`, `height`; then `linked abci state`) and returns the serialised bytes. 0x39cbfe0 then computes `BLAKE3( BLAKE3(serialised bytes) || H )`, where `H` is a 32-byte value copied from the output buffer of 0x2cafa70, and logs `computed l1 hash: {}` with height and elapsed time (string at 0x4398ac).
- **Inferred, medium-high**: `H` is the tree hash of this section (the buffer is the out-parameter of 0x2cafa70; no write to it was seen in between, but the intervening code was not read line by line). The L1 hash therefore binds both the exact snapshot bytes and the type-shaped hash.
- **Inferred, medium**: "abci digest" is the name of the value agreed between validators at the more frequent interval, and "L1 hash" the one at snapshot heights. The exact bytes of the abci digest (whether it is the tree hash alone or a hash of it with other fields) were not established.

### What a node does with the result

- **Observed**: messages `new abci digests reached quorum`, `Abci digest mismatch computed={} quorum={}`, `L1 hash mismatch computed={} quorum={}`, `L1 hash height mismatch: state={} quorum={}`, `cold quorum l1 hash mismatch: computed={} quorum={}`, and the error names `L1HashHeightMismatch`, `L1HashMismatch`, `AbciDigestMismatch`, `L1HashNoQuorum`.
- **Observed**: on a digest mismatch the code at 0x27dfa70 to 0x27dfb7b (the out-of-line part of the function that calls 0x27dfec0 at 0x27df942; same function by layout, Inferred, high) writes the state to `/tmp/abci_state_bad_abci_digest.rmp` and an EVM database checkpoint to `/tmp/evm_db_bad_abci_digest`, then logs `computed abci digest at height={} {} does not match quorum value {}. Saved state at height={} to {} and checkpoint to {}`.
- **Observed**: actions `VoteL1HashAction(height, l1Hash, signature)` and `VoteAbciDigestAction(height, abciDigest, signature)`; `HashSignatureTracker` (6 fields, with `hot_user_to_signature`, `hard_voter_to_signature`), `HashHardQuorum` (3 fields), `HardforkHashTracker` (2 fields), `ColdQuorumL1Hash(id, q, l1_hash)`, the global vote `SetL1HashAdditionalRequirements`, the Exchange fields `validator_l1_vote_tracker` and `validator_l1_stream_tracker`.

## 6. Snapshots, persistence and bootstrap

### Snapshot of the L1 state

- **Observed**: path templates `{}/{}/{}.rmp` (0x43ab94) with the directory name `periodic_abci_states` (string record at 0x63184b8, used in 0x27dfec0 at 0x27e0731), `{}/hyperliquid/abci_checkpoints/{}/{}.lz4` (0x43bcae), `{}/hyperliquid_data/freeze_abci_height`, `{}/data/{}`.
- **Observed**: the state writer (0x2ba2e90, `l1/src/abci/state.rs:151`, log `serialized abci state` with height and elapsed time) calls 0x23b4490, which compares the file extension with `rmp`, writes the field `exchange`, and also holds a `serde_json` serialiser path. The same routine therefore serves `.rmp` and JSON output, which is what `translate-abci-state in.rmp out.json` in the README needs.
- **Observed**: a log line with `[abci_state.hardfork_height(): {}] @ [height: {}] @ [l1_hash: {}] @ [serialized_len: {}] @ [checkpoint_dir: {}]` (0x4399dc).
- **Inferred, high**: a snapshot is the whole `Exchange` serialised in one pass; there is no page store or delta format for the L1 state. No such format appears among the crates or strings.
- **Inferred, medium**: `.lz4` files under `abci_checkpoints` are the same serialisation compressed with `lz4_flex`. The writer of that path was not read.

### EVM database and its checkpoints

- **Observed**: `{}/evm_db_hub_fast`, `{}/evm_db_hub_slow`, `{}/hyperliquid_data/db_hub`, `{}/checkpoint`, `{}/CHECKPOINT_COMPLETE`, `{}/CHECKPOINT_COMPLETE_{}`, `{}/data/daily_evm_checkpoints/{}/{}_{}.tar`, `/tmp/evm_state_checkpoints_{}_{}_{}.tar`, `{}/lt_hashes.json`; messages `pruning old evm state checkpoints: n_keep={}, first={}, last={}`, `removing unverified evm kvs checkpoint: {}`, `no checkpoints to load: {}`, `unable to load any current checkpoint from {} {}`, `Could not create checkpoint object.`, `rocks db error: {}`, `evm kvs large kv`; RocksDB's own `checkpoint_impl.cc`.
- **Inferred, medium-high**: an EVM snapshot is a RocksDB checkpoint (hard links to SST files) with a completion marker file and the three lattice hashes written beside it as JSON; daily checkpoints are packed as tar files. Column families and key layout were not examined.

### Bootstrap and replay

- **Observed**: `no checkpoints to load`, `could not read abci state from {}: {}`, `use an abci state within {} seconds to ensure node_ips are up to date. abci_state_time={}`, `peers are still missing client blocks, restarting to fetch a new abci state: {}`, `bootstrap ended at round {} instead of {}, is peer malicious?`, `bootstrap query timeout: {}`, `skipping client block that could not be filled, the next client block will bootstrap it: {}`, `received rocksdb from tcp stream`, `[tcp_greeting: {}] @ [is_abci_state: {}]`, `Wrong fast forward speed!`, `replay/{}_{}`, `{}/hyperliquid_data/replay_deploy_cold_quorum/{}.json`, thread names `spawn_slow_abci_driver_apply_block`, `spawn_slow_abci_driver_write_greeting`.
- **Inferred, medium**: a node starts from an abci state taken from disk or sent by a peer in a TCP greeting (with the EVM RocksDB sent as a stream), and then applies client blocks from the round after the state. There is no sign of state sync by Merkle proof or by chunks with proofs; the check on a received state is the quorum-signed hash. Peer links compress with LZ4 (`net_utils/src/tcp/lz4_stats.rs`).

### Command line

**Observed** (blob near file offset 0x9229e3): subcommands `run-non-validator`, `translate-abci-state` (`in-fln`, `out-fln`), `compute-l4-snapshots` (`include-users`, `include-trigger-orders`), `compute-referrer-states` (`abci-state-fln`), `send-signed-action`, `staking-withdrawal`, `check-reachability`, `change-validator-profile`, `approve-non-expiring-agent`; flags `write-trades`, `write-fills`, `write-raw-book-diffs`, `write-order-statuses`, `write-misc-events`, `write-hip3-oracle-updates`, `write-user-clearinghouse-states`, `write-system-and-core-writer-actions`, `disable-output-file-buffering`, `batch-by-block`, `stream-with-block-info`, `serve-eth-rpc`, `serve-evm-rpc`, `serve-info`, `replica-cmds-style`, `num-snapshots`. `clap` is version 2.34.0. The strings `run-validator` and `staking-deposit` do not occur whole in the string extract; the compiler may have merged them into other strings, so their absence proves nothing.

## 7. Consensus and what is signed

String evidence only; no consensus code was disassembled.

- **Observed** field sequences from `Debug` implementations, in code order: a block with `round`, `proposer`, `tx_hashes`, `time`, `qc`, `tc`, `hash`, `parent` (and a jailed-validators field); `Qc { hardfork, round, certified_parent_round, committed_round, block_hash, signatures }`; `Tc { round, high_qc, signatures }`; a commit proof with `signed_block` and `commit_proof`; node state with `last_vote_round`, `last_commit_round`, `qc_round`.
- **Observed** error texts: `Failed to verify qc signature`, `Qc does not have quorum`, `Tc does not have quorum`, `Timeout has bad qc`, `Client block tx hashes do not match block`, `Client block missing commit proof`, `Commit proof block invalid child qc`, `Commit proof block invalid grandchild qc`, `Commit proof blocks are not from consecutive rounds`, `Qc round is before hardfork round`.
- **Inferred, high**: a HotStuff-family protocol with quorum and timeout certificates and a commit rule over a block, its child and its grandchild in consecutive rounds.
- **Observed**: no field named for a state or application hash appears in the recovered block and certificate field lists.
- **Inferred, medium**: a block commits to its transactions and its ancestry, not to the resulting state. The state hash is agreed afterwards by validators sending signed vote actions (`VoteL1HashAction`, `VoteAbciDigestAction`) that are themselves transactions, gathered in `HashSignatureTracker` until a quorum. A caution: a field can be absent from a `Debug` output and still be in the struct, so "not in the block" is not proven.

## 8. HyperEVM state

- **Observed**: `HyperEvm` has 16 fields: `state2`, `latest_block2`, `small_block_context`, `big_block_context`, `is_initialized`, `l1_to_evm_native_token_queue`, `l1_to_evm_erc20_queue`, `l1_transfers_enabled`, `disabled_core_writer_actions` and seven short names (`put`, `ul`, `ub`, `ft`, `rrb`, `dt`, `cwr`). In memory it is 0x26d8 bytes and its first child in the hash tree is a 0x1b40-byte object with two children, matching `EvmState` (2 fields).
- **Observed**: `LtHashes` has `accounts_hash`, `contracts_hash`, `storage_hash`; `LtHash` has three fields, two of them `n_elements` and `n_bytes`. The routine that writes `{}/lt_hashes.json` (0x3955c10, `l1/src/evm/hash.rs:68`) copies three blocks of 0x810 bytes from offsets 0xf8, 0xa00 and 0x1308 of the EVM state. 0x810 is 2,048 bytes plus two 8-byte counters.
- **Inferred, medium**: each `LtHash` is a lattice-based homomorphic set hash of 2,048 bytes (1,024 lanes of 16 bits in the usual construction) with a count of elements and of bytes. Adding or removing one account, one contract or one storage slot updates the hash in place, so the EVM state is hashed incrementally and without ordering. The lane arithmetic and the function that expands an element into 2,048 bytes were not located; BLAKE3's extendable output is the usual choice and BLAKE3 is linked, but that is a guess.
- **Observed**: an enum `EvmDbSerde` with the variant `NoEvmDb`; `DbAccountInfo`; `EvmArchiveBlock` (`block`, `system_txs`, `read_precompile_calls`, `highest_precompile_address`); a block wire type with a variant named `Reth115`.
- **Inferred, medium-high**: the serialised `Exchange` does not carry the EVM accounts and storage. They live in RocksDB, and the `Exchange` carries the `LtHashes` that commit to them. This is why a state mismatch dump writes both an `.rmp` file and a RocksDB checkpoint.
- **Observed**: `alloy-trie`'s `hash_builder`, `root.rs` and `proof/retainer.rs` are linked, and the EVM `Header` type has `stateRoot`, `receiptsRoot`, `withdrawalsRoot`, `requestsHash`.
- **No evidence found** that a Merkle Patricia state root over all accounts is maintained: no trie node tables or trie database strings (searched for `mdbx`, `trie` table names and reth's trie crates among crates and strings; only `alloy-trie` and `nybbles` are present). **Inferred, medium**: `alloy-trie` serves the ordered roots of a block (transactions, receipts) and possibly proofs for the RPC. What value the `stateRoot` header field holds was not determined.

## 9. Design choices visible in the binary

| # | Choice | Grade |
|---|---|---|
| 1 | The L1 state is one owned in-memory Rust struct (`Exchange`, 58 fields). A snapshot is that struct written whole as MessagePack, every 10,000 blocks. | Observed (inventory, writer, cadence constant); "whole" Inferred, high |
| 2 | No Merkle tree over the L1 state. The state hash is a full recompute over the live struct. | Observed |
| 3 | The hash is BLAKE3 throughout: one buffered BLAKE3 stream per primitive column, run in parallel over the 58 top-level fields with rayon, on a blocking section of the async runtime. | Observed |
| 4 | The hash tree follows the types, not the keys: a struct is a node per field, a map is (all keys, all values, length). The tree has a fixed shape; its size does not depend on the number of users or orders. | Observed for the routines read; general rule Inferred, medium-high |
| 5 | The root is BLAKE3 over a MessagePack encoding of the tree of leaf hashes written as hex strings, and the tree of per-field hashes is kept beside the root. | Observed; the purpose (locating a divergence) Inferred, medium |
| 6 | The hashing encoding is separate from the snapshot encoding (fixed-width bytes into the leaves, MessagePack for the file), and the L1 hash is `BLAKE3(BLAKE3(snapshot bytes) \|\| tree hash)`. | Observed; identity of the second input Inferred, medium-high |
| 7 | Hash cadence: every 10,000 blocks, at a freeze height, and at a state-held interval. Not per block. | Observed |
| 8 | Agreement on the state hash is by validator-signed vote actions with a quorum tracker; a node that disagrees dumps its state and an EVM checkpoint. The block field lists show no state hash. | Observed strings; "not in the block" Inferred, medium |
| 9 | State maps are ordered: a first-party map type with a sequence form and a `BTreeMap` form, hashed in stored order with no sort. | Observed in one instantiation; Inferred for the rest, medium |
| 10 | The EVM state is in RocksDB and enters the L1 hash through three 2,064-byte incremental `LtHash` values, not through a Merkle Patricia root. EVM snapshots are RocksDB checkpoints. | Observed sizes and strings; mechanics Inferred, medium |
| 11 | Binary upgrades are gated by the visor: a GPG signature, then a quorum of signatures over an index and the Keccak-256 of the binary, and an index that must increase. | Observed (strings, and the Keccak-256 match computed here) |

Cross-check with the README: it agrees on the 10,000-block snapshot cadence, the `periodic_abci_states/{date}/{height}.rmp` path, `translate-abci-state`, `compute-l4-snapshots`, the output flags, `c_staking` as part of the snapshot, and the visor verifying the node binary. The README says nothing about hashing. Its 128 GB memory requirement is consistent with a state held whole in memory.

## 10. Limits and open questions

### Not feasible or not done

- Decompiling the 82 MB of stripped, optimised Rust in `.text`. Only the functions named in this note were read.
- The exact field order and types of all 449 serde structs, and the full name of every abbreviated field.
- The exact bytes fed to every leaf (the canonical encoding of each type), and so an independent recomputation of a hash.
- Anything that needs execution: translating a real snapshot, observing the value of the state-held hash interval, measuring hash time.
- GPG verification of the `.asc` files (no `gpg` on the machine) and verification of the signatures inside `node_metadata.json`.
- A reading of the Hyperliquid website's Terms of Use.
- radare2, rizin and Ghidra were not installed; `llvm-objdump` and scripts were enough for the questions asked.
- A UTF-16 string scan was run on both files and found only table data, no text.

### Open questions

1. The exact content of the "abci digest": the tree hash alone, or a hash of it with other fields.
2. The value and the name of the interval at state offset 0x39c0 that sets the more frequent hash cadence.
3. The quorum rule of `HashSignatureTracker` and `HashHardQuorum`, and what happens to the chain when a quorum does not form.
4. The `LtHash` arithmetic and element expansion, and when the three hashes are updated (per transaction or per block).
5. What the EVM `stateRoot` header field contains.
6. RocksDB column families and key layout; the split between `evm_db_hub_fast` and `evm_db_hub_slow`.
7. When the map type uses its sequence form and when its `BTreeMap` form, and whether any hash map is inside the hashed state.
8. Whether the snapshot writes structs as maps with field names or as arrays.
9. Why much of the code appears twice in the binary (for example the hash-tracker code near 0x27dxxxx and again near 0x53dxxxx, and eight copies of the `Exchange` field-name blob). Candidates: one copy per serialiser, or a validator and a non-validator build of the same generic code.
10. The writer of `abci_checkpoints/*.lz4` and how it differs from the periodic `.rmp` files.
11. Block and transaction storage on disk (`db/src/block_reader.rs`, the `replica_cmds` files of the README) was not examined.

## 11. Files

All paths are absolute. The large listing `hl-node.disasm.txt` (779 MB) and its index were deleted to save space; `regen.sh` rebuilds them in a few minutes. Disk use after cleanup is about 250 MB.

### Binaries and metadata (untrusted data, never executed, mode 0644)

- `/private/tmp/claude-501/-Users-josspeters-repo-opsagent/521e1878-369e-4634-9940-3b460efaf39a/scratchpad/hl-binary/hl-node`
- `/private/tmp/claude-501/-Users-josspeters-repo-opsagent/521e1878-369e-4634-9940-3b460efaf39a/scratchpad/hl-binary/hl-node.asc`
- `/private/tmp/claude-501/-Users-josspeters-repo-opsagent/521e1878-369e-4634-9940-3b460efaf39a/scratchpad/hl-binary/hl-visor`
- `/private/tmp/claude-501/-Users-josspeters-repo-opsagent/521e1878-369e-4634-9940-3b460efaf39a/scratchpad/hl-binary/hl-visor.asc`
- `/private/tmp/claude-501/-Users-josspeters-repo-opsagent/521e1878-369e-4634-9940-3b460efaf39a/scratchpad/hl-binary/pub_key.asc`
- `/private/tmp/claude-501/-Users-josspeters-repo-opsagent/521e1878-369e-4634-9940-3b460efaf39a/scratchpad/hl-binary/node_metadata.json`
- `/private/tmp/claude-501/-Users-josspeters-repo-opsagent/521e1878-369e-4634-9940-3b460efaf39a/scratchpad/hl-binary/active`

### Extracted text

Directory: `/private/tmp/claude-501/-Users-josspeters-repo-opsagent/521e1878-369e-4634-9940-3b460efaf39a/scratchpad/hl-extract/`

| File in that directory | Content |
|---|---|
| `hl-node.strings.n4.txt`, `hl-node.strings.n6.txt` | strings with hex file offsets |
| `hl-node.vendor_crates.txt`, `hl-node.vendor_files.txt`, `hl-node.crates_oneline.txt` | crates and their source files seen in paths |
| `hl-node.firstparty_paths.txt`, `hl-node.other_paths.txt` | first-party and toolchain source paths |
| `hl-node.serde_structs.txt` | 449 serde structs with field counts |
| `hl-node.struct_fields.txt`, `hl-node.str_arrays.txt` | approximate field-name lists |
| `hl-node.refstrings.txt`, `hl-node.refs_codeorder.txt` | strings that code references, by address and in code order |
| `hl-node.xrefs_rodata.txt`, `hl-node.xrefs_datarelro.txt`, `hl-node.relocs.txt` | cross-reference indexes and relocations |
| `hl-node.exchange_hash_groups.txt` | the 58 top-level hash groups with size and node arity |
| `hl-node.hashtree_locus.txt`, `hl-node.hashtree_hyper_evm.txt` | hash tree walks from the `Locus` and `HyperEvm` vtables |
| `key_functions/hl-node.fn_<addr>.txt` | annotated listings of 22 functions: 2cafa70, 2ba0c50, 2b574e0, 2c72090, 2b2a160, 2da51f0, 2c44f80, 13fc450, 44d36f0, 13fb8d0, 13fbb00, 13fbbb0, 4278780, 42786d0, 40e1be0, 41b3760, 39cbfe0, 27dfec0, 2ba2e90, 23b4490, 3955c10, 15f1810 |
| `key_functions/hl-node.range_<addr>.txt` | raw listings of address ranges read late: 396e340, 23a5b70, 2ba03d0, 24fcf90, 3819f20, 248c640, 27df400 |
| `hl-visor.strings.n4.txt`, `hl-visor.strings.n6.txt`, `hl-visor.vendor_crates.txt`, `hl-visor.vendor_files.txt`, `hl-visor.firstparty_paths.txt`, `hl-visor.other_paths.txt`, `hl-visor.disasm.txt`, `hl-visor.relocs.txt` | the same for the visor, with its full listing (49 MB) |

### Scripts

Directory: `/private/tmp/claude-501/-Users-josspeters-repo-opsagent/521e1878-369e-4634-9940-3b460efaf39a/scratchpad/hl-tools/`. All take paths as arguments and are run with `python3 -I`.

| Script | Purpose |
|---|---|
| `regen.sh` | rebuild `hl-node.disasm.txt`, its index and the two cross-reference indexes |
| `range.sh START LEN` | disassemble and annotate one address range of `hl-node` without the full listing |
| `fn.sh ADDR [MAXLINES] [--refs] [--nostop]`, `f.py`, `dislib.py`, `disidx.py` | print one annotated function from the full listing (needs `regen.sh` first) |
| `annot.py` | annotate listing lines with the strings and relocation targets they reference |
| `paths.py`, `serde_structs.py`, `str_arrays.py`, `msgs.py`, `region.py`, `grepctx.py`, `utf16scan.py` | string-level inventories |
| `xref_index.py`, `refstrings.py`, `codeorder.py`, `split_blob.py`, `struct_fields.py`, `locations.py` | cross-references, blob splitting, panic-location records |
| `vtables.py`, `hashtree.py`, `exchange_groups.py` | walk the hash trait vtables and classify leaves and nodes |
| `filehash.py` | BLAKE3, Keccak-256, SHA3-256 and SHA-256 of a file (uses the virtual environment `venv` in the same directory, with `blake3` and `pycryptodome` from PyPI) |
| `func.py` | early, slow function printer; superseded by `f.py` |
