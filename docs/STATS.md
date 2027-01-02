# zen-serve: numbers

Storage cost, retention, binary sizes and timings. Byte layouts come from `spec/formats.md` and `spec/keyspace.md`; default limits from `crates/zen-server/src/config.rs`. Figures marked **measured** were taken on the development machine (4 cores, 15 GB RAM, ext4); everything else is computed from the formats or is an estimate, and says so.

See also [`spec/OPS.md`](../spec/OPS.md) for pitfalls and how to avoid the slow paths.

## 1. Bytes in, bytes stored

### 1.1 Logical overhead (what zen-serve writes)

Every sealed object costs **48 bytes** over its plaintext (formats.md §4: 8-byte header, 24-byte nonce, 16-byte tag). Keys are packed tuples; ids and tokens are 16 bytes per element.

| What | Stored per item, beyond the user's bytes |
|---|---|
| **File content, per chunk** (cut by content by default, 36.5 KiB on average measured; or fixed at 65,280 B) | ~170 B: the seal (48), the chunk key, its refcount and GC pointer (~100), and 20 B in its page (`id ‖ u32 len`; 16 B under fixed chunks, whose pages hold ids only). **≈ 0.45 %** at the CDC mean, **≈ 0.25 %** at 65,280 B. A page reference costs 56 B in the sealed manifest (52 under fixed) |
| **Upload session** (api.md §12.1), while open | ~200 B for its records (`us`, `ux`, `uu`), plus one `ur` key (~60 B) and a reference count per chunk and page put under it: **about 0.2 %** of a CDC upload. Released by the sweeper when it closes or expires (7 days by default, at most 30) |
| **Each file or directory** (node, meta, indexes, one version record) | ~650 B fixed: node record (~125 B + sealed meta ~70 B + name), children and change-feed index entries, a version record and a sealed manifest. A move also logs ~90 B for 7 days. |
| **KV value** | 48 (seal) + 10 (versionstamp) + key (16 B per path element + ~8 B prefix) ≈ **+90 B** per entry for a 2-element key |
| **Event** (log append) | 48 (seal) + log key (~40) + fs-wide index (~40) + per-key index (~60, keyed events only) ≈ **+150–190 B** per event |
| **Chained event** (integrity attached, body version 2: formats.md §5.1) | **+52 B** per event over a version-1 body: the chain id (12), `dseq` (8) and `dprev` (32) |
| **Device checkpoint** (formats.md §14) | ~4.4 KB sealed with a few entries (the hybrid signature is 3,375 B of it, §5.6), plus ~70–100 B per object entry and ~70 B per `seen` device, + 10 B versionstamp and ~60 B key. The server keeps the newest `checkpoint_keep` (1,024) per device: **at most ~4.5 MB per device**, counted in the fs quota (api.md §15.1) |
| **Block volume** (spec/blk.md), per stored 4 KiB block | 48 (seal) + 10 (versionstamp) + key (~72 B: four path elements) ≈ 130 B, **~3.2 %**; plus one 4 KiB level-1 node per 128 written blocks, **~0.8 %**; the upper levels and the root record are negligible. **A fully written volume costs ~4 % over its size**; an empty one, only its root record. Discarded blocks and empty nodes aren't stored |
| **Per sign-in credential** | a few hundred bytes (password key: public identity ~2 KB; passkey: COSE key ~100 B) |

**Byte-for-byte conversion for files** (logical bytes zen-serve writes ÷ bytes in the file):

| File size | Stored | Ratio |
|---|---|---|
| empty | ~650 B | — |
| 1 KiB | ~1.85 KiB | **~1.8×** |
| 10 KiB | ~10.8 KiB | ~1.08× |
| 100 KiB | ~101 KiB | ~1.01× |
| 1 MiB and up | +0.3–0.5 % + 650 B | **~1.005×** |

Small files are dominated by the ~650 B per-file metadata; large files cost almost nothing extra. The last chunk of a file is stored at its real size: zen-serve doesn't pad (a client may, to hide sizes: spec/fs.md §10).

### 1.2 On disk (what the storage engine adds)

| Backend | Multiplier on the logical bytes |
|---|---|
| Embedded (`redb`, B-tree, 4 KiB pages) | **measured 1.05–1.08×** for large values (`zen-store` `tests/embedded.rs`: CDC-sized chunks 1.06×, 65,584 B 1.05×, 65,328 B 1.05×, 4,144 B blocks 1.08×), and **1.08–1.11×** for a 4 GiB file through the server, every key and index included (§7). Before milestone 8 step 7 a value larger than a page got a leaf rounded up to a power of two of pages: 2.0× for 64 KiB chunks and blocks, 1.5× for CDC lengths. Freed pages are reused, but **the file never shrinks**: zen-serve doesn't compact it. The file is sparse, so measure it with `du`, not `ls` (its apparent size was twice what it held). |
| FoundationDB (`ssd` engine) | **~1.2–2× per replica**, times the replication factor: `single` ×1, `double` ×2, `triple` ×3 across nodes (operations.md §3.2). Plus the transaction logs (bounded, transient). Deleted space is reused; files shrink only slowly. |

**Rule of thumb for large files:** ~1.0× logical, so about 1.1× on an embedded node and 1.2–2× per replica on FoundationDB. A triple-replicated 1 TB of large files needs roughly 4–6 TB of raw cluster disk.

### 1.3 Limits worth knowing

* **Largest file version at the defaults:**
  * **Cut by content (the default, manifest version 3): about 196 GiB**, measured. A form-2 page holds 4,499 entries (`id ‖ u32 len`), a version lists up to 1,248 pages, and chunks average 36.5 KiB. Pages may be less than full after edits (the fill rule keeps any two neighbours over a page), so the worst case is half that, **about 98 GiB**; `edit` repacks when a write would pass it. An inline version-3 file holds up to about 4,400 chunks (20 B each), **about 155 MiB**.
  * **Fixed chunks (`chunking: fixed`, version 2): about 640 GiB.** A page holds 5,624 ids (about 350 MiB at 65,280 B) and the manifest about 1,870 pages. The writer picks fixed for a file whose size it knows to be past the CDC capacity, and otherwise fails `too_large` with the hint; two-level pages for larger CDC files are TD-FS-CDC-HUGE.
  * An inline version-2 file still tops out at about 175 MiB: 32 B per chunk within `max_value_bytes` = 90,000.
* **Page costs.** A page is one value of `4 + 16n` bytes (fixed) or `4 + 20n` (CDC), plus one reference-count add per chunk when first uploaded. A version that appends to or edits a file takes over every page it doesn't touch (§2).
* A commit carries at most `max_commit_bytes` = 8 MB, so a large file is uploaded over several commits (spec/fs.md §4.1).
* **The ACL and an fs header are each one stored value,** at most 100,000 B on FoundationDB (measured with FDB 7.3.79: 100,000 B commits, 100,001 B is refused at commit). So the ACL holds about **12 devices** with their certificates in it (6,651 B each, with members' identities of 2,018 B and an 11,231 B trust-root signature per version), and a header about **70 device slots** (1,316 B each; their FrodoKEM extras are stored beside it), about **64** once signed. TD-ACL-VALUE, TD-HEADER-VALUE.

## 2. Do updates explode the disk?

No, as long as clients use the CRDT filesystem as designed. Each case:

| Operation | Space while it happens | When the old space is freed |
|---|---|---|
| **Rewrite a file** (a `write` that replaces the current version) | The new chunks are added. If the client **reuses the ids of unchanged chunks**, only changed chunks are uploaded; otherwise the whole file is new. | Old chunks lose their last reference at once, and are **deleted after the chunk grace period (24 h)**. So up to ~2× for the rewritten part, for one day. |
| **Concurrent writes** (siblings) | Every sibling version is kept. | When a later write replaces them (a client resolving the conflict). Unresolved siblings stay forever. |
| **Delete a file** (move to TRASH) | Nothing new. | Purged after the **horizon (7 days)** plus `crdt_max_skew_ms`; its chunks then follow after another **24 h**: about **8 days**. |
| **Edit a large file** (`Tree.edit`, `append`, a replica's file handle) | Only the pages the edit touches and the chunks around it: under CDC, until the cuts resync, which is 1 chunk for 98 % of small insertions (§7); every other page is taken over unread. A 100-byte insertion into 4 GiB measured 1 page and 1 chunk. Under fixed chunks an insertion or deletion that isn't a whole number of chunks shifts every later block, so it re-uploads the rest of the file (half of a 1 GiB file measured). | As for a rewrite: the replaced pages and chunks after the grace period. |
| **Rename or move** | ~90 B in the move log | Move log entries after **7 days** |
| **KV overwrite** | none: the value is replaced in place | at once (the engine reuses the space) |
| **KV delete / clear_range** | none | at once |
| **Event append** | +150–190 B + the envelope | **Never: the log has no retention yet** (`TD-LOG-RETENTION`) |
| **Uploaded but unreferenced chunk** | its size | after 24 h, if no version references it |

So rewrites cost up to 2× of the changed bytes for 24 h, and deletes are reclaimed after about 8 days. The things that **only grow** are the **event log**, **unresolved siblings**, and **file versions kept by clients that never replace them**.

## 3. Retention: what zen-serve frees, and when

All of it is done by the **sweeper**, every `sweep_interval_secs` (60 s), on every node.

| Data | Kept for | Setting |
|---|---|---|
| Unreferenced chunks | 24 h after the last release or upload | `chunk_grace_secs` = 86,400 |
| Trash (deleted files and directories) | 7 days after the move to trash (plus skew margin) | `crdt_horizon_secs` = 604,800 |
| Move log | 7 days | `crdt_horizon_secs` |
| Change-feed tombstones of purged nodes | 7 days | `crdt_horizon_secs` |
| Idempotency records (commit replay) | 24 h | `idempotency_ttl_secs` = 86,400 |
| Sessions | 24 h | `session_ttl_secs` = 86,400 |
| Ephemeral messages | 60 s | `ephemeral_ttl_secs` = 60 |
| Replaced and deleted KV values | none: gone at once | — |
| **Event log** | per topic, **1 GiB** by default, oldest first; never what a consumer group hasn't committed, except by an admin's forced trim | `[retention]` (operations.md §10); per topic or fs by members and admins (api.md §7.3) |
| **Continuous backups** (snapshots and mutation logs) | **forever**, until you expire them | `fdbbackup expire` by hand |
| FoundationDB trace logs | about 100 MB per `fdbserver` process (FoundationDB's default rolling) | — |
| Embedded file size | **never shrinks** | (`TD-STORE-COMPACTION`) |

**What retention costs** (step 11.0.5a):
* **Per append:** one more atomic add (the topic's `tb` counter), with no read, so appends don't conflict with each other or with a trim.
* **Per topic:** the `tb` counter, plus `rf` once something was trimmed, plus up to two rule keys. About 100 bytes.
* **Per sweep pass:** up to 1,024 topics per fs, one `tb` value each, plus two rule reads each and, with an age cap, the oldest event's key. A topic over its rule is trimmed in transactions of at most 1,000 events, so the sweeper holds one batch in memory.
* **The floor:** a trim reads each consumer group's cursor. A `partitioned` group costs one index read per partition, plus a scan of its pre-index events up to the cut. Holds cost one range read of at most 16 keys, plus one log read each.
* **Holds:** one key per holder (a Loro document has one), at most 16 a topic. A Loro outbox send carries its hold until the first snapshot is known, and each compaction moves it: one operation more per commit.

## 4. Binary and install sizes (measured)

`cargo build --release -p zen-server`, with the release profile (LTO, one codegen unit, stripped):

| Build | Size |
|---|---|
| default (ring TLS provider) | **8.1 MB** (10.46 MB at milestone 10 step 10.8, of which SLH-DSA is +25 KB over 10.43 MB at step 10.7; FrodoKEM was +114 KB over 10.32 MB just before that) |
| pure Rust (`--no-default-features`) | 7.7 MB |
| pure Rust, no C at all (`--no-default-features --features pure`) | 7.7 MB |
| FoundationDB (`--features fdb`, ring) | 8.5 MB |
| FoundationDB, pure Rust (`--no-default-features --features fdb`) | 8.1 MB |

Without the release profile the default build was 14.3 MB. The `fdb` builds also need FoundationDB's `libfdb_c.so` (24 MB) at run time.

FoundationDB 7.3.79 installed by `scripts/install-fdb.sh`:

| Install | Size |
|---|---|
| everything, `--dedupe=none` | 277 MB |
| everything, `--dedupe=auto` (default) | **171 MB** |
| `--no-backup --no-dr --no-fdbmonitor` | 144 MB |

Of that, `fdbserver` is 99 MB, `libfdb_c.so` 24 MB and `fdbcli` 27 MB; the backup/DR tool is 28 MB per copy.

### 4.1 Client (measured)

| Artifact | Size |
|---|---|
| `zen_wasm_bg.wasm` (release, LTO, no wasm-opt) | **2.94 MB**, 793 KB gzipped at milestone 10 step 10.8, with SLH-DSA-SHAKE-128s (2.92 MB and 785 KB at step 10.7, with FrodoKEM-976; 2.86 MB and 763 KB just before it; 2.42 MB and 645 KB at milestone 5.5 step 8, 2.14 MB at milestone 5, 1.86 MB at milestone 4; the growth is zen-db's keyed primitives, CRDT rows and paged files, then the svc seals and request codecs) |
| WASM JS glue and declarations | 311 KB and 109 KB |
| `zen_svc_wasm_bg.wasm` (`@zen/svc-wasm`, the TLS and SSH engines: rustls, the RustCrypto provider and zen-svc's SSH; release, no wasm-opt), loaded only by services that use `tls()` or `ssh()` | **1.36 MB**, 503 KB gzipped at milestone 10 step 10.1, with sntrup761 and ML-DSA-44 (1.23 MB and 465 KB at milestone 5.5 step 10; 1.05 MB and 403 KB with the TLS engine alone, step 8); glue 46 KB, declarations 16 KB |
| `@zen/client` npm package (compiled TS) | 112 KB packed, 475 KB unpacked |
| `@zen/db` | 171 KB packed, 783 KB unpacked |
| `@zen/fs` | 46 KB packed, 217 KB unpacked |
| `@zen/loro` | 11 KB packed, 45 KB unpacked; `loro-crdt`'s own WASM is 3.27 MB, 1.08 MB gzipped |
| An app bundle (`apps/dist/kanban/main.js`: client, db, fs and Loro glue, esbuild, not minified) | 959 KB, 163 KB gzipped, plus the two WASM files |

## 5. Timings

### 5.1 Development (measured on 4 cores)

| Operation | Time |
|---|---|
| `cargo check -p zen-server` after touching one file | 44 s |
| Release build after touching one file (LTO) | 117 s |
| `cargo test -p zen-server` (embedded) after touching one file | 90 s (rebuild + run) |
| `cargo test -p zen-server` (embedded), nothing changed | 26 s (just the run) |
| Release build of all 5 variants, dependencies cached | ~10 min |
| CI per push (cached): `rust`, `pure-rust`, `fdb` jobs | 2–4.5 min each, in parallel |
| FoundationDB suite, after building | ~1–2 min (each test file 3–12 s; `dump.rs` ~10 s because of a deliberate cluster recovery) |
| WASM module release build (`scripts/build-wasm.sh`), dependencies cached | ~60 s |
| TypeScript tests: 417 tests in 38 files (`npx vitest run`: client, db, fs, loro, fuse and the apps, a server per file; FUSE mounts skip without `/dev/fuse`) | ~70 s |
| Browser tests (`npx playwright test`: the smoke test and 12 app specs, after `npm run build:apps`) | ~25 s |
| CI `client` job (wasm build, `npm ci`, typechecks, vitest with FUSE, the app build, Playwright) | ~5.5 min |
| FoundationDB cluster start (`zen-serve init`) to Healthy | ~10–20 s |
| `scripts/install-fdb.sh` | ~20–40 s (download and unpack) |
| Clean build of the workspace with tests, from nothing | about 10–15 min (estimate) |

### 5.2 The WASM core (measured, Node 22, one thread)

| Operation | Time |
|---|---|
| Instantiating the module | 7 ms |
| Argon2id 64 MiB, t=1 (the floor; tests) | 103 ms; in Chromium, a password sign-in end to end took 108–369 ms |
| Argon2id 256 MiB, t=3 (browser recommendation) | ~1.0 s |
| Argon2id 1 GiB, t=4 (native recommendation) | ~8.2 s: WASM runs it on one thread, so native clients should use native code for it |
| Hybrid signature (Ed25519 + ML-DSA-65): sign / verify / key from seed | 2.6 / 0.7 / 0.9 ms |
| Trust-root signature (+ SLH-DSA-SHAKE-128s, ACL versions and signed headers): sign / verify / a user identity's SLH-DSA key, once per identity | 0.77–1.03 s / 1.3–1.7 ms / 100–135 ms; §5.10 |
| Device keyslot (X-Wing and FrodoKEM-976 encapsulation, formats.md §7.6) | 9–13 ms to make or open with keccak 0.2.4 (step 10.8; 14 ms with 0.2.2 at step 10.7, 0.75 ms with X-Wing alone before it); §5.9 |
| Sealing a 64 KiB chunk (XChaCha20-Poly1305) | 0.47 ms, ~140 MB/s |
| Tree state (fs.md §9.1) of 100,000 nodes, built from scratch (a replica's first check after opening) | ~0.5–0.6 s to set the leaves, then 60–130 ms for the first `root()` |
| Tree state, one node changed then `root()` | ~55–95 µs; 1,000 changes then one `root()`: ~10 ms + 7 ms |

### 5.3 Runtime operations that are slow by design

| Operation | Cost |
|---|---|
| Argon2id for a password key or OPAQUE (client side) | 64 MiB floor: ~0.1–0.3 s native; recommended 1 GiB/t=4: several seconds; in a browser (256 MiB/t=3) ~1–3 s |
| ML-DSA-65 signature (hybrid sign-in, ACL) | milliseconds; signatures are 3.4 KB, identities 2 KB |
| RSA test key generation | ~0.1 s per key (tests cache them) |
| FoundationDB version clock on an idle cluster | advances in steps of up to ~2 s: leases and sweeper ages measured in versions can lag that much |
| FoundationDB recovery (after `advance_version`, a dead process, a full disk) | seconds; transactions in flight get `commit_unknown` or `too_old` and are retried |
| Trash purge and chunk GC | minutes to days by design: horizon 7 days, grace 24 h, sweeper every 60 s |

### 5.4 zen-db costs (measured)

`ZEN_BENCH=1 npx vitest run packages/db/test/bench.test.ts packages/loro/test/bench.test.ts` (opt-in, not in CI), against a local zen-serve on the embedded backend, 4 cores, one client process. Times are medians of 20 runs (5 to 10 for the slower ones), from the call to its result, so they include the round trips to the local server. Commit ops and bytes are what the step sent in `/v1/commit` (ops: KV writes, range clears, appends, consume steps, CRDT ops). The index lines insert one row into a table already holding 1,000 rows; the query lines read a table of 1,000 rows.

| What | ms | Commit ops | Commit bytes |
|---|---|---|---|
| Row insert (small) | 4.0 | 1 | 601 |
| Row update | 2.8 | 1 | 477 |
| Row get, cached (one version check in the commit) | 2.3 | – | – |
| Row get, not cached | 2.5 | – | – |
| Padded row insert | 4.4 | 1 | 840 |
| Row insert of 200 KB (parts) | 8.5 | 4 | 201,188 |
| Row get of 200 KB, not cached | 6.5 | – | – |
| Insert, no index | 3.5 | 1 | 601 |
| Insert, unique index | 4.7 | 2 | 982 |
| Insert, fast index | 3.9 | 2 | 786 |
| Insert, private index (fanout 64, 1 shard) | 5.2 | 6 | 4,609 |
| Insert, private index (4 shards) | 5.2 | 6 | 3,907 |
| Insert, private index (2 decoys) | 5.8 | 10 | 11,327 |
| Insert, sealed index | 5.3 | 3 | 90,112 |
| Get by pk | 1.7 | – | – |
| Unique equality | 1.9 | – | – |
| Fast equality | 3.0 | – | – |
| Private range, a page of 20 | 3.9 | – | – |
| Sealed range, a page of 20 | 4.1 | – | – |
| Scan of 1,000 rows with a filter (no index) | 54 | – | – |
| `emit` in a commit of its own | 2.2 | 1 | 217 |
| `emit` → `on` handler, latency | 25 | – | – |
| `consume`, sequential | 4.9 per message (about 200/s) | – | – |
| `consume`, per_key (8 in flight) | 2.5 per message (about 400/s) | – | – |
| `request` → reply (as an event) | 6.0 | 3 | 631 |
| A schedule delivered after its `at` | 10 | – | – |
| CRDT insert, waiting for its commit | 14.6 | 6 | 2,184 |
| CRDT patch, queued (resolves once stored) | 0.1 | – | – |
| CRDT patch / incr / add / remove, waiting for the commit | 14–15 | 3–4 | 1,159–1,422 |
| CRDT get: cache hit / expired (a version check) / not cached | 1.2 / 1.8 / 2.0 | – | – |
| CRDT indexer: a patch until an index query finds it | 25 | – | – |
| Loro: a local edit until another installation imports it | 4.2 | – | – |
| Loro: open from a snapshot plus a 100-event tail | 11.7 | – | – |
| Basic / authenticated: row get, not cached (1,000 rows) | 2.3 / 2.6 | – | – |
| Basic / authenticated: row get, cached | 1.1 / 1.1 | – | – |
| Basic / authenticated: row insert | 2.9 / 6.1 | 1 / 6 | 601 / 8,953 |
| Basic / authenticated: a transaction updating 20 rows | 31 / 35 | 20 / 46 | 8,108 / 81,397 |
| Basic / authenticated: a scan of 100 rows | 10.1 / 7.9 | – | – |

Reading it:
* **Indexes.** A unique or fast index adds one write. A private index rewrites its path of nodes (here two levels) and the root, about 4 KB per insert; decoys double that. A sealed index rewrites its whole blob, padded to a power-of-two number of parts: 90 KB per insert even at 1,000 rows, so it suits small or rarely written tables.
* **Queries.** Index reads cost one to three round trips; a scan reads every row, so an unindexed filter on 1,000 rows is about 15 times a range page.
* **CRDT writes** are queued: they resolve in microseconds, and the queue sends them after `crdtBatchMs` (10 ms by default), which is most of the 14 ms "waiting" figure. Their commits carry the change event too.
* **The broker.** The emit-to-handler latency is a commit plus the stream's watch wake-up. `per_key` with 8 handlers in flight doubles sequential throughput, from one client.
* **Authenticated databases** (zendb.md §14). The basic and authenticated lines were measured side by side, on two fs, with one table each. Reads cost about the same: the NsRoot read takes the place of a cached row's version check, and the state tree's upper nodes stay cached, so a lookup adds no round trip once warm (the scan difference is noise). Writes carry the state-tree leaves they touch and the NsRoot: a one-row insert into 1,000 rows grows from 601 bytes to about 9 KB (fanout 64, height 2), and a transaction of 20 scattered rows touches about 20 leaves. The real cost is contention: every writer conflicts on the NsRoot (docs/DB.md §7.1).
* These are single-client numbers against a local server: they show relative costs and the round trips, not the throughput of a server under load.

### 5.5 Relayed service costs (measured)

`ZEN_BENCH=1 npx vitest run apps/echo/test/bench.test.ts apps/mail/test/bench.test.ts` (opt-in, not in CI), on the echo and mail apps' worlds, at milestone 5.5 step 14:
* a local zen-serve on the embedded backend, **release build** (`ZEN_SERVE_BIN`), with release WASM modules
* 4 cores, with the peers, the handler and the server on one machine
* handlers in the test's process, except for the takeover, which uses Node workers

| Step latency (a line and its reply; each step also inserts a row) | median ms | p90 ms |
|---|---|---|
| raw, `resume: true` | 17.6 | 21.5 |
| raw, `resume: false` | 15.6 | 18.8 |
| TLS 1.3 | 18.1 | 21.9 |
| SSH (`lines` on one exec channel) | 19.6 | 23.0 |
| `tcp-auth` (`svcConnect`) | 19.0 | 23.2 |
| IMAP `NOOP` (TLS 1.3) | 18.0 | 23.1 |

| Throughput | MB/s |
|---|---|
| raw mirror, 20 MB each way | 5.6 |
| TLS mirror, 20 MB each way | 2.5 |
| SSH `cat`, 20 MB each way | 2.7 (2.3–2.7 in milestone 10, three runs) |
| IMAP `FETCH BODY.PEEK[]` of a 9.6 MB message (output only) | 11.3 |

| Takeover (raw echo, a line every 5 ms, the holder SIGKILLed, a successor already running, lease TTL 1 s) | ms |
|---|---|
| the longest wait for a reply, median of 5 rounds | 1,036 (973–1,168) |

| 1,000 idle raw connections held by one handler | |
|---|---|
| server RSS | +124 MiB, about 127 KiB per connection |
| handler heap (Node) | about 7 KiB per connection |
| handler calls during 10 s idle | 0 |

Reading it:
* **A step is a few round trips.** A line goes from the socket into storage (a commit), is pushed to the handler, runs in a step (the handler's transaction, a commit), and with `resume: true` its output is released by a reveal (an HTTP request) before the server writes it. `resume: false` skips the reveal and saves about 2 ms. The layers add their engines' work: TLS about half a millisecond, SSH two. `tcp-auth` adds the WebSocket hop.
* **Throughput** is one step in flight per connection, each taking what input arrived since the last one (at most `window`). TLS and SSH halve it: their engines run in WASM, and each step restores the engine from its sealed state. The SSH `cat` is bound by its channel window, about 98 KB at `window = 1048576`, since each window adjust waits on a commit; milestone 10's reading on within a step (svc.md §7.2) left it unchanged at that window, and roughly doubled a git push's rate at 4 and 16 MiB (§5.8). A large IMAP FETCH writes 256 KiB a step without waiting for input, which is why it is faster than the mirrors.
* **The takeover pause** is the lease's TTL plus a claim: the successor claims within a few milliseconds of the lease lapsing, and the peer sees a pause, not an error. A shorter TTL takes over faster and renews more often (every second by default).
* **A key exchange** costs the engine 0.2 to 1.4 ms in Rust and 2.5 to 8 ms through the WASM in Node (the table below). The post-quantum key exchanges and the hybrid host key are a few milliseconds per connection and rekey, against a step latency near 20 ms.
* **An idle connection** costs the server a task, its socket and buffers (the input reader keeps a 32 KiB buffer), and its records in storage; the handler keeps its keys and cursors. It costs no steps: nothing runs until input or a wake-up comes.
* **Debug builds** are slower: the debug server with development WASM measured 22.6 ms for a raw step, and 2.7, 0.8 and 1.1 MB/s for the three mirrors.
* As with §5.4, these are single-client figures on one machine: they show what a step costs, not a server under load.

**SSH key exchanges** (milestone 10 step 10.1; 4 cores, Intel Xeon at 2.1 GHz). *Rust*: one key exchange against the crate's test client in one process, the engine restored from its state at every step, mean of 200 (`cargo test --release -p zen-svc --test ssh handshake_cost -- --ignored --nocapture`); "with the client" adds the test client's own work. *Node*: the engine through `@zen/svc-wasm` (release), restored at every read, against OpenSSH 10.6p1 running `true`, median of 30 connections (the engine's time for the whole connection: the key exchange, two `publickey` steps, the channel).

| Key exchange | Host key | Rust, engine ms | Rust, with the client ms | Node (WASM), engine ms per connection |
|---|---|---|---|---|
| `mlkem768x25519-sha256` | `ssh-ed25519` | 0.3 | 0.9 to 1.2 | 3.1 |
| `mlkem768x25519-sha256` | `ssh-mldsa44-ed25519` | 0.7 | 1.5 | 4.4 to 6.7 |
| `sntrup761x25519-sha512` | `ssh-ed25519` | 0.9 | 18.0 | 4.6 to 5.2 |
| `sntrup761x25519-sha512` | `ssh-mldsa44-ed25519` | 1.3 | 18.4 | 7.1 to 8.0 |
| `curve25519-sha256` | `ssh-ed25519` | 0.2 | 0.7 | 2.5 to 2.7 |
| `curve25519-sha256` | `ssh-mldsa44-ed25519` | 0.6 | 1.3 | 3.6 to 3.8 |

* **The hybrid host key adds about 0.4 ms** in Rust (one ML-DSA-44 signature, hedged, with its rejection sampling's spread) and 1 to 4 ms through the WASM.
* **sntrup761x25519 adds about 0.7 ms** on the server, which only encapsulates. The client's key generation is the expensive part: about 17 ms in `sntrup-kem`, which only the test client uses; OpenSSH's C takes far less. OpenSSH's whole `ssh … true` took 99 to 126 ms here, most of it the client's own start-up.
* **The state stays small**: at most 432 bytes after any step of these key exchanges, since the KEMs' public values are consumed within the step that receives them (svc.md §7.2).

### 5.6 Device checkpoints in the native client (measured)

`cargo test --release -p zen-client --test integrity -- --ignored --nocapture bench` (4 cores, one thread). The body has 10 volume entries and 4 `seen` heads: 977 bytes, 4,404 sealed (the hybrid signature is 3,375 of them).

| Operation | Release | Debug build |
|---|---|---|
| Sign (Ed25519 + ML-DSA-65) | 0.19–0.23 ms | 2.8 ms |
| Seal (kind 11, XChaCha20-Poly1305) | 0.017 ms | 0.88 ms |
| Open | 0.016 ms | 0.87 ms |
| Verify | 0.14 ms | 1.6 ms |

Reading it:
* **Native signing is about 13× faster than WASM** (2.6 ms, §5.2), so a native writer can afford `sig_every: 1` far more easily: a checkpoint costs a fifth of a millisecond of CPU, and its put one round trip.
* **A sync** costs a verify per device whose head moved, plus one per `seen` link that isn't pinned yet: with ten devices, under 2 ms of CPU; the round trips (heads, then a get per moved device) dominate.
* **Debug builds** compile zen-core without optimization (it is a workspace member; only dependencies get `opt-level = 3`), and the generic cipher code is instantiated in it, which is why sealing is 50× slower there.

### 5.7 The block engine (measured)

`cargo test --release -p zen-blk --test volume bench -- --ignored --nocapture` (4 cores; the server in the same process, embedded backend, loopback). A 256 MiB volume (65,536 blocks, depth 3), `batch_blocks` 256.

| Operation | Release |
|---|---|
| Sequential write of 64 MiB, a flush every 4 MiB | 1.31 s, 49 MiB/s |
| Random 4 KiB read, a fresh reader | 0.14 ms |
| Random 4 KiB read, the writer (its nodes cached) | 0.14 ms |
| A flush of one block (what ext4's `fsync` waits for) | 1.6 ms |

Reading it:
* **A read is one round trip** either way: the nodes a block's path lacks are fetched in the same `get` as the block, so a cold reader costs about what a warm one does. Only the bytes differ (up to `depth` nodes of 4 KiB more, until the level-1 node is cached).
* **A flush is one commit per 256 blocks:** the blocks, about one level-1 node per touched region, the nodes above, and the root record. Sequential writes touch one level-1 node per 128 blocks, so a 1 MiB commit carries about 1.04 MiB of blocks and nodes.
* **Every commit replaces the top node and the root record,** so commits of one volume are serial; one writer per volume is the model anyway.

### 5.8 Git over zen-serve (measured)

**The three ways in against plain git** (milestone 10 step 9: `ZEN_BENCH=1 ZEN_SERVE_BIN=target/release/zen-serve npx vitest run packages/git/test/bench.test.ts`). The setup:
* a **release** zen-serve (embedded backend) on the same machine, git 2.43.0, OpenSSH 9.6p1, Node 22, 4 cores (Intel Xeon at 2.8 GHz)
* each path in its own repo on one server, three runs each:
  1. **push** the whole history to a new repo
  2. **clone** it `--bare`: through `git-remote-zen` as another member, with an empty cache; through the local server and the relay as the pusher, whose mirror is already synced
  3. **push 10** new commits
  4. **fetch** them into the clone
* the baseline is plain git to a local bare repo (`file://`)
* `zen-git serve` and `zen-git relay` (one handler, `window = 1048576`, `idle_secs = 600`) run as alice, with alice's mirrors
* peak RSS: the helper and the hook through a preloaded module (`NODE_OPTIONS=--import`); the local server, the handler and zen-serve through `VmHWM`, reset before each operation (`clear_refs`)
* the bench asserts only that each clone and fetch is right: the ref, and `fsck --strict`

Each figure is the range of the two runs' medians.

| This repository: 651 commits, 6,090 objects, one 4.6 MB pack | Push | Clone | Push 10 | Fetch |
|---|---|---|---|---|
| plain git, `file://` | 0.38–0.40 s | 0.37–0.38 s | 0.04 s | 0.03 s |
| `git-remote-zen` | 1.9–2.1 s | 1.2–1.3 s | 0.84–0.93 s | 0.41–0.45 s |
| `zen-git serve`, SSH | 1.7–2.1 s | 0.64–0.73 s | 0.68–0.71 s | 0.23–0.25 s |
| `zen-git serve`, HTTP | 1.7–2.0 s | 0.46–0.58 s | 0.54–0.63 s | 0.11–0.12 s |
| `zen-git relay` | 3.0–3.1 s | 0.93–0.98 s | 0.78–0.87 s | 0.42–0.45 s |

| A synthetic repo: 2,000 commits over 2,000 source-like files, plus 20 incompressible 4 MiB files; 19,911 objects, one 89 MB pack | Push | Clone | Push 10 | Fetch |
|---|---|---|---|---|
| plain git, `file://` | 1.5–1.7 s | 1.7–1.8 s | 0.04 s | 0.03 s |
| `git-remote-zen` | 6.3–7.1 s | 4.0–4.5 s | 0.79–0.88 s | 0.37–0.43 s |
| `zen-git serve`, SSH | 7.1–8.3 s | 1.8–2.1 s | 0.67–0.75 s | 0.22–0.24 s |
| `zen-git serve`, HTTP | 5.6–6.3 s | 1.6–1.8 s | 0.52–0.61 s | 0.10–0.11 s |
| `zen-git relay` | 30–38 s | 7.0–7.9 s | 0.78–0.86 s | 0.39–0.42 s |

| Peak RSS | This repository | The synthetic repo |
|---|---|---|
| the helper, push / clone | 91 / 110–116 MB | 91–92 / 173–180 MB |
| the hook (any path's push) | 119–127 MB | 186–194 MB |
| the local server, SSH / HTTP | 107–109 / 116–119 MB | 135–145 / 143–147 MB |
| the relay's handler, push / clone | 128–140 / 149–166 MB | 171–182 / 177–186 MB |
| zen-serve, after each path's runs | 13 MB at start; 37–40 (helper), 56–58 (SSH), 80–81 (HTTP), 140–141 (relay) | 330–387 MB |

| Disk | This repository | The synthetic repo |
|---|---|---|
| the plain bare repo / the mirror | 4.9 / 5.0 MB | 89.5 / 89.6 MB |
| the repo's packs in zen (logical) | 4.7 MB | 88.9 MB |
| the server's store file, grown per run: helper / SSH / HTTP / relay | 5.5 / 5.7 / 5.3–5.4 / 21–23 MB | 89–91 / 99 / 97 / 133–139 MB |

Reading it:
* **The helper costs about a second per command over plain git:** Node with the client's wasm, a sign-in and a sync before git runs. A push starts it twice (the hook), so a 10-commit push takes 0.8–0.9 s against plain git's 40 ms. Its clones run at 2.4–3.5× plain git's, the pack downloaded and `index-pack --strict` run on it before `upload-pack`.
* **The local server's HTTP clone is near plain git's** on the large repo (1.6–1.8 s against 1.7–1.8 s): its mirror is synced and `git http-backend` packs straight from it. SSH costs 1.1–1.3× HTTP there.
* **Pushes cost about the same through every local path** (the hook cuts, uploads and commits the pack), 4–5× plain git on both repos.
* **The relay moved about 3 MB/s per connection** in these runs, as relayed services do (§5.5: 2.7 MB/s for an SSH `cat` in milestone 5.5). Every SSH step is a zen-db transaction, and a step read at most 32 KiB of channel data, so a large push was a few thousand steps; at `window = 16777216` it still took 23 s. Step 10.9b's fix and its figures are below. Small fetches and pushes cost about what the helper's do. TECH_DEBT TD-SVC-THROUGHPUT.
* **The hook and a clone's helper grow with the pack:** +60 to +70 MB for 89 MB over 4.6 MB. Both stream the pack to and from files, so what grows (the upload and download pipelines, or wasm memory, which never shrinks) isn't separated yet (TD-MEMORY).
* **zen-serve grows to its page cache** (`[storage] cache_bytes`, 256 MiB) plus about 130 MB: every pack written passes through redb's cache (spec/OPS.md §6).
* **The relay's store grows more** than the others' (+16 MB on this repository, +42 MB on the large one, per push and clone), though the live data is the same: a key tally of the store after a relayed run and after a helper run gave 15.1 and 15.0 MB. The relay writes each connection's input and output to the store and clears them once acked and written (keyspace.md §3.9), and redb keeps the freed pages in its file and reuses them: over four relayed runs of the large repo the file grew 11, 12, 12 and then 0.4 MB.

**The relay after step 10.9b.** An SSH step read at most 32 KiB of channel data, since what it leaves unread is kept in the sealed state (at most 90,000 B), whatever input it held. It now reads on through its input as the handler consumes data (svc.md §7.2). The relay alone on the synthetic repo, two runs at each `window` (one each before the fix):

| `window` (SSH channel window) | Push, before | Push, after | Clone, after | handler peak / zen-serve after |
|---|---|---|---|---|
| 1 MiB (98 KB) | 30–38 s | 34–38 s | 7.7–8.6 s | 157–169 / 293–306 MB |
| 4 MiB (413 KB) | 14 s * | 16 s | 7.4–7.6 s | 152–174 / 299–326 MB |
| 16 MiB (1.6 MB) | 23 s | 15 s | 8.2–8.7 s | 151–167 / 287–319 MB |

(* with an early form of the fix that stalled echo's bench, so not comparable.) At 1 MiB the channel window bounds it: each window adjust waits on a commit and a round trip, so reading on gains nothing there, and GIT.md's service example now uses 16 MiB. The whole bench, run once more after the fix, was 10–20% slower on every path (this shared VM), with the relay at 4.5 s and 44 s for the two pushes at 1 MiB; this repository's push is too short to show the window. Memory didn't move with the window: the unacked input lives in the store.

On CI's runner (the `files-bench` job, by hand; dispatch run 52638189957, git 2.56.1; the medians of three, before step 10.9b):

| | This repository (654 commits, 6.0 MB): push / clone / push 10 / fetch | Synthetic (89 MB): push / clone / push 10 / fetch |
|---|---|---|
| plain git | 0.25 / 0.23 / 0.02 / 0.02 s | 0.69 / 0.71 / 0.02 / 0.02 s |
| `git-remote-zen` | 1.19 / 0.74 / 0.50 / 0.26 s | 3.27 / 2.12 / 0.52 / 0.27 s |
| `zen-git serve`, SSH | 1.16 / 0.45 / 0.42 / 0.15 s | 4.00 / 1.08 / 0.42 / 0.15 s |
| `zen-git serve`, HTTP | 1.02 / 0.28 / 0.33 / 0.06 s | 3.19 / 0.84 / 0.35 / 0.06 s |
| `zen-git relay` | 2.10 / 0.64 / 0.53 / 0.27 s | 21.4 / 4.91 / 0.53 / 0.27 s |

Peak RSS there: the helper 99–201 MB, the hook 142–211 MB, the local server 114–158 MB, the handler 150–189 MB, zen-serve up to 404 MB. CI's runner is faster than this VM by 1.5–2× on every path.

After step 10.9b (dispatch run 52656165943 on f01ff75, git 2.56.1; the medians of three; the relay at its default `window = 1048576`):

| | This repository: push / clone / push 10 / fetch | Synthetic (89 MB): push / clone / push 10 / fetch |
|---|---|---|
| plain git | 0.30 / 0.30 / 0.04 / 0.03 s | 0.85 / 0.93 / 0.04 / 0.03 s |
| `git-remote-zen` | 1.54 / 0.98 / 0.69 / 0.35 s | 4.23 / 2.83 / 0.70 / 0.37 s |
| `zen-git serve`, SSH | 1.50 / 0.57 / 0.56 / 0.19 s | 5.39 / 1.61 / 0.55 / 0.19 s |
| `zen-git serve`, HTTP | 1.31 / 0.36 / 0.47 / 0.09 s | 4.13 / 1.12 / 0.47 / 0.09 s |
| `zen-git relay` | 3.40 / 0.74 / 0.66 / 0.32 s | 24.2 / 5.62 / 0.68 / 0.32 s |

This runner was slower than the first on every path (plain git's large push 0.85 against 0.69 s). The relay's large push at 1 MiB, 24 s against 21 s, is unchanged by the fix, as the 98 KB channel window predicts; the bench doesn't run the relay at 16 MiB.

**Earlier measurements, on the debug server** (milestone 10 steps 3 to 6, each by its own test).

`packages/git/test/git.test.ts`'s memory test (milestone 10 step 3) pushes a repo's whole history through the helper, then clones it into another member's empty cache. The setup:
* the debug server, with every Node process's peak RSS and wall time logged by a preloaded module (`NODE_OPTIONS=--import`)
* git 2.43, 4 cores
* `ZEN_GIT_BENCH_REPO=<a repo>` makes it push that repo's history instead of the synthetic one

Two runs on this repository's history:

| This repository (584 commits, 5,322 objects, one 3.5 MB pack) | Time | Peak RSS |
|---|---|---|
| **Push** (a new repo): the whole `git push` | 1.7–1.8 s | |
| … the helper (sign-in, sync, `receive-pack`) | 1.7–1.8 s | 93–100 MB |
| … the hook in it (a second sign-in, the pack cut and checked, the upload, the transaction) | 1.0 s | 115 MB |
| **Clone** into an empty cache: the whole `git clone --bare` | 1.0–1.2 s | |
| … the helper (sign-in, the pack's download and `index-pack --strict`, `upload-pack`) | 0.8–1.0 s | 121 MB |
| For comparison: `git clone --bare file://` of the same pack | 0.33 s | |

The synthetic test, run on every CI build (300 commits, 900 objects, a 134 KB pack): push 0.78 s (the hook 0.37 s), clone 0.50 s, each process about 95 MB.

* **Node with the client's wasm is most of the memory** (about 90 MB; the spike's helper, without the client, peaked at 47–58 MB). The packs stream to and from files, so memory grows little with the repo. A clone of this repository adds about 25 MB over the synthetic one.
* **The hook's second sign-in resumes the vault's session.** The helper stored the session, so the hook makes no device signature and the server no challenge. The hook's cost is Node's start, the wasm, unlocking the fs and attaching integrity again.

**Repacking** (milestone 10 step 4: `packages/git/test/repack.test.ts`, opt-in with `ZEN_GIT_BENCH_PUSHES=2000`). The setup:
* 2,000 pushes in a row through `store.push` (each pack cut by `git pack-objects` from a local repo: one commit each, 7,000 to 8,000 objects in all), with a `zen-git worker --grace 3s` running as another process
* the debug server (its trash purged after 3 s, so gc'd packs are really gone), git 2.43, 4 cores

Four runs:

| | Measured |
|---|---|
| A push, in process, with its pack cut | 99–110 ms |
| Repacks | 129–131, about one per 16 pushes; 58–64 s in all |
| One repack (16 small packs → 1: download, build, upload, the commits) | 0.4–0.6 s typically; the longest 1.0–2.8 s |
| Live packs, at most (polled every 10 pushes) | 23–44; `readState` 6–45 ms |
| The live packs' bytes at the end, against one `git repack -a -d` of the same history (0.8 MB) | 1.10–1.15× |
| The worker's peak RSS | 188–230 MiB |

* **The first repack stalled** in about half the runs: the live packs grew to 1,600–1,984, one repack then took 50–98 s, and the worker peaked at up to 600 MB. Every writer of the authenticated `git` database conflicts with every other on its NsRoot (zendb.md §14.5), and that repack marked every rolled-up row in one commit, reading each row with a request of its own. A repack behind by hundreds of packs never landed between pushes, and zen-db's consumer reran it on each conflict without reporting it. A repack is now a few short commits (git.md §9), and the four runs above never fell behind. One logged a single conflict, retried at once.
* **Geometric roll-ups cost little:** each repack rewrites about the bytes pushed since the last one, so the live packs stay near the size of one full repack.

**The local server** (milestone 10 step 5: `packages/git/test/serve.test.ts`'s memory test, with `ZEN_GIT_BENCH_REPO` as above). One `zen-git serve` process serves alice. Its peak RSS is read from `/proc/<pid>/status` (`VmHWM`, reset before each command through `clear_refs`). Two runs on this repository's history (612 commits, one 4.1 MB pack):

| | Time | The server's peak RSS |
|---|---|---|
| Idle, before its first session | | 77 MB |
| **SSH push** (a new repo: `receive-pack`, the hook's own process) | 1.5–1.6 s | 124–129 MB |
| **SSH clone** into an empty directory (the mirror synced already) | 0.56–0.57 s | 124–129 MB |
| **HTTP clone**, the same | 0.36–0.46 s | 125–130 MB |
| `git-remote-zen` clone into another member's empty cache (for comparison) | 0.93 s | |
| A small HTTP push (a new repo, one commit) | 0.42–0.44 s | 125–130 MB |

* **SSH costs 1.2–1.6× HTTP** on a clone: the engine runs in wasm and is restored from its state at each step (svc.md §7.3). The plan's threshold for keeping a live engine per connection instead was 2×, so it isn't.
* **`listen()` alone** (`packages/svc/test/local.test.ts`): a 50 MiB `cat` over OpenSSH 9.6 runs at about 33 MiB/s, both directions through the engine.
* **The server's memory is Node with both wasm modules** (the client's and the SSH engine's) and one signed-in session per fs; serving a clone adds a few MB, since git's own processes do the packing.
* The synthetic test on every build (300 commits, a 134 KB pack): SSH push 0.6 s, SSH clone 0.23 s, HTTP clone 0.10 s, idle 113 MB with its sessions open.

**The relayed service** (milestone 10 step 6: `packages/git/test/relay.test.ts`'s memory test, every build). One `zen-git relay` handler alone serves a clone of a 6 MB repo (two commits of 3 MB of random bytes) through a `tcp` service with `window = 1048576`, on a debug zen-serve on the same machine. Its RSS is read from `/proc/<pid>/status`. Three runs:

| | Time | The handler's RSS |
|---|---|---|
| Idle, signed in, serving | | 93–100 MB |
| **Clone** through the relay (the handler's mirror synced already) | 2.2–2.9 s | peak 142–172 MB |
| `git-remote-zen` clone of the same repo into another member's empty cache (for comparison) | 0.69–0.85 s | |

* **The relay costs about 3–4× the helper** on this clone: every SSH step is a zen-db transaction through the server (svc.md §4), carrying at most the service's window, and its output is revealed after the commit. The local server's steps stay in memory (svc.md §7.3).
* **The handler's memory** is Node with both wasm modules and one session; serving adds a few tens of MB of buffered output (at most 1 MiB held per channel before git is paused).
* **A takeover mid-command** (a handler SIGKILLed with `--lease-ttl 1s`): the cut clone and push each ended with exit 128 and the message in every run, and their retries through the other handler landed.

### 5.9 Keys at rest with FrodoKEM (measured)

Milestone 10 step 10.7 added FrodoKEM-976-SHAKE beside X-Wing for device keys, device keyslots and service inboxes (formats.md §7.6, spec/suites.md). Measured on this 4-core 2.3 GHz Xeon, three runs each: natively with a release build of zen-core (LTO), and in Node 22 through `zen_wasm_bg.wasm`.

| Operation | Native | WASM (Node) |
|---|---|---|
| A device secret's keys from its seed, FrodoKEM's included (once per process; FrodoKEM's is made lazily) | 3.3 ms | 13 ms |
| Making a device keyslot (both encapsulations) | 5.1 ms | 14 ms |
| Opening a device keyslot (both decapsulations) | 5.1 ms | 14 ms |
| An inbox's keys from its seed (`InboxSecret`, once per handler) | 3.1 ms | 12 ms |
| The owning node's inbox encapsulation, once per accepted connection | 5.1 ms, off the async workers | |
| A handler's decapsulation, once per connection it takes | 5.1 ms | 14 ms |

FrodoKEM is most of each figure: X-Wing alone was 0.75 ms per keyslot in WASM (§5.2). The spike's probe module ran FrodoKEM at 7.6 ms (keygen) and 9–11 ms (encaps, decaps) in WASM: zen-wasm's build was slower than the probe's. Step 10.8 found why: zen-wasm's lock had keccak 0.2.2, the probe 0.2.4 (§5.10). With 0.2.4, a keyslot takes 9–13 ms to make or open in WASM, and a device's keys 7–9 ms.

| Size | Bytes |
|---|---|
| A device public key (identity ‖ X-Wing key ‖ FrodoKEM key's fingerprint) | 3,234 (+32); its certificate 6,651 |
| A device's FrodoKEM public key, published once (`devices/kem/put`) | 15,632 |
| A device keyslot in the header | 1,316 (+32) |
| Its extra, beside the header (FrodoKEM's ciphertext) | 15,792 |
| An inbox public key (X-Wing's ‖ FrodoKEM's) | 16,848; 33,696 hex digits, hence `inbox_file` |
| An inbox ciphertext, in each connection record | 16,912 (was 1,120) |

* **Per accepted connection** of a service with an inbox, the server spends about 5 ms of one core and stores 16.9 KB more in the connection record. At 4 cores that caps the accept rate at about 800 connections a second before anything else. A service without an inbox pays nothing.
* **Per header write that adds device slots,** the request carries 15.8 KB per new slot. A rotation of an fs with 50 devices sends about 0.8 MB (the request limit is 8 MiB).
* **Per device unlock,** the device downloads its slots' extras (15.8 KB each) with the header.

**What share of disk it adds.** No file, chunk, row, event or message grows: they are sealed with the fs's symmetric keys. The KEM's bytes are fixed per device (its key), per device × fs (a slot's extra) and per inbox connection, so they don't grow with data:

| Stored | +FrodoKEM-976 | +HQC-128 (for comparison) |
|---|---|---|
| Any file, chunk, row, event or message | 0% | 0% |
| An fs shared by 10 devices, holding 1 GB | +0.016% | +0.0045% |
| The same fs holding 10 MB | +1.6% | +0.45% |
| The same fs holding 1 MB | +16% | +4.5% |
| An empty fs: only its slots (X-Wing alone: 1,284 B each) | +1,230% | +350% |
| A device's record (its certificate, 6.6 KB) | +236% | +34% |
| An inbox connection's record (about 1.2 KB) | about +1,300% | about +370% |

#### 5.9.1 The candidates compared

Before step 10.7 merged, nine candidates for the second KEM were measured, each in a scratch crate of its own (the KEM alone, outside zen-core): native in release with LTO, WASM through wasm-bindgen in Node 22, medians of three runs. The baseline columns are absolute; the others are added on top of X-Wing. KB is 1,000 bytes.

| Overhead | X25519 | X-Wing (alone) | **+FrodoKEM-976** | +FrodoKEM-640 | +FrodoKEM-1344 | +HQC-128 | +HQC-192 | +HQC-256 | +McEliece-348864 |
|---|---|---|---|---|---|---|---|---|---|
| Problem it rests on | elliptic curve | module lattice + curve | plain lattice | plain lattice | plain lattice | codes (quasi-cyclic) | codes | codes | codes (Goppa) |
| NIST level | not post-quantum | 3 | 3 | 1 | 5 | 1 | 3 | 5 | 1 |
| Public key (each device once; each inbox) | 32 B | 1.2 KB | **+15.6 KB** | +9.6 KB | +21.5 KB | +2.2 KB | +4.5 KB | +7.2 KB | +261 KB |
| Ciphertext (each unlock; each inbox connection) | 32 B | 1.1 KB | **+15.8 KB** | +9.8 KB | +21.7 KB | +4.4 KB | +9.0 KB | +14.4 KB | +0.1 KB |
| Key rotation of 50 devices | — | 64 KB | **+0.79 MB** | +0.49 MB | +1.08 MB | +0.22 MB | +0.45 MB | +0.72 MB | +5 KB |
| Fits one FoundationDB value (100,000 B) | yes | yes | yes | yes | yes | yes | yes | yes | no: the key is 261 KB |
| Decryption key held in memory | 32 B | 1.7 KB | **+62.7 KB** | +39 KB | +86 KB | +4.6 KB | +9.1 KB | +14.6 KB | +6.5 KB |
| Peak memory during one operation (the KEM's own, heap and stack) | 2.4 KB | 56 KB | **2.0 MB** | 0.9 MB | 3.8 MB | 56 KB | 111 KB | 176 KB | 1.0 MB at keygen |
| WASM memory grown and kept until the page closes | — | — | **+1.9 MiB** | +1.6 MiB | +7.1 MiB | 0 | 0 | 0 | +1.0 MiB |
| Native keygen / encaps / decaps (ms) | .01/.05/.03 | .02/.06/.07 | **+3.1/5.0/5.0** | +1.4/2.2/2.2 | +5.7/9.3/9.2 | +.14/.25/.42 | +.42/.75/1.2 | +.80/1.4/2.3 | +64/.02/5.7 |
| WASM keygen / encaps / decaps (ms) | .05/.14/.09 | .16/.29/.29 | **+7.7/9.1/9.1** | +3.4/4.0/4.0 | +14/18/17 | +.53/.66/1.1 | +1.1/2.0/3.0 | +2.0/3.6/5.6 | +252/.17/5.5 |
| WASM module, gzipped | — | 30 KB | **+8.5 KB** | +8.0 KB | +9.3 KB | +17.4 KB | +17.8 KB | +17.7 KB | +21.6 KB |
| Native binary | — | base | **+36 KB** | +32 KB | +35 KB | +60 KB | +66 KB | +66 KB | +101 KB |

* **HQC-128 cost least on every row but code size,** and was used for a while (zen-wasm: 1.6 ms to make a keyslot, 1.8 ms to open one). **FrodoKEM-976 was kept** for its security: level 3 like X-Wing, plain LWE, and a finished standard, where HQC-128 is level 1, a draft (FIPS 207) and a pre-release crate (spec/suites.md). Its costs are per device, per slot and per inbox connection, never per byte of data.
* **FrodoKEM's AES variants** were about 2× faster natively, and 1.4× slower in WASM, which has no AES instructions.
* **Classic McEliece's** 261 KB key doesn't fit one stored value, and making one took 252 ms in WASM.

### 5.10 Trust roots with SLH-DSA (measured)

Milestone 10 step 10.8 added a third signature half, SLH-DSA-SHAKE-128s (FIPS 205), to the trust roots: ACL versions and signed fs headers (formats.md §7.3, spec/suites.md). Only user identities have the key. Measured on this 4-core 2.3 GHz Xeon (a shared VM: figures vary by about 30% from run to run), with a 4,000-byte message: natively with a release build of zen-core (LTO), and in Node 22 through `zen_wasm_bg.wasm`, three runs each.

| Operation | Native | WASM (Node) |
|---|---|---|
| A user identity's public identity, with its SLH-DSA key (once per identity: the key's tree of hashes) | 74–114 ms | 100–135 ms |
| A device's signing identity (no SLH-DSA key) | 0.05 ms | |
| Signing a trust root (all three halves) | 0.56–0.86 s | 0.77–1.03 s |
| Verifying a trust root | 0.64–0.97 ms | 1.3–1.7 ms, with decoding the identity |
| For comparison, the hybrid signature: sign / verify | 0.4–1.1 / 0.09–0.12 ms | 1.6–4.5 / 0.5–0.7 ms |

| Size | Bytes |
|---|---|
| A user's public identity (+ SLH-DSA's `PK.seed ‖ PK.root`) | 2,018 (+32) |
| A device's signing identity, and so its public key and certificate | unchanged: 1,986, 3,234, 6,651 |
| A trust-root signature (hybrid ‖ SLH-DSA) | 11,231 (+7,856) |
| An ACL version, and a signed fs header | +7,856 each, plus 32 per member in the ACL |

* **Per admin change** (an ACL update, a header edit, a rotation, a new keyslot in a signed header), the admin's machine spends about 1 s of one core in the browser, 0.6–0.9 s natively, and sends and stores 7.9 KB more.
* **Per verification**, about 1 ms more. A client that verifies a long ACL chain from the start spends about 1.5 ms per version in WASM (1,000 versions: about 1.5 s); a client with integrity pins the head and verifies only new versions. The server verifies each version it accepts, natively.
* **Per user identity**, 74–135 ms once per process to make its SLH-DSA key, when first needed. A password sign-in derives a user identity, but signs only its session (two halves), so it doesn't make the key; a password registration does (its public identity).
* **The spike's estimates for SP 800-230's level-1 SHAKE set** (SLH-DSA-SHAKE-128-24, 3,856-byte signatures): about 6 minutes for a key and 7.6 for a signature natively, 8 and 10 in WASM, from its hash counts (one tree of 2^22 leaves; FORS trees of 2^24 leaves). So it wasn't used (spec/suites.md).
* **The SHAKE implementation matters in WASM.** With keccak 0.2.2 (the lock until this step), zen-wasm took 190–270 ms for the key and 1.5–2.1 s per signature; with 0.2.4, the figures above. Natively 0.2.4 was 20–30% faster. FrodoKEM's keyslots gained too (§5.9).
* `zen_wasm_bg.wasm` grew by about 20 KB, 8 KB gzipped (§4.1); the release server by 25 KB (§4).

## 6. Integrity: what it costs

Integrity (docs/INTEGRITY.md) costs signatures, round trips and bytes. Where each is measured:

| What | Where |
|---|---|
| Signing and verifying a checkpoint: WASM 2.6 ms and 0.7 ms; native 0.2 ms and 0.14 ms | §5.2, §5.6 |
| Keeping a replica's tree state: 100,000 nodes from scratch ~0.6 s, then ~55–95 µs per change | §5.2 |
| An authenticated zen-db namespace vs a basic one: reads the same; an insert 1 → 6 ops and 0.6 → 9 KB | §5.4 |
| The block engine in process: 49 MiB/s written, a 4 KiB read 0.14 ms, a one-block flush 1.6 ms | §5.7 |
| Stored bytes: a checkpoint ~4.4 KB (at most ~4.5 MB per device); +52 B per chained event; ~4 % per volume | §1.1 |
| A TS checkpoint end to end, syncs, chained appends and reads | §6.1, §6.2 below |
| ext4 over FUSE + loop and over ublk | §6.3 below |

### 6.1 Checkpoints in the TS client (measured)

`ZEN_BENCH=1 ZEN_SERVE_BIN=target/release/zen-serve npx vitest run packages/client/test/integritybench.test.ts` (opt-in, not in CI): a release zen-serve (embedded backend) and release WASM, on the 4-core development machine, in one Node process; medians of 20 runs, two runs of the bench. Ten writer devices of one user (one in the ACL, nine enrolled) and a verify-only reader.

| Operation | ms (median) | Sealed bytes |
|---|---|---|
| `checkpoint()` carrying 10 entries (sign, seal, put) | 6.4–7.2 | 4,477 |
| `checkpoint()` carrying 100 entries | 8.9–13.3 | 12,680 |
| `sync()`, 1 of 10 devices moved | 46–51 | |
| `sync()`, 10 of 10 devices moved | 68–83 | |
| `exportPins()`, 10 devices | < 0.01 | 809 |

### 6.2 Event chains (measured)

The same bench: 50 appends of a short payload, and five reads of 1,000 events, on one fs without integrity attached and one with it.

| Operation | Without integrity (v1 bodies) | With integrity (v2 bodies, chained) |
|---|---|---|
| `append`, ms (median) | 2.5–3.0 | 2.5–2.7 |
| `append`, request bytes | 197 | 249 |
| An unfiltered read of 1,000 events, ms | 13 | 25–34 |

### 6.3 ext4 on the devices (measured)

`cargo test --release -p zen-ublk --features device-tests[,ublk] --test devices bench -- --ignored --nocapture --test-threads 1`, as root: the server in the test's process (embedded backend), `zen-ublk` as a child process with its defaults (`--batch-blocks` 256, a 5 s idle flush), an empty 1 GiB volume (depth 3), ext4 with 4 KiB blocks. The untar is the repository's `crates`, `spec` and `docs` at this step (241 files, 4.3 MiB). The FUSE figures are from the development machine (4 cores, two runs). The CI figures are from the `devices-bench` job (run 451, on 7b1b2bb), on a GitHub-hosted `ubuntu-latest` runner, a different machine: compare the columns of one machine, not across them. This container has no ublk driver, so ublk is measured only there.

| ext4 on a 1 GiB volume | FUSE + loop, development machine | FUSE + loop, CI runner | ublk, CI runner |
|---|---|---|---|
| `mkfs.ext4` (with its whole-device discard) | 0.13 s | 0.10 s | 0.10 s |
| Write 256 MiB, `conv=fsync` | 18–25 MiB/s | 48 MiB/s | 52 MiB/s |
| Read 256 MiB after `drop_caches` | 113–140 MiB/s | 253 MiB/s | 315 MiB/s |
| 4 KiB writes, `oflag=dsync` | 11.7 ms each | 4.5 ms each | 4.3 ms each |
| Untar ~240 files (4.3 MiB), then `sync` | 0.23 s | 0.18 s | 0.12 s |

### 6.4 Reading it

* **Round trips, not crypto,** are where the time goes. A TS checkpoint is 2.6 ms of signing and one put; 100 entries add about 8 KB and a few milliseconds of encoding. Natively, signing is 0.2 ms (§5.6).
* **A sync costs about two round trips per known device, whether it moved or not.** The client re-reads the ACL head and re-fetches each pinned checkpoint to check it's still the one it pinned (formats.md §14.4 rule 2), then fetches a moved device's head and verifies it (0.7 ms in WASM). So ten devices cost about 50 ms on loopback whatever moved, and a moved device adds a get and a verify. That's more than it needs to be: TD-INTEGRITY-SYNC-COST. Prefer `watch()` (a sync per pushed head) to polling `sync()` in a loop.
* **An event chain** adds 52 bytes to each append and no round trip: the chain's position is kept in memory. Appends measured the same with and without it, within noise. Checking chains on a read (a hash per event, opening the v2 fields) doubles the client's time for a 1,000-event read, which is still under 35 ms.
* **Choosing `sigEvery`:**
  * The default (64 changes, or 5 s after the last one) costs at most one checkpoint per 64 writes: well under 1 % of the time of the writes themselves.
  * `sigEvery: 1` costs a checkpoint per change: about 7 ms more per change in a browser, and 4.5 KB stored. A handler step (§5.5) takes 16–20 ms, so a checkpoint per step adds about a third.
* **ext4 over a volume** is bounded by commits. A write that fills a batch flushes before it returns, so sequential writes wait for one commit per MiB. A synchronous 4 KiB write (`O_DSYNC`, as a database's `fsync` does) costs ext4 a data write and a journal commit with its cache flushes, which is several engine commits: 4–12 ms depending on the machine. Reads that miss the page cache are one request per block the kernel asks for, with readahead making them large.
* **ublk and FUSE + loop are close** on one machine (the CI columns): ublk is about 10 % faster for writes and 25 % for reads, since it skips the loop device and FUSE's copies, but both are bounded by the engine's round trips. `mkfs` costs almost nothing on an empty volume: discarding blocks that were never written commits nothing (spec/blk.md §4).

## 7. Large files (measured)

Milestone 8's benches, opt-in (`ZEN_BENCH=1`), with the release server (`ZEN_SERVE_BIN=target/release/zen-serve`) on loopback; `ZEN_BENCH_GIB` sets the size (4 by default):
* `packages/client/test/largebench.test.ts`: `@zen/client` writes, reads, edits, resumes, pipelining, 16 writers and the chunker, CDC and fixed (FoundationDB with `ZEN_BENCH_BACKEND=fdb`, CDC only)
* `packages/fs/test/bench.test.ts`: the `@zen/fs` replica over a disk store, as zen-mount keeps it
* `packages/fuse/test/bench.test.ts`: zen-mount as a child process
* CI's `files-bench` job, started by hand (`files_gib`, 16 by default)

The source is an AES-CTR keystream (random-looking, so content-defined cuts resync, and seekable, so a resume restarts it anywhere), hashed as it streams: no file is kept on disk. Each world has a 5 s chunk grace, so superseded content goes quickly and a resume happens past the grace. Memory is the peak resident set (`VmHWM`) per step, of the bench's process and of the server. "Here" is a 4-core container with 15 GB of RAM, embedded backend.

### 7.1 Throughput and edits

A 4 GiB file here (fixed: the insertion on a 1 GiB file, since it re-uploads the rest):

| | CDC (the default) | Fixed (65,280 B) |
|---|---|---|
| Write, under an upload session | **51–54 MiB/s**, 550 commits | **67 MiB/s**, 546 commits |
| Allocated on the server's disk, for 4.0 GiB sent | +4.5 GiB (**1.11×**) | +4.3 GiB (**1.08×**) |
| `readStream`, `readAhead` 3 / 1 | **108 / 116 MiB/s** | **121 / 122 MiB/s** |
| 1,000 random 4 KiB reads, cold / warm | median 1.6 / 1.4 ms, p99 9 ms | median 1.6 / 1.4 ms, p99 7 ms |
| Append 1 MiB | **137 ms**: 1 page and 1 chunk fetched; 1 page and 27 chunks sent | 318 ms: 1 page and 1 chunk fetched, 17 chunks sent |
| Overwrite 4 KiB at the middle | **302 ms**: 1 page and 1 chunk each way | 457 ms: the same |
| Insert 100 bytes at the middle | **250 ms**: 1 page and 1 chunk each way | **24.7 s** on 1 GiB: 8,209 chunks and 512 MiB, every block after it |
| Resume at half, 12 s later (grace 5 s) | 52 MiB/s, only the rest sent | 63 MiB/s |
| The same at 64 MiB without a session | refused (400: its first chunks are gone) | refused |
| 1 GiB with 1 / 3 commits in flight | 27 / **53 MiB/s** | 35 / **63 MiB/s** |
| 16 writers of 256 MiB at once | **60 MiB/s** in all | |
| The chunker (wasm, one thread) | 426 MiB/s | |

On **FoundationDB** here (one `fdbserver` from `zen-serve init`, 1 GiB, CDC, two runs; ranges cover both):

| | FoundationDB |
|---|---|
| Write, under a session | 27–33 MiB/s, 139 commits |
| Allocated in the cluster's data dir, for 1.0 GiB sent | 1.0–1.9 GiB (the `ssd` engine's files and logs grow ahead of the data) |
| `readStream`, `readAhead` 3 / 1 | 80–94 / 104–116 MiB/s |
| 1,000 random 4 KiB reads, cold / warm | median 1.8–2.0 / 2.0–2.2 ms, p99 4–9 ms |
| Append 1 MiB / overwrite 4 KiB / insert 100 bytes | 0.40–0.43 s / 0.95–1.18 s / 0.93–1.05 s, each 1 page and 1 chunk each way |
| Resume at half, past the grace | 20–25 MiB/s, only the rest sent; without a session, refused |
| 1 GiB with 1 / 3 commits in flight | 12–18 / 16–27 MiB/s |
| 16 writers of 64 MiB at once | 17.4 MiB/s in all |
| zen-serve's peak | 206–324 MiB with one writer, **1,091 MiB with 16** |

A single-process cluster on the same 4 cores, so commits cost more than on the embedded store, and edits about 1 s. Several API nodes on one cluster scale the server side (operations.md §4); this bench doesn't measure that.

On **CI's runner** (`files-bench`: GitHub's `ubuntu-latest`, 4 cores, 16 GB; embedded), the client at **16 GiB**:

| | CDC | Fixed |
|---|---|---|
| Write, under a session | **51 MiB/s**, 2,196 commits (459,627 chunks, 103 pages) | **72 MiB/s**, 2,179 commits (263,173 chunks, 47 pages) |
| Allocated on disk, for 16.0 GiB sent | +17.3 GiB (**1.08×**) | +16.9 GiB (**1.05×**) |
| `readStream`, `readAhead` 3 / 1 | 75 / 76 MiB/s | 97 / 99 MiB/s |
| 1,000 random 4 KiB reads, cold / warm | median 2.9 / 2.3 ms | 3.0 / 2.4 ms |
| Append 1 MiB / overwrite 4 KiB / insert 100 bytes | 110 ms / 1.6 s / 345 ms, 1 page and 1 chunk each | 550 ms / 3.3 s / 18.3 s on 1 GiB (8,209 chunks) |
| Resume at half, past the grace | 27 MiB/s, only the rest sent | 44 MiB/s |
| The same without a session | refused | refused |
| 1 GiB with 1 / 3 commits in flight | 16 / 26 MiB/s | 28 / 39 MiB/s |
| 16 writers of 1 GiB at once | 50 MiB/s in all | |
| The server's peak | 601–622 MiB; 726 MiB with 16 writers | 602–624 MiB |

And at 4 GiB there: the replica writes at 13.0 MiB/s (RSS 571 MiB), edits a byte in 318 ms, reads cold at 63 MiB/s and pins at 16 MiB/s; zen-mount writes at 11.2 MiB/s (456 MiB), reads cold at 48 MiB/s (301 MiB), and a 1-byte write with `fsync` takes 647 ms. Insertions of 1–100 bytes changed 1 chunk 99.5 % of the time there. At four times the size, every edit still costs one page and one chunk.

* **Edits cost the pages they touch,** not the file: the same 1 page and 1 chunk at 4 GiB as at 4 MiB. Fixed chunks are as cheap for overwrites and appends, but an insertion shifts every later block.
* **Pipelining roughly doubles a single upload** (27 to 53 MiB/s under CDC). Above that the server applies commits one at a time (embedded), so 16 writers together go no faster than one.
* **CDC writes are slower than fixed** (51–54 against 67 MiB/s): twice the chunks, each sealed, keyed and counted on its own.
* **Random reads** are one page (memoized after the first) and one chunk per read.

Through the `@zen/fs` replica and zen-mount, 4 GiB at the defaults (CDC, 1 MiB writes):

| | The replica (a file handle) | zen-mount (through the kernel) |
|---|---|---|
| Write, until on the server | 9.9 MiB/s | 9.7 MiB/s (`fsync` and `close`, then the queue drained) |
| Cold read on a fresh cache | 58 MiB/s (1 MiB reads) | 40 MiB/s |
| A 1-byte write at the middle | 385 ms with `close({wait})`: 1 page and 1 chunk each way | 292 ms to `fsync`; 0.4 s to stop with it sent |
| Pin the file | 13.8 MiB/s, kept whole | |

Both write at the local disk's pace: each sealed chunk is a record in the cache dir, written and fsynced on its own, and writers wait once 32 MiB of records are pending (spec/OPS.md §6).

### 7.2 Reuse after an insertion

The chunker at the defaults (min 8,192, average 2^15, max 89,936 at `max_value_bytes` 90,000): a mean chunk of **36.5 KiB**, so a CDC version holds about **196 GiB** (4,499 chunks a page, 1,248 pages), and 98 GiB at the fill rule's worst. Over 1,000 random insertions of 1–100 bytes into 4 MiB of random data, the chunks that changed:

| Chunks changed | 1 | 2 | 3 | 4 | 6 |
|---|---|---|---|---|---|
| Insertions | **98.1 %** | 1.4 % | 0.2 % | 0.1 % | 0.2 % |

Normalized cutting depends on the position within a chunk, so an insertion can move a cut, and a few chunks can follow before the cuts line up again. **Content-defined cuts never resync in periodic data** (bytes repeating with a short period) or long runs of zeros: after a length-changing edit, everything after it is cut again. A run of zeros is cut at one length the chunker key decides, since the gear hash is constant after 64 zero bytes. That length is `max` for most keys, and shorter, down to `min + 1`, for about 1 key in 1,700 at the defaults (simulated; 1 in 54 at `min` 256, average 2^10, `max` 8,128; measured over 10,000 keys of the real chunker: 1.87 %). So a sparse file under CDC can hold up to `max/min` times the chunks. Use `chunking: fixed` for disk images and sparse-heavy files (spec/OPS.md §7).

### 7.3 Memory

Peak resident set, with the defaults:

| What | Peak RSS | What bounds it |
|---|---|---|
| **zen-serve, one 4 GiB writer** | **587–637 MiB** (1.9–2.7 GiB before milestone 8 step 7) | redb's cache (`[storage] cache_bytes`, 256 MiB), commits in flight (`limits.commit_buffer_bytes`, 64 MiB of bodies), 2 malloc arenas |
| **zen-serve, 16 writers at once** | **691 MiB** (3.1 GiB before) | the same |
| zen-serve under the replica bench | 499–541 MiB | |
| zen-serve on FoundationDB, one writer / 16 | 206–324 / 1,091 MiB | FoundationDB's client library (its own cache and threads), not bounded by zen-serve's settings |
| `@zen/client`, one 4 GiB write | 495–962 MiB, of which 110–160 MiB buffers | 3 commits in flight, the page memo |
| `@zen/client`, 16 writers | 2,076 MiB (1.4 GiB of buffers); 3,597 MiB at 1 GiB each on the runner | 16 × 3 commits of up to 8 MB in flight |
| `@zen/client`, one 16 GiB file (the runner) | 1.2–1.9 GiB peak, of which up to 762 MiB of heap (at the insertion) | mostly garbage: see below |

**What the client keeps** (milestone 8 step 8; after a full collection, a file's index kept as a caller keeps it): about 11 MiB per GiB written was live before, all of it the written file's chunk index, one small `Uint8Array` per id and per hash, about 390 B a chunk. The index is now packed (about 52 B a chunk, 53–59 measured: `chunkindex.test.ts`), so a 16 GiB file's is about 24 MB, and one at the CDC capacity about 300 MB. The rest of the peaks above are garbage: the benches sample peak RSS and heap without collecting, and V8 lets the heap grow toward its limit before a full collection. wasm memory adds about 35 MiB, fixed.
| The `@zen/fs` replica, writing 4 GiB through a handle | **564 MiB**; `dirtyBytes` at most 65 MiB, `pendingBytes` at most 39 MiB | the handle (64 MiB), the records' backlog (32 MiB) |
| The replica, a cold read / a pin | 541 / 831 MiB | fetched content dropped past `pendingBytes`; pins fetched in windows |
| zen-mount, writing 4 GiB / reading it back | **465 / 296 MiB**; its cache dir at most 1.5 GiB on disk | the replica's bounds |

**A streamed read, live** (milestone 9 step 3b): a 256 MiB file, the JS heap plus array buffers over the base, after a full collection with array buffers swept at once (`--no-concurrent-array-buffer-sweeping`), sampled every 50 ms. Before that flag, the same reads measured 2 to 4 times as much: freed buffers V8's concurrent sweeper hadn't released yet, real memory until it does.

| What | Live, at most |
|---|---|
| `Tree.readStream`, read-ahead 0 / 1 / 2 / 3 (before the read-ahead fix) | 5–7 / 9–12 / 13 / 13–17 MiB |
| `Tree.readStream`, read-ahead 3, nothing pulled before a read (after) | 16–17 MiB |
| A replica's `createReadStream`, `pendingBytes` 0 / 4 MiB / 32 MiB (the default) | 17 / 22–24 / 47–51 MiB |
| `@zen/sw` `handle`, `pendingBytes` 4 MiB: fetching / content already kept | 20.8–35.5 / 5–8 MiB |

A read holds the window read, `readAhead` windows ahead (4 MiB each), the transient copies of those being fetched (the response, the sealed chunks, the plaintext), and up to `pendingBytes` of fetched content waiting to be written to the local store. That last is the largest item at the default. zen-wasm's linear memory stayed at 30.9 MiB throughout.

**What the server's memory was** (measured with a probe, the server's `VmHWM`, `smaps_rollup` each second, and heaptrack; spec/OPS.md §6):

| redb cache | Allocator | 1 writer: write | read | 16 writers |
|---|---|---|---|---|
| 1 GiB (redb's default) | glibc as is | 1,927 MiB | 2,668 MiB | 3,071 MiB |
| 1 GiB | `MALLOC_ARENA_MAX=2` | 1,349–1,401 | 1,613–1,667 | |
| 1 GiB | jemalloc (preloaded) | 1,750 | 1,815 | |
| 256 MiB | glibc as is | 1,362 | 1,358 | |
| 256 MiB | `MALLOC_ARENA_MAX=2` | 637 | 639 | 908 |
| 64 MiB | `MALLOC_ARENA_MAX=2` | 273 | 274 | |
| **256 MiB, 2 arenas, the commit budget (the defaults now)** | | **613** | **621** | **712** |

Three causes: redb puts every page a commit writes into its cache, so a steady write fills it whatever its size; glibc keeps what's freed in each thread's arena (0.6–1 GiB here); and embedded commits apply one at a time while the ones waiting held their bodies and decoded forms, with nothing bounding them (about 280 MB of 630 MB at 16 writers). Large-file throughput was the same from a 64 MiB cache up; 256 MiB is a hedge for metadata-heavy loads, which weren't measured.

### 7.4 Upload sessions

* **Cost:** about 200 B of records per session and one `ur` key per chunk and page put under it, about 0.2 % of a CDC upload, until the session closes or expires; each counts as a key in the fs quota.
* **What they buy:** a resume after the grace period sends only the rest (§7.1). Without a session, content uploaded before the grace ran out is collected, and the resume is refused (400 `unknown chunk in page`).
* **The upload state** a client keeps for a resume stays compact: at most 566 KiB (CDC) and 703 KiB (fixed) for 4 GiB, the pages done plus the tail since the last full page.

### 7.5 A Loro snapshot as a file

A document whose snapshot is past half of `max_commit_bytes` compacts to a zen-fs file (zendb.md §20.5). With 256 updates of 64 KiB of text, a **31 MiB** snapshot (`packages/loro/test/bench.test.ts`, median of 3):

| | ms |
|---|---|
| Compact it to a file (an upload under a session, and one transaction for the row and the write) | **618** |
| Open the document from it (the row, the version, a whole read and the import) | **305** |
| For comparison: open from an inline snapshot plus a 100-event tail | 9.5 |

### 7.6 The service worker (milestone 9)

`packages/sw/e2e/bench.spec.ts`, opt-in (`ZEN_BENCH=1`, `ZEN_BENCH_GIB`, 1 by default), runs in Chromium against the release server, as `npx playwright test packages/sw/e2e/bench.spec.ts --project sw`. One enrolled context reads a keystream file of 1 GiB and a 600 s WAV through the worker (spec/sw.md). Timings in the page are taken inside `page.evaluate`, since content pages run no scripts. The worker's memory comes from CDP on its target (`Runtime.getHeapUsage`: the JS heap plus array buffers' backing stores; zen-wasm's linear memory isn't included, about 31 MiB). Here, 5 runs; ranges cover them:

| | Through the worker |
|---|---|
| First start after enrollment (a navigation: sign-in, unlock, an empty replica catching up) | 116–148 ms |
| A running worker, a small file, to the headers | median 2.8–3.6 ms |
| **A stopped worker** (CDP `stopAllWorkers`), a navigation: the wasm from Cache Storage, the session resumed, the fs unlocked, the replica loaded from IndexedDB | **median 85–110 ms**, p90 91–121 |
| **Read whole**, cold / again / a third time | **41.7–49.4** / 41.0–46.2 (collected every 250 ms) / 45.0–48.1 MiB/s |
| For comparison, in Node on the same server: `Tree.readStream` / a replica's `createReadStream` (a memory store, `pendingBytes` 8 MiB) / `@zen/sw`'s `handle` over it | 123–144 / 130–137 / 130–135 MiB/s |
| The worker's heap and buffers while reading, over its rest (1.4 MiB heap, 0.7 MiB buffers): sampled with garbage / after a collection | +106–114 / **+28–35 MiB** |
| 64 KiB ranges at random offsets, to the end: cold / read before | median 6.4–8.0 / 5.0–6.1 ms |
| **Open-ended ranges** (`bytes=a-`, as media asks), to the headers | **median 19–21 ms** (287 ms before the fix below) |
| **`<audio>` seeks** to random points of the WAV, until `seeking` is false (polled: a few ms of resolution) | **median 47–72 ms**, p90 103–122 (320–527 ms before) |

On **CI's runner** (`files-bench`: GitHub's `ubuntu-latest`, 4 cores, Playwright's Chromium 141), **4 GiB**, one run:

| | Through the worker |
|---|---|
| First start after enrollment / a running worker, a small file / a stopped worker | 47 ms / median 1.4 ms / median 58 ms (p90 63) |
| Read whole, cold / again (collected every 250 ms) / a third time | **53.4** / 43.8 / 61.5 MiB/s, the headers in 15 ms |
| In Node: `Tree.readStream` / a replica's `createReadStream` / `handle` | 178.9 / 166.6 / 163.0 MiB/s |
| The worker's heap and buffers, with garbage / live | +102 / **+37.6 MiB** |
| 64 KiB ranges, cold / read before, to the end | median 5.4 / 6.1 ms |
| Open-ended ranges, to the headers / `<audio>` seeks | median 20 ms / median 35 ms (p90 99) |

* **The fix the bench found** (milestone 9 step 5): a media seek waited for 16 MiB. `handle` answers once it has the first piece (sw.md §6), and a read with no end started with a 4 MiB window and 3 more fetched alongside. `readStream`'s windows now start at about 64 KiB and double up to 4 MiB (docs/CLIENT.md), so the first bytes come after one small fetch. The largest window, and so a read's memory, is unchanged.
* **The worker reads at a third of Node's rate,** here and on the runner. The replica and `handle` run at `readStream`'s rate in Node, so the cost is in the browser, and not separated yet (TECH_DEBT TD-SW-THROUGHPUT).
* **Live memory through the worker** (+28–35 MiB) matches `handle` in Node (§7.3: 20.8–35.5 MiB at `pendingBytes` 4 MiB).
