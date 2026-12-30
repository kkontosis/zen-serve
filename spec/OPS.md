# Operating and developing zen-serve: pitfalls

Practical notes for running zen-serve and for working on it. Numbers (storage cost, retention, sizes, timings) are in [`docs/STATS.md`](../docs/STATS.md); how to deploy is in [`operations.md`](operations.md).

## 1. Building

| You want | Command | Needs |
|---|---|---|
| The default server | `cargo build -p zen-server --release` | a C compiler (ring) |
| Pure Rust | `cargo build -p zen-server --release --no-default-features` | Rust only |
| No C compiler call at all | `… --no-default-features --features pure` | Rust only |
| FoundationDB backend | add `--features fdb` | `libfdb_c` (`scripts/install-fdb.sh`) |

Pitfalls:
* **`-lfdb_c` not found** when linking an `fdb` build: `libfdb_c.so` isn't on the linker path. `scripts/install-fdb.sh` run as root links it into `/usr/lib`; otherwise set `LIBRARY_PATH` and `LD_LIBRARY_PATH` to `DEST/usr/lib`. **Running the script as root into a scratch directory re-points `/usr/lib/libfdb_c.so` there**: deleting that directory afterwards breaks every `fdb` build until you re-run the script for the real install (or fix the link).
* **Without `fdb` there are no FoundationDB commands**: `init`, `join`, `token`, `backup` and `restore` don't exist in that binary. That's intended for small embedded-only builds.
* **Debug builds compile dependencies with `opt-level = 3`** (crypto is unusably slow otherwise), so the first build is slow and the dependency artifacts are big.
* **Release builds use LTO and one codegen unit**: small and fast binaries, but a release rebuild after any change takes about 2 minutes. Use debug builds while developing.
* **Test features:** zen-server's tests depend on zen-server itself with `default-features = false`, so `--no-default-features` really tests the pure build. A test that builds its own reqwest client must call `zen_server::tls::install_default()` first.

### 1.1 The TypeScript packages

| You want | Command | Needs |
|---|---|---|
| The WASM module | `scripts/build-wasm.sh` | the `wasm32-unknown-unknown` target, `wasm-bindgen-cli` at the Cargo.lock version |
| `@zen/client` | `npm ci && npm run build -w @zen/client` | Node 22 |
| `@zen/db`, `@zen/fs`, `@zen/loro` | `npm run build -w @zen/db` (and so on); tests and apps use the sources, except the zen-mount CLI test, which runs the built `@zen/client` and `@zen/fs` |
| `zen-mount` | `npm run build -w @zen/fuse` | `libfuse-dev`, `pkg-config` and a C compiler when `npm ci` runs (`@cocalc/fuse-native` compiles against libfuse 2); `fusermount` to mount |

Pitfalls:
* **wasm-bindgen versions must match exactly.** The `wasm-bindgen` crate is pinned (`=0.2.129` in zen-wasm and zen-proto) and the CLI must be the same version; `build-wasm.sh` checks and says how to install it.
* **A stale WASM module.** After a change in zen-core, zen-proto or zen-wasm, run `scripts/build-wasm.sh` again: the tests load `packages/zen-wasm/pkg`, which isn't rebuilt by cargo.
* **The client tests spawn `target/debug/zen-serve`** (or `$ZEN_SERVE_BIN`): build it first, after server changes too.
* **`npm ci` without libfuse 2** skips `@cocalc/fuse-native` (an optional dependency): everything but `zen-mount` works, and its tests skip.
* **A FUSE mount left behind** by a killed process: `fusermount -u <dir>`.

### 1.2 TypeScript tests

| You want | Command |
|---|---|
| Every Node test | `npx vitest run` (it builds the apps and `zen-connect` once first, `scripts/vitest-setup.ts`: their workers run from `apps/dist`) |
| One file | `npx vitest run packages/db/test/txn.test.ts` |
| The browser tests | `npx playwright test` (builds the apps first); one project: `--project=apps` |
| The measurements | `ZEN_BENCH=1 npx vitest run packages/db/test/bench.test.ts packages/loro/test/bench.test.ts` (docs/STATS.md §5.4); relayed services: `ZEN_BENCH=1 npx vitest run apps/echo/test/bench.test.ts apps/mail/test/bench.test.ts` (§5.5, measured with `ZEN_SERVE_BIN` set to a release build) |
| Integrity's measurements | `ZEN_BENCH=1 ZEN_SERVE_BIN=target/release/zen-serve npx vitest run packages/client/test/integritybench.test.ts` (§6.1–§6.2; build it with `cargo build --release -p zen-server --features test-utils`) |

Pitfalls:
* **A server per test file.** Each file spawns its own zen-serve in `beforeAll`; tests in one file share it, so give each test its own database name or topic.
* **`--project=apps`, with the `=`.** In the spaced form Playwright takes the next argument as another project name.
* **Await your own work before closing.** `Db.close()` waits up to 5 s for running transactions, which then fail `closed`; a test that fires writes without awaiting them sees those failures. Keep the promises and await them (`Promise.allSettled`) before a restart.
* **Poll with a deadline** (`until`), never a fixed sleep: consumers, the indexer and the stream run in the background.
* **Kill only the processes you spawned** (app workers, servers), by PID, never `pkill -f`.
* **Several runs at once:** set `ZEN_APPS_BUILT=1` on all but one (or on all, after a build): the build empties `apps/dist/<app>` first, and a worker starting meanwhile fails with `MODULE_NOT_FOUND`. After changing an app's sources, rebuild it (`node scripts/build-apps.mjs <app>`), or its workers run the old code.

### 1.3 Relayed-service tests

The relayed services' tests (`crates/zen-svc`, `apps/echo`, `apps/mail`, `packages/svc`) run real clients, and say which one is missing:

| Tool | Used by | Install (Ubuntu) |
|---|---|---|
| `openssl` | `s_client` against the TLS engine; the test certificates (`testCerts`) | `openssl` |
| `ssh`, `ssh-keygen` | OpenSSH against the SSH engine and the `ssh()` layer; `zen-connect` as a `ProxyCommand` | `openssh-client` |
| `python3` | `smtplib` and `imaplib` against the mail app (run as `python3 -I`) | `python3` |
| `git` | `git ls-remote` against the echo app's upload-pack stub; `packages/git`'s tests (clone, push and the rest, with git 2.43 here and the runners' 2.56) | `git` |

* **OpenSSH 9.6** (Ubuntu 24.04) has `sntrup761x25519-sha512`, under its `@openssh.com` name only, which `tests/openssh.rs` tests on every build, but no `mlkem768x25519-sha256` (9.9) and no `ssh-mldsa44-ed25519` keys (10.6). `tests/openssh_pq.rs` is ignored unless `ZEN_TEST_SSH` names an OpenSSH 10.6 or later: `scripts/build-openssh.sh <prefix>` builds 10.6p1 from source in about a minute. CI's `openssh-pq` job does this, on demand only (`workflow_dispatch`); start it after changing `crates/zen-svc/src/ssh/kex.rs`, `keys.rs` or `cipher.rs`.
* **Ports.** Each test world gives its services free ports on 127.0.0.1; nothing listens on a fixed port.
* **Takeover tests** SIGKILL handler workers and wait out a 1 s lease. A loaded machine stretches them; their bounds leave room for that, so a failure there is worth reading, not re-running.

### 1.4 Block-device tests

`crates/zen-ublk/tests/devices.rs` runs `zen-ublk` as a real block device, so it is a suite of its own behind `--features device-tests` (as FDB's tests are behind `fdb`), and runs as root:

```sh
# cargo builds as you; only the test binary runs under sudo:
CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER='sudo -E' cargo test -p zen-ublk --features device-tests,ublk --test devices
```

* **Needs:** `/dev/fuse` and `fusermount3` (`fuse3`), loop devices, `mkfs.ext4` and `e2fsck` (`e2fsprogs`); for ublk, `modprobe ublk_drv` (Ubuntu: `linux-modules-extra-$(uname -r)`) and libclang at build time.
* **Without `/dev/ublk-control`** the ublk tests say so and return; `ZEN_TEST_REQUIRE_UBLK=1` (CI's `devices` job) makes that a failure.
* **A test that panics** unmounts and detaches what it set up (its `Cleanup` guard). After a SIGKILLed run, check `losetup -a` and `mount | grep zen-ublk`.
* **The benches** (docs/STATS.md §6.3): `cargo test --release -p zen-ublk --features device-tests[,ublk] --test devices bench -- --ignored --nocapture --test-threads 1`, as root. CI's `devices-bench` job runs them when started by hand (`workflow_dispatch`).

## 2. What fills the disk

### 2.1 In production

From fastest-growing to slowest (rates and retention in STATS.md §2–3):
1. **The event log: forever.** Appends are never deleted (`TD-LOG-RETENTION`). A busy topic grows without bound.
2. **Continuous backups: forever.** FoundationDB backups keep snapshots and mutation logs until you run `fdbbackup expire`.
3. **File rewrites:** up to 2× the rewritten bytes for 24 h (the chunk grace period), more if clients don't reuse unchanged chunk ids.
4. **Deletes:** nothing is freed for about 8 days (7-day horizon, then 24 h chunk grace). Deleting to make room doesn't help quickly.
5. **Unresolved sibling versions:** concurrent writes keep every sibling until a client resolves them.
6. **The embedded file never shrinks**: freed pages are reused, but the file keeps its peak size (`TD-STORE-COMPACTION`).
7. **FoundationDB trace logs:** about 100 MB per `fdbserver` process.
8. **Replication:** `double` and `triple` store every byte two or three times across nodes.
9. **Open upload sessions** (api.md §12.1): a session references every chunk and page put under it until it's closed or expires, 7 days by default (`upload_ttl_secs`) and at most 30 (`upload_max_ttl_secs`), with at most 64 open per user and fs. An abandoned upload holds its content that long, not one grace period. A user removed from the ACL keeps their sessions until they expire. A client that lost its upload state can list its sessions and close them (`Tree.uploads`, `closeUpload`).
10. **Relayed connections:** input waits in storage until a handler acks it, output until it is written. Each connection holds at most `window` plus `out_window` bytes, so a service holds at most `max_conns × (window + out_window)` per node (1,024 × 1.25 MiB, about 1.3 GB, by default), counted in the fs quota. It is freed as the bytes move: a handler that stops acking holds its connections' share until they time out.

**FoundationDB stops accepting writes when a disk is nearly full.** Everything stalls: reads and status calls time out (`fdbcli status` hangs), and transactions in flight end with `commit_unknown`. Free space and it recovers by itself within seconds. **Watch free disk, and alert well before 10 %.**

### 2.2 While developing

| Consumer | Size (measured) |
|---|---|
| `target/` with debug, clippy, `fdb`, pure and wasm builds | **20–25 GB** |
| One extra git worktree with its own `target/` | **~8 GB** per worktree |
| Release builds of all variants | ~1.5 GB |
| A FoundationDB test cluster | ~300 MB data + ~110 MB trace logs |
| `bench_file_cdc` (an ext4 image as a zen-fs file under CDC, `tests/devices.rs`) | **up to ~20 GB** while it runs here, and **up to ~70 GB** on CI's runner: about 9 GB stored by the in-process server here and 16–68 GB there (every flush's new chunks, until their grace: TD-FS-GC-BACKLOG), the store's overhead, and zen-mount's cache dir. `bench_file_fixed` needs about a third of that. Free `target/debug` first (below) |
| Each `scripts/install-fdb.sh` test install | 144–277 MB |
| The large-file benches (STATS.md §7) at `ZEN_BENCH_GIB` = N | about **3 × N GiB** free under `$TMPDIR` (they refuse to start with less): the server's data dir holds about 1.1 × N, plus superseded content until its 5 s grace, plus the replica's or zen-mount's cache dir (up to 1.7 GB at 4 GiB). The client bench writes a second file of N and two of 1 GiB |

* **Measure redb's file with `du`, not `ls`:** it grows sparse, and its apparent size was twice what it held.

* **Use `CARGO_INCREMENTAL=0`**: incremental caches are large and rarely worth it with LTO-free debug builds of this size.
* **Delete `target/debug/incremental`** when space runs low; it is the first thing to go.
* **Stale test executables pile up in `target/debug/deps`**: each integration test binary is ~200 MB, and every feature set or dependency change links a new one beside the old. Deleting the ones not built today (`find target/debug/deps -maxdepth 1 -type f -perm -u+x ! -name '*.*' ! -newermt today -delete`) freed 13 GB once; cargo relinks what it needs.
* **Don't build in several worktrees at once**; each one needs its own ~8 GB `target/`.
* **A full disk kills the FoundationDB test cluster**, and the next test run then **hangs silently** on a database that isn't there (the test process sits idle at 0 % CPU). Check `df` and `fdbcli status` before suspecting the code.

## 3. FoundationDB test cluster pitfalls

* **It dies quietly** (full disk, container restart). A hung `cargo test --features fdb` with no CPU use almost always means the cluster is down. Restart it with `zen-serve serve -c node.toml` (or `init` for a new one) and wait until `fdbcli --exec status` shows Healthy.
* **`advance_version` (export/import tests, `zen-serve migrate`) forces a recovery.** Parallel tests then see `commit_unknown` or `too_old`. Every transaction that creates or reads state at start-up must retry those (the `txn_loop!` macro, with `idempotent` for create-if-absent writes).
* **The version clock lags on an idle cluster** (up to ~2 s per step). Tests that wait for a lease, a claim or a sweeper age must **poll with a deadline**, never sleep a fixed time.
* **Never `pkill -f zen-serve` or `pkill -f cargo`**: it can match your own shell. Kill explicit PIDs.

## 4. Advice for the next milestones: don't pay for slow paths you don't need

The milestones so far spent most wall-clock time on rebuilds, full test matrices and a dead test cluster, not on code. To keep the next ones fast:

1. **Iterate on the embedded backend only.** Every server test runs on both backends with the same semantics. Run the FoundationDB suite **once, before the final commit** of a piece of work, and let CI's `fdb` job be the gate.
2. **Run only the tests you touch:** `cargo test -p zen-server --test fs`, or a single test by name. The full workspace suite takes minutes; one test file takes seconds once built.
3. **Let CI cover the feature matrix.** Locally, check the default build. CI runs the pure-Rust build, the no-C-compiler check and FoundationDB in parallel, in 2–4 minutes. Running all five clippy variants locally costs far more.
4. **Use `cargo check` while writing code**, not `cargo build` or `cargo test`. Build once you need to run something.
5. **Never build release while developing.** LTO makes every release rebuild ~2 minutes. Measure sizes once, at the end.
6. **Keep sweeper and lease tests short:** set tiny horizons, grace periods and sweep intervals in the test config (existing tests use 1–8 s), and poll for the result.
7. **Keep test Argon2id at the floor** (64 MiB, t=1). Production parameters (1 GiB) would make every sign-in test take seconds.
8. **Reuse expensive test fixtures:** generated RSA keys, TLS certificates and FoundationDB clusters. Never generate them per test.
9. **One working tree, one `target/`.** Parallel agents or worktrees each pay for a full build and ~8 GB of disk. If work must run in parallel, give it separate files and let one build verify both.
10. **Check the environment first when something hangs:** free disk, then the FoundationDB cluster, then the code.
11. **The client milestones (4–5) don't need FoundationDB at all.** Iterate with `npx vitest run packages/client/test/<file>`: one file spawns its own embedded server in milliseconds. Develop the client library against an embedded server. The server already behaves identically on both backends, which its tests prove.

## 5. Integrity pitfalls

Integrity is described in [`docs/INTEGRITY.md`](../docs/INTEGRITY.md); these are the ways to get it wrong in production.

* **Keep the pins.** A device's pins (the TS client's `local` store, the Rust client's pins file, zen-ublk's volume pin) are what it verified. Lose them and the next run trusts whatever the server shows at its first sync, and a rollback to before that sync goes unnoticed. Back them up with the device key, keep them on persistent storage (not a container's ephemeral disk), and never delete them to silence an alarm: they are the evidence.
* **An authenticated namespace serializes its writers.** Every commit rewrites its NsRoot, so concurrent writers of one authenticated namespace conflict and retry (zendb.md §14.5). Put balances, permissions and other state where freshness matters there, and keep high-rate, independent writes (logs, chat messages, telemetry) in a basic namespace.
* **`sigEvery: 1` in a browser** signs a checkpoint after every change: 2.6 ms of WASM per change, plus a put of about 4.4 KB (docs/STATS.md §6). Natively it's 0.2 ms. Use it for handlers and volumes that need the window closed, and the default cadence elsewhere.
* **Checkpoints count toward the fs quota:** up to `checkpoint_keep` (1,024) per device, about 4.5 MB per device that keeps writing. Lower `limits.checkpoint_keep` for fs with many devices and small quotas; a verifier needs only each device's newest.
* **`adversary = true` is for tests only.** The server refuses it unless built with `test-utils`, and production builds shouldn't have that feature.

## 6. Memory

**RAM is a first-class cost.** Treat it like disk and round trips: every buffer, queue, cache and backlog gets a bound, a setting for it, and a measured figure. Milestone 8 step 6b found zen-mount at 1.9 GB under an image workload, although every part looked bounded on its own. The rules:

* **Producers wait for slow consumers.** A write-behind, a queue or a prefetch that only grows when its consumer is slower holds whatever the consumer hasn't taken. Wait on it instead (the replica's records: `pendingBytes`, 32 MiB by default). A cache may drop instead of waiting: the replica doesn't keep fetched content while its records are past the bound, so reads stay fast.
* **Count bytes, not items.** "256 pages" sounds small, but a decoded page of 5,624 chunk ids is about 1 MB of heap: each id is an object of about 190 B, against 16 B on the wire. Bound caches by what they hold (the page memo: `pageMemoIds`, 65,536 ids, about 12 MB).
* **Never hold a whole file.** Fetch, seal and copy in windows. A pinned file's content is fetched 256 chunks at a time, and each window waits for the store.
* **Peaks stay.** Node's allocator and wasm's linear memory keep what they grew to: RSS after a burst stays at the burst's size, and `VmHWM` is what a host has to provision. A backlog that drains is still a cost.
* **Garbage counts until collected.** V8 lets the heap grow to a large share of the machine before a full collection, so churn (decoding the same large structure over and over) shows up as RSS even when little of it is live.

**The settings** (with their defaults):

| What | Setting | Default |
|---|---|---|
| A file handle's written bytes in memory | `ReplicaOptions.dirtyBytes`, `zen-mount --dirty-size` | 64 MiB |
| Records waiting to be written to the local store, written or fetched (a read holds up to this much of what it fetched) | `ReplicaOptions.pendingBytes`, `zen-mount --pending-size` | 32 MiB; the service worker's replica 8 MiB (sw.md §8) |
| Chunk ids in decoded pages kept per tree | `TreeOptions.pageMemoIds` (`ReplicaOptions.pageMemoIds`, `zen-mount --page-memo`) | 65,536 (about 12 MB) |
| Decoded pages kept per tree | `TreeOptions.pageMemoPages` | 256 |
| Read-ahead windows of `readStream` | `readAhead` | 3, of up to 4 MiB (the first 64 KiB, each twice the last) |
| Upload commits in flight | `WriteOptions.parallel` | 3 × `max_commit_bytes` |
| Content kept on disk (not RAM) | `ReplicaOptions.cacheBytes`, `zen-mount --cache-size` | 1 GiB |
| **zen-serve:** the embedded backend's page cache | `[storage] cache_bytes` | 256 MiB |
| **zen-serve:** commit bodies read and held at once | `[limits] commit_buffer_bytes` | 64 MiB |
| **zen-serve:** malloc arenas (glibc) | set at start-up; `MALLOC_ARENA_MAX` or `GLIBC_TUNABLES` overrides | 2 |

**The server** (milestone 8 step 7 found it at 1.9–3.1 GiB under large uploads; now 0.6–0.7 GiB, STATS.md §7.3):
* **A cache fills with writes too.** redb puts every page a commit writes into its read cache, so a steady upload fills it to `cache_bytes` whether or not anything reads those pages again. Size it for the metadata that's read, not for the data.
* **glibc keeps freed memory per arena,** and each thread that allocates can get one: the blocking pool's threads ran commits, and 0.6–1 GiB was memory freed but kept. zen-serve caps the arenas at 2 before any thread starts, unless the environment sets them.
* **Waiting requests are memory.** Embedded commits apply one at a time; the ones waiting held their bodies and decoded forms, which grew with clients × `parallel` × the commit size. A commit now takes its Content-Length from `commit_buffer_bytes` after it's authenticated and before its body is read, and holds it until it's answered. The budget is fair: a commit waits behind those queued before it, even if it would fit.
* **A stalled body holds its share.** A signed-in client that sends a commit's headers and then stops holds its part of the budget until the connection drops (zen-serve has no body read timeout), so enough stalled commits can make the node's other commits wait (TD-MEMORY).
* **Measuring the server:** `VmHWM` and `/proc/PID/smaps_rollup` (anonymous against file-backed) sampled each second; `MALLOC_ARENA_MAX=2` or a preloaded jemalloc to tell fragmentation from live memory; heaptrack, on a build with symbols (`CARGO_PROFILE_RELEASE_STRIP=false`, `DEBUG=line-tables-only`), for what is live at the peak and where it was allocated. heaptrack's wrapper doesn't pass `SIGTERM` on, so stop the server under it by its own PID.

**Measuring:**
* **Peak RSS:** `VmHWM` in `/proc/PID/status` (the device benches report it per daemon).
* **The split:** `process.memoryUsage()` separates the JS heap, `external`/`arrayBuffers` (byte buffers) and the rest (wasm memory, native).
* **Any Node process, without changing the code:**
  * `NODE_OPTIONS="--require memlog.cjs"`, a preload that logs `memoryUsage()` every 500 ms and calls `v8.writeHeapSnapshot()` past given RSS thresholds
  * then group the snapshot's large objects by their retainer path
  * A snapshot forces a full GC first, so what it shows is live. A big gap between it and `heapUsed` is garbage.
* **Array buffers after `gc()`** still count the ones just freed: V8 releases their memory on a concurrent sweeper, later. A streamed read measured 2 to 4 times its live figure that way (milestone 9 step 3b). For live figures, set `--no-concurrent-array-buffer-sweeping` (`v8.setFlagsFromString`, as `packages/sw/test/memory.test.ts` does); the difference is still memory the process holds until the sweep.
* **Bounds go in tests:** each bound has a test that fails with it off (`packages/fs/test/memory.test.ts` and `handles.test.ts`, the page memo case in `cdc.test.ts`).

Known hot spots, measured or not yet: TD-MEMORY (spec/TECH_DEBT.md).

## 7. Large-file pitfalls

* **CDC for content, fixed for images.** Content-defined cuts resync after an insertion within a chunk or two (STATS.md §7.2), but never in periodic data or long zero runs (cut at one length the chunker key decides: `max` for most keys, as short as `min + 1` for about 1 in 1,700 at the defaults, STATS.md §7.2): after a length-changing edit, everything after it is cut again. Disk images and sparse-heavy files belong under `chunking: fixed` (`fs.setPolicy`), whose in-place writes keep their blocks. A sparse file's zeros are written as content either way (TD-FS-SPARSE).
* **A fixed-chunk insertion costs the rest of the file:** every later block shifts (half of a 1 GiB file re-uploaded in 25 s, STATS.md §7.1). Prefer CDC for files edited by insertion.
* **Long uploads need a session.** Without one, content uploaded more than `chunk_grace_secs` before the write lands is collected, and the write or a resume fails (`unknown chunk in page`). `writeFile` and `upload` take `{session: true}`, and the replica's sender and Loro's file snapshots use one when the server has `upload_sessions`. The bench's 5 s grace made this certain; the default day only bounds it.
* **Sessions hold storage** until they close or expire (§2.1).
* **A cross-backend `migrate` or `import` changes the version scale,** so upload sessions (like leases) may read as expired on the target, and their uploads start over.
* **A whole rewrite without index records reads the file once** to find what it can reuse. `edit`, `append` and a replica's file handle don't: they cost the pages they touch.
* **zen-mount's `fsync` is durable on the device,** in its cache dir, not on the server: the server has the write once the queue drains, which a stop waits up to 10 s for. A volume (docs/BLK.md §8) is the frontend whose `fsync` reaches the server.
* **The CDC capacity is about 196 GiB a version** (98 GiB at the fill rule's worst); the writer picks fixed chunks for a larger file whose size it knows, and otherwise fails `too_large` (TD-FS-CDC-HUGE).

## 8. Static-file and content-origin pitfalls

* **`static push` on the embedded backend needs the server stopped:** it opens the store as `export` does, and only one process can (operations.md §9). `unencrypted_source = "replicated"` is for FoundationDB, where a push runs while every node serves.
* **One push at a time.** Two at once pick the same new generation and mix their files.
* **A push replaces the set; downloads started two pushes back end early** (an errored body, never other bytes): the generation before the current one is kept, older ones are cleared.
* **The content origin is matched by `Host`,** with or without its default port. Behind a proxy, pass the client's `Host` through, or every request on the content host reaches the app's routes.
* **The content origin needs its own `[content] dir`** with `boot.html` in it: without it, every navigation there gets the sandboxed 503 `starting`, and the worker is never registered.

## 9. Git pitfalls

* **Git sets `GIT_DIR` for a remote helper,** and may set more (`GIT_WORK_TREE`, `GIT_INDEX_FILE`, `GIT_OBJECT_DIRECTORY`, …). They override `git -C <dir>`, so every git command the helper runs on its mirror runs without them (`cleanEnv`, packages/git/src/mirror.ts). The hook is the exception: it keeps the quarantine's variables, since the pushed objects are only there.
* **Git runs `git-remote-<scheme>`:** `zen+http://` URLs need the program under the name `git-remote-zen+http` too.
* **`git index-pack --strict` needs a repository holding the pack's bases,** and git 2.43 segfaults running it outside any repository. So the mirror imports packs in their `seq` order, inside the mirror (git.md §5).
* **`push.negotiate=true` needs protocol v2.** Git gives a `connect` helper no `GIT_PROTOCOL`, so the helper starts `upload-pack` with `version=2`, or that push prints "--negotiate-only requires protocol v2".
* **The tests give git a config of its own** (`GIT_CONFIG_GLOBAL`, `GIT_CONFIG_NOSYSTEM=1`): a developer's global config (here `push.negotiate`, `init.defaultBranch`) changes what git does.
* **A read-only member can't create the `git` database:** a test that reads it as one opens it as a writer first.
* **`git repack` runs `update-server-info` itself** unless given `-n`. `zen-git publish` passes `-n` and runs it explicitly, after HEAD is set, so the dumb-HTTP files describe the final copy (and a test that leaves the step out fails).
* **A `static push` of a published repo replaces the whole site,** and dumb HTTP is read only: pushes go to the `zen://` URL.
* **A purged node reads as an empty stream,** not an error: `Tree.readStream` finds no version. So a pack download checks its byte count against the `packs` row, and an empty one is `PackGone` (git.md §5).
* **Every writer of an authenticated zen-db database conflicts with every other on its NsRoot** (zendb.md §14.5), and every commit that touches a tree serializes at the tree's header (fs.md §7). So a commit that is slow to build loses to a stream of fast ones. The first repack marked all its rolled-up rows in one commit, reading each with a `get` of its own; under 2,000 pushes in a row it lost every time, zen-db's consumer reran the handler on each `conflict` without reporting it, and the live packs grew to 1,800. A repack is now a few short commits (one range read, then 16 rows per commit), each retried alone (git.md §9).
* **`git http-backend` refuses `receive-pack` unless `REMOTE_USER` is set** (or `http.receivepack` is true): it treats a push without an authenticated user as anonymous. The local server sets `REMOTE_USER=zen` after its own token check, and passes `Content-Encoding` as `HTTP_CONTENT_ENCODING`, since git gzips large requests.
* **Git's SSH sends `GIT_PROTOCOL` with `-o SendEnv=GIT_PROTOCOL`,** an `env` request, and only when it takes the ssh program for OpenSSH (`GIT_SSH_VARIANT`, or `ssh` as the command's name). A server that refuses `env` gets protocol v0, which works; the SSH engine accepts the variables a service names (svc.md §7.2). Git's scp form (`host:1/repo`) has no port: give it in `~/.ssh/config` or with `-p` in `GIT_SSH_COMMAND`.
* **A consumer's lease is renewed only between deliveries:** a handler longer than the lease (10 s) loses it. The repack worker renews it every 3 s while it works.
* **A relayed handler's step can run twice** (a commit `conflict` runs `serve()`'s handler again with the same committed state and input), but git's process can't take its input twice or lose output. So the relayed git service keeps each channel's byte counts in the connection's state and works from the committed ones: input git already has is acked again, not written again, and output is sent again from the committed count (git.md §8.2; `packages/git/src/channel.ts`). The local server needed no counts, since `listen()`'s steps always commit.
* **What a handler keeps in memory for a connection must go when another holds it.** `serve()` used to drop a connection silently (a lost claim, a lost lease), leaving a git process running for nobody. `onRelease(conn)` now says so, and the relay kills `upload-pack` and ends `receive-pack`'s input there.
* **`idle_secs` and git's quiet stretches:** `upload-pack` counting and compressing objects for a large clone sends nothing for a while. The relay's timer doesn't fire while bytes wait on the handler (svc.md §2), but set `idle_secs` well above git's longest silence (600 in GIT.md's example).
* **OpenSSH offers a key before signing with it,** and stops at a refusal. So a handler that logged only refused signed logins logged none: it logs every refusal.
* **A relayed service's traffic grows the embedded store's file,** though not its data. Each connection's input and output are stored and cleared as they flow (keyspace.md §3.9), and redb keeps freed pages in its file for reuse. The git bench's relay grew the file by 21–23 MB for a 4.6 MB push and clone, where the helper grew it by 5.5 MB, with the same live data by a key tally (STATS §5.8). The file then stops growing: four relayed runs of an 89 MB repo grew it by 11, 12, 12 and 0.4 MB. `du` of the data directory measures the file, so size disk for the peak, not the data.
* **`du` of the store moves in steps,** as redb grows its file in regions. A bench that compares the store's size per operation reads zero for one push and tens of MB for the next; measure over several runs, or count the data itself.
* **A large push through a relayed SSH service is bound by the service's `window`:** each SSH channel's window is a tenth of it less 64 KiB, and every window adjust waits on a commit. At 1 MiB (98 KB channels) an 89 MB push runs at about 2.5 MB/s; at 16 MiB, about 6 MB/s (STATS §5.8). Give bulk services (git) 16 MiB; the unacked input lives in the store, not in memory. A handler that acks once per step leaves 32 KiB a step: loop on `ch.data` (svc.md §7.2, CLIENT.md).
* **A bench of the git commands needs the whole history:** CI's checkout is shallow by default, so the `files-bench` job fetches with `fetch-depth: 0`, and the bench skips this repository's history, with a message, when the checkout is shallow.

## 10. Keys at rest: FrodoKEM pitfalls

Device keys, device keyslots and service inboxes wrap to X-Wing and FrodoKEM-976 together (formats.md §7.6, spec/suites.md). FrodoKEM's keys and ciphertexts are about 16 KB each, which shapes these:

* **A device must sign in once before an admin can give it a keyslot.** Its FrodoKEM key is published at that sign-in (or at `enrollDevice`), and `addDevice` fails with `no_kem` until then. A device approved on another machine can send its key with its public key, and the approver publishes it (`putDeviceKem`), as the service worker's enrollment does.
* **A proxy in front of zen-serve must let `header/put` through at up to 8 MiB.** A put that adds device slots carries their extras, 15,792 B each, so a rotation of an fs with many devices sends several MB. nginx's default `client_max_body_size` (1 MiB) refuses it with 413.
* **The ACL and the fs header are each one stored value,** at most 100,000 B on FoundationDB (`fdb 2103: Value length exceeds limit` at commit, measured with FDB 7.3.79). The ACL fits about 12 devices with their certificates in it, so list the rest in the device registry (api.md §15.2): TD-ACL-VALUE. The header fits about 70 device slots, about 64 once signed: TD-HEADER-VALUE. The embedded backend has no such limit, so a test on it doesn't find this.
* **Inbox keys are 16,848 B,** 33,696 hex digits in the TOML. Use `inbox_file` (svc.md §2) with the binary key. A relative path is from the server's working directory, so under systemd give an absolute one.
* **An inbox costs the owning node a FrodoKEM encapsulation per connection** (milliseconds of CPU, run off the async workers), and a handler a decapsulation per connection it takes. A service accepting thousands of connections a second should measure this first (docs/STATS.md §5.9).

## 11. Trust roots: SLH-DSA pitfalls

ACL versions and signed fs headers carry a third, hash-based signature half, SLH-DSA-SHAKE-128s (formats.md §7.3, spec/suites.md). It is slow to make and large, which shapes these:

* **Only a user identity signs a trust root.** A device's signing identity has no SLH-DSA key (`SigningIdentity::device_from_seed`, or the half inside `DeviceSecret`), and signing `SIG_ACL` or `SIG_FS_HEADER` with it fails with a parameter error. Where an identity is expected (the ACL's members, a certificate's signer, a password account), the 1,986-byte device form is refused: decode with `PublicIdentity::decode_user`.
* **An admin's change takes about 1 s more in the browser** (0.6–0.8 s natively): an ACL update, a header edit, a rotation. Don't sign trust roots in a loop; batch the changes into one version.
* **A user identity's public key takes about 0.1 s to make,** in WASM and natively: the SLH-DSA key's tree is built the first time `public()` (or a trust-root signature) needs it, and kept with the identity. Keep one `SigningIdentity` per process rather than making it again from its seed per request.
* **Debug builds of anything that instantiates zen-core's SLH-DSA must optimize zen-core.** The crate's code is generic, so it compiles where zen-core uses it, at zen-core's level: unoptimized, one signature takes about a minute. The workspace sets `[profile.dev.package.zen-core] opt-level = 3`; a crate outside the workspace needs the same.
* **The SHAKE implementation's version matters in WASM.** keccak 0.2.2 made SLH-DSA (and FrodoKEM) about 2× slower in WASM than 0.2.4; Cargo.lock pins 0.2.4 or later. Measure after a lock update that touches `keccak` (docs/STATS.md §5.10).
* **`slh-dsa` is pinned exactly (0.2.0),** and its keygen from seeds is `slh_keygen_internal`, an API published for test vectors. A new release is checked against NIST's ACVP vectors and the committed `signatures.json` (which holds a deterministic trust-root signature) before the pin moves.
* **The ACL and a signed header each lose room:** a signed version is 7,856 B larger, and each member's identity 32 B. The ACL fits about 12 devices with their certificates, a signed header about 64 slots (§10).
