# Key share spike: report

**Historical experiment.** The original share scheme was retired. The
[product implementation](../../crates/custody/README.md) supports only Standard
and TDH2a. The independent review cites this standalone benchmark.

15 December 2026. The standalone crate benchmarks the one-coordinate
proposal outside the Rust workspace. See the [original review](../../../docs/security-reviews/secret-custody-independent-review.html#crypto).

## Results in short

- The scheme is short to write. The arithmetic of shares, rotation and join
  is about 70 lines on either curve. Most of the effort went into reading the
  current crate APIs, validating point encodings, and the split HPKE receiver.
- **HPKE compatibility holds on the wire.** The write side is one standard
  `hpke` call. The read side cannot be a library call: `hpke` 0.15.3 has no
  split decapsulation. An RFC 9180 base-mode receiver written by hand is 63
  lines and opens the crate's wraps.
- **The wrap proof weakens the claim.** The proof on a wrap needs the
  ephemeral scalar `r`, and `hpke` 0.15.3 does not hand it out. The spike gets
  it through a replay RNG that depends on an undocumented detail of the crate.
  With the proof, the sender is best written by hand as well.
- **Ristretto255 is 4 to 7 times faster** in WASM and native, and adds less
  to the `.wasm` file. It has no HPKE KEM, so its KEM is written by hand.
- Each library refuses off-curve and non-canonical points. **Neither refuses
  the identity in its plain decoding.** P-256 also accepts three encodings of
  one point. The spike checks the tag and length itself.
- All 22 tests pass.

## How to run

```sh
export PATH="$HOME/.cargo/bin:$PATH"
cd rust/experiments/keyshares
cargo test                      # 22 tests
cargo test --features tables    # the same with precomputed basepoint tables
./build-wasm.sh                 # six .wasm variants and their sizes
bench/run.sh                    # Node timings of the member side
cargo run --release --example native_timing [--features tables]
```

`cargo test` output, 15 December 2026, Rust 1.100.1 on aarch64-apple-darwin:

```
tests/p256_scheme.rs       9 passed
tests/points.rs            9 passed
tests/ristretto_scheme.rs  4 passed
```

## Layout

| File | Contents | Lines |
|---|---|---|
| `src/nist.rs` | P-256 core: scalars, encoding and validation, rotation, join, partial, completion | 129 |
| `src/nist_hpke.rs` | HPKE write, the two split receivers, the ephemeral-scalar trick | 232 |
| `src/ristretto.rs` | Ristretto255 core and its own KEM | 154 |
| `src/sym.rs` | DEK, value seal with a fixed nonce, outer XChaCha20-Poly1305 seal | 64 |
| `src/wasm.rs` | wasm-bindgen exports of the member side | 115 |
| `tests/` | the tests of the brief and of point validation | 545 |
| `examples/`, `bench/` | fixture, native timing, Node benchmark | 143 |

Lines are non-blank lines after `cargo fmt`. There are no comments except
three pitfalls.

## What was easy and what was hard

| Part | Lines | Effort |
|---|---|---|
| Shares, rotation, groups, join (P-256) | ~70 | Easy. Scalar and point arithmetic with operators |
| Point and scalar decoding (P-256) | ~35 | Hard to get right. The decoders accept more than one wants (see below) |
| HPKE write (standard call) | 27 | Easy |
| HPKE receiver by hand | 63 | Moderate. RFC 9180 §4.1 and §5.1, checked against the crate's sender |
| HPKE receiver through the crate's `Kem` trait | 83 | Moderate. Uses `#[doc(hidden)]` items |
| Ephemeral scalar of a standard wrap | 30 | Awkward. Relies on how the crate draws the ephemeral key |
| Ristretto255 core | 89 | Easy. The same functions as P-256 |
| Ristretto255 KEM | 55 | Easy. HKDF over the shared point, `R` and `S` |
| Outer seal and value seal | 64 | Easy |
| WASM bindings and build | 115 + script | Easy once the `getrandom` feature was known |

The hard part in general was the API churn. `rand_core` 0.10 renamed the RNG
traits (`Rng`, `TryRng`, `CryptoRng`). `elliptic-curve` 0.14 renamed
`EncodedPoint` to `Sec1Point` and `FromEncodedPoint` to `FromSec1Point`, and
deprecated `NonZeroScalar::random` in favour of a `Generate` trait. Code from
memory of the previous versions does not compile. Every call in the spike was
checked against the source of the version used.

## Dependencies

| Crate | Version | Use | Audit status stated in its own README |
|---|---|---|---|
| `p256` | 0.14.0 | P-256 arithmetic (`arithmetic` only) | "never been independently audited" |
| `primeorder` | 0.14.0 | Through `p256`; direct only for the `tables` feature | "never been independently audited" |
| `elliptic-curve` | 0.14.3 | Through `p256` | None stated |
| `hpke` | 0.15.3 | RFC 9180, features `alloc`, `nistp`, `chacha` | No paid audit. Cloudflare reviewed version 0.8 internally |
| `curve25519-dalek` | 5.1.0 | Ristretto255 (`rand_core`) | None stated. The README claims constant-time logic |
| `chacha20poly1305` | 0.11.0 | Value seal, outer seal, Ristretto wrap | One NCC Group audit, 2020, of an earlier version |
| `hkdf` | 0.13.0 | HPKE labels by hand, Ristretto KEM | None stated |
| `sha2` | 0.11.3 | HKDF-SHA256 | None stated |
| `rand_core` | 0.10.1 | RNG traits | None stated |
| `getrandom` | 0.4.4 | `SysRng`; `wasm_js` for the browser | None stated |
| `wasm-bindgen` | 0.2.130 | WASM exports, as in `frontend-rust/core` | None stated |

All versions are pinned with `=` in `Cargo.toml` and in `Cargo.lock`.

Random scalars come from the libraries: `Field::random` on P-256, which does
rejection sampling, and `Scalar::random` on Ristretto255, which reduces 64
bytes. No scalar is reduced by hand.

## HPKE compatibility

The claim: the write side is a standard HPKE call (RFC 9180, DHKEM(P-256,
HKDF-SHA256)), and the read side splits the decapsulation.

**The write side holds.** `wrap_dek` is one call to
`hpke::single_shot_seal_with_rng` with `DhP256HkdfSha256`, `HkdfSha256` and
`ChaCha20Poly1305`, in base mode. The test `the_wrap_is_standard_hpke` opens
a wrap with the crate's own receiver and the combined key `a + b`.

**The read side is not a library call.** `hpke` 0.15.3 decapsulates inside
`Kem::decap(sk, ...)` and takes a whole private key. Nothing between the DH
and the key schedule is public API. Two ways were built, and both open every
wrap in the tests:

1. **By hand** (`open_by_hand`, 63 lines). The member computes
   `a*R + partial`, takes its x-coordinate, and runs DHKEM's
   `ExtractAndExpand`, the base-mode key schedule and the AEAD with `hkdf`,
   `sha2` and `chacha20poly1305`.
2. **Through the crate** (`open_with_crate`, 83 lines). A type `SplitP256`
   implements the crate's `Kem` trait with the same KEM id `0x0010`. Its
   "private key" is the completed DH x-coordinate for one read. The crate then
   runs its own key schedule and AEAD. This uses `Kem::decap`,
   `SharedSecret` and `Kdf::extract_and_expand`, which are all
   `#[doc(hidden)]`. The crate says such items are unstable and asks for a
   pinned patch version.

Way 1 is shorter, uses only stable APIs, and the interop tests pin it to the
crate's sender. It is the better choice.

**The proof on a wrap changes the answer.** The proof that the writer knows
the secret of the wrap is a proof of knowledge of `r` for `R = r*G`. A
standard HPKE call does not return `r`. In `hpke` 0.15.3 the deterministic
encapsulation is compiled only for its own tests. The spike recovers `r` with
`wrap_dek_keeping_ephemeral`. It feeds the call a replay RNG with 32 known
bytes and runs the public `derive_keypair` on the same bytes. This works
because the crate makes the ephemeral key as `DeriveKeyPair(32 random bytes)`.
The crate's own comment says that this definition guarantees no
compatibility. The test `the_writer_can_learn_the_ephemeral_scalar_of_a_standard_hpke_wrap`
pins it.

With the proof, the sender is best written by hand too, about 25 more lines.
The result is then compatible with RFC 9180 on the wire, while neither side is
a library call.

**X25519 does not fit.** The member adds two points: `a*R` and the partial
`b*R`. X25519 carries only the u-coordinate, so the sum is not defined, and
its clamping breaks `s = a + b`. HPKE compatibility therefore means a NIST
curve.

## P-256 against Ristretto255

| | P-256 | Ristretto255 |
|---|---|---|
| Core (shares, rotation, join, encoding) | 129 lines | 89 lines |
| KEM | standard HPKE write + 63-line receiver | 55 lines, both sides |
| Point validation | Own tag and length check needed | Library decoding is enough, plus an identity check |
| Interoperable standard | HPKE (RFC 9180) | None for this KEM |

Sizes of the `.wasm` file after `wasm-bindgen`, `opt-level = "s"`, no
`wasm-opt`. `base` exports only the symmetric member work: a new DEK, the
value seal and open. The curve variants add the write, the completed read and
applying a `delta`.

| Variant | Bytes | gzip -9 | Added over base | Added, gzip |
|---|---|---|---|---|
| base | 63,064 | 19,247 | | |
| p256 (receiver by hand) | 172,756 | 51,771 | +109,692 | +32,524 |
| p256-crate (receiver through `Kem`) | 176,330 | 52,073 | +113,266 | +32,826 |
| p256+tables | 202,550 | 53,411 | +139,486 | +34,164 |
| ristretto | 110,365 | 35,371 | +47,301 | +16,124 |
| ristretto+tables | 145,246 | 65,287 | +82,182 | +46,040 |

The P-256 figure includes the HPKE sender from the `hpke` crate. The
Ristretto table is static data and does not compress. The P-256 table is
built at run time on first use, so it adds code and not data.

Times of the member side in Node 23.7.0, mean of 2,000 runs after 50 warm-up
runs, on the same machine:

| Variant | Completed read | Write | Apply a `delta` |
|---|---|---|---|
| p256 | 368 µs | 962 µs | 319 µs |
| p256+tables | 368 µs | 542 µs | 104 µs |
| ristretto | 88 µs | 143 µs | 65 µs |
| ristretto+tables | 87 µs | 110 µs | 28 µs |

A completed read is: decode `R` and the partial, `a*R + partial`, the KEM
derivation, open the DEK, open the value. The first read after loading took
2.7 ms on P-256 and 1.6 ms on Ristretto255.

Native, release build, the same machine:

| Operation | P-256 | P-256 + tables | Ristretto255 | Ristretto255 + tables |
|---|---|---|---|---|
| Write (wrap a DEK) | 527 µs | 282 µs | 59 µs | 39 µs |
| Primary partial | 172 µs | 173 µs | 30 µs | 28 µs |
| Member completion | 193 µs | 194 µs | 36 µs | 34 µs |

The primary partial is about 5,800 per second per core on P-256 and about
33,000 on Ristretto255.

## Validation of incoming points

| Input | `p256` decoders | Spike, P-256 | `curve25519-dalek` | Spike, Ristretto255 |
|---|---|---|---|---|
| Wrong length | Refused | Refused | Refused (`from_slice`) | Refused |
| Off the curve, uncompressed | Refused | Refused | No such encoding | |
| x with no y, compressed | Refused | Refused | No such encoding | |
| Non-canonical (x ≥ p, or s ≥ p, negative s, high bit) | Refused | Refused | Refused (`decompress`) | Refused |
| Identity | **Accepted** by `AffinePoint::from_bytes` (33 zero bytes) and `from_sec1_point` (`0x00`). Refused by `PublicKey::from_sec1_bytes` and by `hpke` | Refused | **Accepted** (32 zero bytes) | Refused as `Identity` |
| Tag `0x05` (compact, x only) | **Accepted**, also by `AffinePoint::from_bytes` in 33 bytes | Refused | | |
| One point, three encodings | **Accepted**: `0x02/0x03`, `0x04` and `0x05` all decode | Only `0x02/0x03` | One encoding per point | |

The tests in `tests/points.rs` show each row.

P-256 has cofactor 1 and Ristretto255 is a prime-order group, so there is no
small-subgroup check. The spike's P-256 decoder accepts exactly one encoding
per point: a 33-byte compressed point with tag `0x02` or `0x03`. That encoding
cannot express the identity, so the identity needs no separate check there.
The enc of HPKE is the 65-byte uncompressed form that RFC 9180 fixes, and
`hpke` checks it. A sum `a*R + partial` that is the identity is refused as a
wrap that does not open.

One encoding per point matters here because the log hashes the wrapped key.

## WASM

- `build-wasm.sh` follows `frontend-rust/build-core.sh`. It checks for
  wasm-bindgen 0.2.130, adds the target, builds each variant with
  `--locked`, and runs `wasm-bindgen --target nodejs`.
- **Randomness.** `getrandom` 0.4 needs its `wasm_js` feature on
  `wasm32-unknown-unknown`. It then calls `crypto.getRandomValues` through
  wasm-bindgen, which exists in browsers and in Node 19 or later. With 0.4 no
  `RUSTFLAGS` cfg is needed. The `getrandom` README warns against enabling
  `wasm_js` in a library; it belongs in the browser crate. The spike enables
  it only in its `wasm-*` features.
- **Tables.** The P-256 basepoint table needs `std` or `critical-section` on
  `primeorder`, because it is built lazily. Without it the build stops with a
  `compile_error!`. The spike adds `primeorder` with `std` under its `tables`
  feature.
- **A pitfall.** `ProjectivePoint::GENERATOR * x` does not use the P-256
  table. Only `mul_by_generator` does. Before this was changed, applying a
  `delta` with tables took 321 µs instead of 104 µs.

## The proofs (out of scope)

Both proofs are Schnorr proofs of knowledge of a discrete logarithm, made
non-interactive with Fiat–Shamir:

- The primary proves that it knows `b` for `B = b*G` when the key is made.
- The writer proves that it knows `r` for `R = r*G`. The transcript binds
  the secret version, so that a proof cannot be moved to another wrap.

Hand-written, each is about 40 to 60 lines on either curve with `sha2` for
the challenge. A day of work with tests, plus review. `sigma-proofs` 0.5.0
fits the versions used here: it depends on `group` 0.14, `p256` 0.14 and
`curve25519-dalek` 5. It implements Σ-protocols with Fiat–Shamir through
`spongefish`. Its README states no audit. It was not compiled in the spike.

## What looks wrong or underspecified in the scheme

1. **The partial is an oracle for any `R`.** A member writes its own wrap
   with `R' = R + k*G`, where `R` is copied from a secret it may not read.
   The primary returns `b*R'`. The member computes `s*R = a*R' + b*R' - k*S`
   and opens that secret. Refusing a repeated `R` does not help, because `R'`
   is new. Only the proof that the writer knows `r'` closes this. The proof is
   required for the scheme to be secure, not an addition.
2. **With one pair per member, a removal needs no rotation.** A join makes a
   new pair `(a_j, b_j)`. If every member has its own pair, removing `j` is
   the primary deleting `b_j`. `a_j` then pairs with nothing. No `delta` is
   delivered to anyone. Rotation is then needed only for a pair that several
   members share, and for a periodic refresh. The test
   `rotating_one_group_leaves_another_working` shows that an old share with
   another group's primary share does not open.
3. **The primary has to forget `w`, `u` and `delta`.** `b_j = b_i + w + u`.
   If the primary keeps `w` and `u` beside `b_i`, a deleted `b_j` can be
   computed again. The same holds for `delta` and the old `b`. The brief says
   the primary keeps `b_j`; it should also say that it erases `w` and `u`.
4. **The join messages need end-to-end encryption.** `a_i - w` goes to `j`
   and `w` to the primary. If the primary relays both, it must not be able to
   read `a_i - w`, or it learns `a_i`. The transport is not specified.
5. **Checking `delta*G` is not enough on its own.** It proves that `delta`
   matches the record. It does not prove that the other side applied it, or
   that it did not apply it twice. Public halves `A = a*G` and `B = b*G` per
   pair, with `A + B = S`, let each side check the new pair after a rotation
   or a join. The spike checks this in its tests (`pair_matches`). The record
   could carry `A` and `B` for each pair.
6. **The read request should name the pair and its generation.** A member
   with a stale share gets a partial that does not open. That looks the same
   as a corrupt wrap. The primary should refuse a request for an old
   generation, so that the failure is clear.
7. **The fixed nonce needs a hard rule.** A DEK encrypts one value once. A new
   value must have a new DEK, never the old DEK with the same nonce. The brief
   implies this; the protocol should state it.
8. **The AAD and info of the wrap are not specified.** The spike uses a
   constant `info` and the secret version as the AAD of both the value seal
   and the wrap. Binding the version does not prevent attack 1. It does stop a
   wrap from being moved to another version in the log.
9. **A primary that is compromised during a rotation learns `delta`.** With
   the removed member's old `a` it then has the new member share, and with
   `b - delta` the key. The goal holds only for a compromise after the
   rotation, once the old `b` and `delta` are erased. This is expected, but
   worth stating beside the goal.
10. **Primary throughput on P-256.** A partial costs about 170 µs of CPU.
    A node that fetches a thousand secrets at start costs the primary about
    0.17 s of one core. Ristretto255 is about 6 times cheaper.

## Chosen in the spike and not confirmed

- The hand-written receiver as the recommended P-256 read path.
- A 33-byte compressed encoding with tag `0x02/0x03` as the only accepted
  P-256 point encoding, apart from HPKE's 65-byte enc.
- ChaCha20-Poly1305 as the AEAD of the HPKE suite (AEAD id `0x0003`).
- The secret version as AAD of the wrap and the value; a constant `info`.
- The Ristretto255 KEM: HKDF-SHA256 over the shared point with `info`, `R`
  and `S`, then ChaCha20-Poly1305 with a zero nonce.
