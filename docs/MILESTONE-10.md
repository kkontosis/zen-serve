# Milestone 10 plan: git over zen-serve (`git-remote-zen`, a local git server, a relayed git service), with post-quantum SSH

## Context

Milestone 9 is done (PR #83 merged, 54b9e27). DESIGN-3 §6 item 10 is next. The placeholder (docs/MILESTONE-10.md, kept below as "The placeholder") asks for `git clone zen://host/<fs>/<repo>` through a remote helper on the client, with the server blind:
* packs (with their `.idx`) stored as immutable files
* refs in a zen-db table
* **a push as one transaction:** the pack's file op, a compare-and-set of the refs, and an emit to `("git", repo, "pushes")` for CI workers
* fetch downloading only the packs it lacks; read and write rights from the fs grants

**Added by the user** (after milestone 9, "include all your proposals and go"):
1. **A local git server** (`zen-git serve`): a long-running process or user service on the laptop. It signs in through the vault as the device, decrypts locally, and serves git on localhost to stock `git`, IDEs and containers:
   * over SSH, through our own SSH engine (milestone 5.5), with the user's ordinary SSH keys
   * over smart HTTP, with a token the server hands out for git's credential helper, bound to 127.0.0.1 and checking `Host`
2. **The same server as a relayed handler** (milestone 5.5's model, as the mail server): teammates `git clone ssh://git@<host>/…` with stock git and nothing installed; the server stays a blind relay, and handlers take over from each other. Encryption ends at the handler machine, which the docs must say.
3. **Post-quantum SSH** (OpenSSH 10.6, October 2026, enabled the hybrid signature `ssh-mldsa44-ed25519`):
   * `ssh-mldsa44-ed25519` host keys and user keys in the SSH engine
   * `sntrup761x25519-sha512` key exchange, so OpenSSH 9.0–9.8 clients (Ubuntu 24.04: 9.6) get a post-quantum key exchange rather than `curve25519-sha256`
   * the classical leftovers documented: passkeys, OPAQUE (inside post-quantum TLS unless a classical proxy terminates it), mTLS client certificates, TLS server certificates
4. **A new milestone 12, zen-net:** a post-quantum private network between members' devices (a virtual LAN). Only its placeholder is written in this milestone (step 0).

**What is post-quantum already** (for the docs' summary): the X-Wing KEM for keys at rest, hybrid Ed25519 + ML-DSA-65 identities and the default sign-in, TLS `X25519MLKEM768`, and the SSH engine's `mlkem768x25519-sha256`.

## The placeholder (docs/MILESTONE-10.md as it was)

* **Moved earlier:** 7f/7g (packs over 175 MiB, streaming uploads), 7h (the helper signs in without a prompt). Already built: files plus rows in one commit (5c), emits (6a), the scheduler for repacking (6b).
* **Plan for the rest:** `packages/git` (a Node helper binary), the refs schema, a pack manifest for large repos, a gc/repack leader job, an optional localhost smart-HTTP bridge (`insteadOf`), a dumb-HTTP public mirror through M9's static push, tests with real `git` (clone, push, concurrent pushes, force).

## Progress and resuming

**Rhythm (as milestones 8 and 9):** one sub-step per PR. Before each one:
1. restart from main if the previous PR is merged
2. plan the sub-step in detail here, and commit the plan

On the user's "go": a `spec:` commit if needed, then code and docs. Log the step in both plan copies (this file and `docs/MILESTONE-10.md`, kept equal with `cp`). Push, confirm CI is green on both runs, and pursue every red to its root cause. Stop for compaction, and confirm with the user before implementation begins after one. Approval of a plan isn't a "go" unless the plan says so.

**Branch:** `claude/brave-knuth-gk03mm`. Push with retries (2, 4, 8, 16 s). Restart from main with `git fetch origin main && git merge --ff-only origin/main` when the branch holds only merged history.

**Constraints:**
* no model names in the repo; commit trailers as before
* `CARGO_INCREMENTAL=0`; never `pkill -f`; agents never push
* `ZEN_APPS_BUILT=1` for vitest; don't build zen-server while vitest runs; the debug zen-serve built with `--features test-utils`
* no data backward compatibility needed (the app isn't deployed)
* RAM is a first-class cost (OPS.md §6): the helper's and the local server's memory are measured
* delete only temp dirs this session made, after checking they aren't mounted

**Log:**
* **Step 0** (plan):
  * **On approval:**
    1. Restart from main by fast-forward (54b9e27).
    2. Bring milestone 9's last four log lines into `docs/MILESTONE-9.md`, at the end of its log (after item 5, "PR #83 then waits on review and merge.", just before `## Steps`), verbatim:
       > * Done: 2d60822 (STATS §7.6's CI table, TD-SW-THROUGHPUT's runner figures, the log) pushed.
       > * **CI green on both runs of 2d60822** (push 43700383145 and pull_request 43700388589), every job; PR #83 mergeable (clean). **Step 9.5 is done, and with it milestone 9;** PR #83 waits on review and merge. This line reaches `docs/MILESTONE-9.md` with the next step's restart from main.
       > * **PR #83 merged** (the user, 10:08 UTC). **Milestone 9 is done.** The PR's subscription ended with it, and the pending check-in was cancelled.
       > * **Next, on the user's word:** restart from main, bring these last lines into `docs/MILESTONE-9.md`, and plan the next milestone (DESIGN-3 §6 item 10, docs/MILESTONE-10.md).

       (indented as their neighbours, six spaces before `*`)
    3. Write `docs/MILESTONE-10.md` (this plan, replacing the placeholder, whose content is kept above).
    4. Write `docs/MILESTONE-12.md`, the zen-net placeholder (its text: "Step 0's placeholder for milestone 12" below).
    5. DESIGN-3 §6: item 10's scope (the helper, the local server, the relayed service, post-quantum SSH) and a new item 12 (zen-net, the link). README: "Milestone 10: in progress".
    6. Commit `docs: milestone 10 plan (git over zen-serve, post-quantum SSH) and the milestone 12 placeholder`, push, open the PR, and subscribe.
  * Then implement step 10.1 on the user's next "go".
  * **Approved** (the user). Restarted from main by fast-forward (54b9e27); milestone 9's last four lines are in `docs/MILESTONE-9.md`; this file copied to `docs/MILESTONE-10.md`; `docs/MILESTONE-12.md` written; DESIGN-3 §6 items 10 and 12 and the README updated.
  * Committed bc073c2 and pushed; PR #84 opened and subscribed. Next, on the user's "go": implement step 10.1 as "Step 10.1 in detail" says, starting by copying this file to `docs/MILESTONE-10.md` (this line included).
  * **CI green on both runs of bc073c2** (push 43706243558 and pull_request 43706256514); PR #84 mergeable (clean). A safety-net check-in is set for 11:45 UTC (trig_016RN9UQQTXVKYeA8C7af42H).
  * The 11:45 check-in found nothing new; check-ins stopped (the user hadn't written since the PR went up). The PR's subscription stays on.
* **Step 10.1** (post-quantum SSH):
  * **Go** (the user, after compacting). Started on PR #84's branch (or from main by fast-forward if #84 was merged), by copying this file to `docs/MILESTONE-10.md`; then item 1 (OpenSSH 10.6p1's sources read in the scratchpad), the `spec:`, `svc:` and `docs:` commits as "Step 10.1 in detail" says.
  * **Item 1, read from OpenSSH 10.6p1** (a8c72b8, cloned into the scratchpad):
    * **`sntrup761x25519-sha512`** (`kexsntrup761x25519.c`; `kex-names.c` gives both names the same KEM and SHA-512). Q_C = sntrup761 pk (1,158) ‖ X25519 (32), exactly 1,190 bytes or refused. Q_S = ciphertext (1,039) ‖ X25519 (32). K = string(SHA-512(kem secret (32) ‖ X25519 secret (32))), a 64-byte string. The X25519 secret goes through `kexc25519_shared_key_ext(…, raw=1)`, which refuses an all-zero result. H and the key derivation use SHA-512. OpenSSH 10.6's default kex list: mlkem768x25519, sntrup761x25519 (both names), then curve25519.
    * **`ssh-mldsa44-ed25519`** (`ssh-mldsa-eddsa.c`, after draft-ietf-lamps-pq-composite-sigs-18; the file names draft-miller-sshm-mldsa44-ed25519-composite-sigs-00):
      * public blob: string("ssh-mldsa44-ed25519") ‖ string(ML-DSA-44 pk (1,312) ‖ Ed25519 pk (32)), 1,344 bytes inside
      * private (`openssh-key-v1`): string(the 1,344-byte pk) ‖ string(ML-DSA seed ξ (32) ‖ Ed25519 seed (32)); the ML-DSA key is FIPS 204 KeyGen_internal(ξ) (libcrux)
      * signing: M′ = "CompositeAlgorithmSignatures2025" ‖ "COMPSIG-MLDSA44-Ed25519-SHA512" ‖ u8(0) ‖ (empty ctx) ‖ SHA-512(the data). ML-DSA-44 signs M′ with the FIPS 204 context "COMPSIG-MLDSA44-Ed25519-SHA512", **hedged** (32 random bytes, libcrux's `sign`); Ed25519 signs M′
      * signature blob: string("ssh-mldsa44-ed25519") ‖ string(ML-DSA sig (2,420) ‖ Ed25519 sig (64)); exactly that length, no trailing data; both halves must verify
      * the fingerprint is SHA-256 of the public blob, as every key's
      * rekeys: OpenSSH keeps the first exchange's host key (`initial_hostkey`) and renegotiates the algorithm from the same lists each time, so a server offering only the first algorithm on rekey is always accepted
    * **Crates:** `sntrup-kem` 0.1.0-rc.0's KATs (the IETF draft's two vectors), round-trip and size tests pass here; it builds for `wasm32-unknown-unknown` with getrandom 0.4's `wasm_js` (a 92 KB probe). Its `encapsulate` takes a rand 0.10 `CryptoRng`: a `rand_chacha::ChaCha20Rng` seeded from 32 `getrandom` bytes. `ml-dsa` 0.1.1's `sign_internal(Mp, rnd)` takes FIPS 204's external message pieces (`[0, |ctx|], ctx, M′`) and the 32 random bytes, so hedged signing needs no `rand_core` feature; verification is `verify_with_context(M′, ctx, sig)`.
    * Correction, in the code: ML-DSA's hedged signing is the public `ExpandedSigningKey::sign_randomized(M′, ctx, rng)` (the `rand_core` feature), not `sign_internal`; the rng for it and for sntrup761 is getrandom 0.4's `SysRng` (`sys_rng` feature, rand_core 0.10), so no ChaCha crate is added.
  * **`spec:` f04a9fe.** svc.md §7.2, suites.md's new "Post-quantum status", auth.md §8.7, TD-SVC-SSH-SCOPE and TD-SVC-SSH-PQ-CI. **A change from the plan:** `hk` is a top-level field of `engine_state`, not inside `kex`, since the connection keeps it after the key exchange (rekeys offer only it); a state lacking it after a negotiation, or naming a key the service doesn't hold, is refused.
  * **`svc:` 597072b.** kex.rs (sntrup761x25519 under both names, code 3; SHA-512 for K, H and the keys; host-key negotiation in `Chosen.hk`; `Kex::ALL` as the default order), keys.rs (`HostAlg`; `HostKey` of either kind, with `from_openssh`, `hybrid_from_seeds`, `generate` and `to_openssh`; hybrid `PublicKey`s verifying both halves), mod.rs (`Config::new(Vec<HostKey>, …)`, `host_keys`, `host_key(alg)`, `host_alg`; rekeys offer only the fixed algorithm; EXT_INFO's list), state.rs (`hk`, a 32- or 64-byte sid, the held bytes' slack 2,048 for a hybrid PK_OK), client.rs, zen-svc-wasm (`SshConfig` with a PEM or an array, kex aliases, `hostKeyLines`, `sshGenerateHostKey`), @zen/svc (`hostKey: string | string[]`). **Added beyond the plan:** `HostKey::to_openssh` and `sshGenerateHostKey`, so a hybrid host key can be made without OpenSSH 10.6 (and the TS tests have one); OpenSSH 9.6's and 10.6p1's `ssh-keygen -y` read our PEMs.
    * **Found by interop:** OpenSSH 10.6 lists `ssh-mldsa44-ed25519` *last* in its default `HostKeyAlgorithms`, so with both keys held a default client takes Ed25519, unless its `known_hosts` holds only the hybrid's line (it then moves that algorithm first) or it is told `HostKeyAlgorithms=ssh-mldsa44-ed25519`. Tested (`a_known_hybrid_line_is_preferred`, `both_host_keys_held`) and documented in CLIENT.md. And 9.6 knows sntrup761x25519 only by its `@openssh.com` name; the plain name is tested against 10.6p1.
    * **Verified here:** fmt; clippy `-D warnings` on zen-svc (default and `--all-features`), zen-svc-wasm (host and wasm32) and the workspace; `cargo test -p zen-svc` 3× green (unit 15, ssh 21, openssh 14 against 9.6, tls/openssl unchanged); openssh_pq 9/9 and openssh 14/14 against a local OpenSSH 10.6p1 build; `scripts/build-wasm.sh`; `npm run check`; `npx vitest run packages/svc apps/echo` 3× green (84 passed, the opt-in bench skipped).
    * **Negative controls**, each run once and restored, each failing its test: (1) the hybrid verified by its Ed25519 half only → `hybrid_needs_both_halves`; (2) sntrup's K with SHA-256 and (3) its H with SHA-256 → OpenSSH 9.6 refuses (`sntrup761_exec_with_each_cipher`); (4) a rekey offering both host-key algorithms → `rekeys_keep_the_host_key_algorithm`; (5) the restored ask refusing a hybrid key → `a_question_survives_a_restore`; (6) a restored `hk` the service doesn't hold accepted → `state_checks`.
  * **`test(svc):` adcd676**, the ignored `handshake_cost` measurement. **Costs** (STATS §5.5): the engine's key exchange is 0.2 to 1.4 ms in Rust and 2.5 to 8 ms per connection through the WASM in Node; the hybrid host key adds about 0.4 ms (Rust), sntrup761x25519 about 0.7 ms on the server (the client's key generation is the expensive part). `zen_svc_wasm_bg.wasm` is 1.36 MB, 503 KB gzipped (was 1.23 MB, 465 KB).
  * **`docs:`** SVC.md §3–§4, CLIENT.md's `ssh()` (the host keys, which OpenSSH takes which, the key exchanges by version), spec/OPS.md's OpenSSH note, STATS §4 and §5.5, this log. Next: push, CI green on both runs, then one `openssh-pq` dispatch run.
  * **CI on 597072b failed, for a reason outside this PR:** GitHub's `ubuntu-latest` had moved to Ubuntu 26.04 (Playwright's log: "Playwright does not support chromium on ubuntu26.04-x64"). The SSH tests all passed, against the runners' OpenSSH included. What failed, all on the new image:
    1. `rust` and `pure-rust`, both runs: `s_client_tls12_every_suite_and_group` (`crates/zen-svc/tests/openssl.rs`). The handshakes worked; the newer OpenSSL prints `Peer Temp Key` where 3.0 printed `Server Temp Key`. The test now accepts either. Negative control: a wrong expected group still fails it.
    2. `client` (pull_request run): Playwright 1.56.1 refuses to install Chromium's dependencies on 26.04.
    3. `client` (push run): the zen-mount vault test timed out at 60 s; it passed in the other run on the same image.

    The fix: every job is pinned to `ubuntu-24.04`, the image of every earlier green run, which the docs' runner versions also describe. `TD-CI-UBUNTU-2604` records the move to 26.04: a newer Playwright, the new OpenSSH and OpenSSL versions, and the mount test's timeout root-caused there. If the mount test times out on 24.04 too, it is this PR's to root-cause.
  * **CI on 0aabe09 (the pin):**
    * Green on both runs, every job: push 43732576357 and pull_request 43732582680.
    * Dispatch run 43732595233:
      * **`openssh-pq` passed**, the OpenSSH 10.6p1 tests on CI's runner.
      * **Its `client` job failed** in the kanban race test, "two concurrent moves of one card", with runs `[1, 3]` against `[1, 2]`. The code isn't this PR's, and it is the race's third failure (milestone 8 saw `[2, 3]`).
    * **The diagnostic narrows the cause:** one recorded re-run, but three runs. Every re-run inside `kv.ts`'s loop calls `retry`, so the extra run must be another transaction on that `Db` during the race, which `racing`'s instance patch counts. The proposed patch: count only the race's own transactions (an `AsyncLocalStorage` context), and list the others in `why` with their call site. It went to the PR as a comment and is not applied here. The failed job gets its one re-run once the dispatch's benches finish.
    * **On 26.04, a second zen-mount failure** (run 43732312501, on 2a5075b): `EACCES` unlinking a conflict file (`mount.test.ts:242`). It is added to `TD-CI-UBUNTU-2604`.
  * Pushed f40f48f, the log above.
  * **CI green on both runs of f40f48f**, every job: push 43733509068 and pull_request 43733515896. PR #84 is mergeable (clean). **Step 10.1 is done**, apart from the two items below.
  * **Left, once plan mode ends:**
    1. When dispatch run 43732595233's benches (`files-bench`, `devices-bench`) finish, re-run its failed `client` job once (`rerun_failed_jobs`). That is the one re-run the comment on PR #84 announced.
       * If it passes, log it.
       * If it fails again in the kanban race, that is a second failure on this PR's head. Tell the user, and ask whether to apply the proposed `racing` patch (an `AsyncLocalStorage` context; other transactions listed in `why`) here or in its own PR.
       * Read the benches' figures too, if they ran to the end: `files-bench` (STATS §7.6, CI's runner) and `devices-bench` (BLK.md §8's CI table). Note any that differ from the last ones by more than 1.5×, without new docs in this PR.
    2. Copy this file to `docs/MILESTONE-10.md` (`cp`), commit `docs: step 10.1 done (CI on f40f48f), the log`, push, and confirm CI green on both runs.
    3. Then PR #84 waits on review and merge, and step 10.2 (the git spike and spec/git.md) is planned in detail on the user's word.
  * Item 2 done: cce7379 pushed. **CI on cce7379 finished with no failed check** (16:28 UTC). This line reaches `docs/MILESTONE-10.md` with the next commit; copying it now would only start CI again. Item 1 (the kanban re-run, after dispatch run 43732595233's benches) is still open.
  * **The 16:44 check-in** (trig_01GZeDUAf2WWpq1hrtsdGW5j; its prompt named 2a5075b, since superseded by the pin): nothing new. CI is green on both runs of f40f48f and cce7379 has no failed check. Dispatch run 43732595233 was still running its benches (`files-bench`, `devices-bench`, about 90 minutes, started 15:56), so its `client` job can't be re-run yet. Plan mode was on, so no new check-in was set. **Next, once plan mode ends:**
    1. Re-check that run.
    2. Once it has finished, re-run its failed job once, and read the benches' figures.
    3. Set one check-in about an hour on, if the run is still going.
  * After plan mode, a check-in was set for 17:46 UTC (trig_01De6RNb2cnXDua8ZeHifPX5) for the kanban re-run.
  * **PR #84 merged** (17:21 UTC). **Step 10.1 is done.** The PR's subscription ended with it.
    * The kanban re-run no longer gates anything. The race stays open as the PR comment describes: its proposed `racing` patch goes in its own PR, or on the user's word.
    * Dispatch run 43732595233's benches may still finish. Their figures are read only if the user asks.
  * **Next, once plan mode ends:**
    1. Cancel the 17:46 check-in (`delete_trigger` trig_01De6RNb2cnXDua8ZeHifPX5); the merge leaves it nothing to do.
    2. On the user's word, restart from main:
       * `git fetch origin main`, then merge with `--ff-only` if the branch holds only merged history; otherwise restart the branch from `origin/main` (a force-with-lease push of merged history only).
       * Bring the log lines written since cce7379 into `docs/MILESTONE-10.md` (`cp`).
       * Plan step 10.2 in detail here: the git spike and `spec/git.md`.
  * **Go** (the user, after compacting): the 17:46 check-in was already cancelled. Restarted from main by fast-forward (ce0cdf3, PR #84's merge); this file copied to `docs/MILESTONE-10.md`, which brings in the lines since cce7379. Step 10.2 planned in detail below ("Step 10.2 in detail").
* **Step 10.2** (the git spike and spec/git.md):
  * Planned in detail (below), committed, a new PR opened. Next, on the user's "go": the spike (item 1), then the `spec:` commit and the log, as "Step 10.2 in detail" says.
  * Committed cd238cb and pushed; PR #85 opened and subscribed. **CI green on both runs of cd238cb** (push 43740993559 and pull_request 43741014251); PR #85 mergeable (clean). A safety-net check-in is set for 18:16 UTC (trig_01Xfk3o2VkSNh8MFecG726KL); plan mode was on, so it wasn't cancelled.
  * **On approval of this plan (it is the "go" for step 10.2):**
    1. Cancel the 18:16 check-in (CI is already green).
    2. Run the spike (item 1 of "Step 10.2 in detail"), logging each answer's commands and numbers here.
    3. Write the `spec:` commit (item 2), copy this file to `docs/MILESTONE-10.md`, push, and confirm CI green on both runs.
  * **Approved** (the user); the 18:16 check-in cancelled. **The spike** (the scratchpad's `git-spike/`, real git 2.43.0, Node 22; a directory per repo stood in for the fs, with `packs/<random id>.pack|.idx`, a `db.json` of refs and packs changed by compare-and-set under a lock, and a `pushes.log` for the emit):
    * **Item 1, the helper's model:** both prototypes of `git-remote-zen` were run through one feature matrix (`matrix.sh a|b sha1|sha256`, 25 checks, plus 4 on the hook for (b)):
      * **(b) a hidden local mirror behind `connect`: 29 of 29**, with sha1 and with sha256, with this machine's git config and with an empty one (as CI's), over protocol v2 and v0. clone (HEAD, tags, object format, `fsck --strict`), fetch, fast-forward push, non-fast-forward refused, `--force`, `--force-with-lease` (a stale lease refused), deleting a branch (seen by `fetch --prune`), `--atomic` with one non-fast-forward ref (nothing pushed), two concurrent pushes (exactly one wins; the loser's `pull --rebase` and push work), **`clone --depth 1` (shallow) and `clone --filter=blob:none` (5 blobs missing: partial)**, a push of known objects only (no pack), and a refusing hook (zen, the mirror's refs and its objects unchanged).
      * **(a) packs as files (`fetch`/`push`): 23 of 25.** Everything above but shallow and partial clones: git sends `option depth 1` and `option filter blob:none`, the helper answers `unsupported`, and **git silently fetches everything**. Force-with-lease works through `option cas`. Making them work would mean computing reachability on the client from whole packs, which is a fetch anyway.
      * **Protocol v2 over `connect`:** git gives a `connect` helper no `GIT_PROTOCOL` (its env was dumped), so `upload-pack` speaks v0 unless the helper starts it with `GIT_PROTOCOL=version=2`, which git's client then detects. Without it, `push.negotiate=true` (set in this machine's global config) fails with "--negotiate-only requires protocol v2" (a warning; the push goes on).
      * **Git sets `GIT_DIR` for the helper,** which overrides `git -C <mirror>`: every git command on the mirror runs with `GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE`, `GIT_OBJECT_DIRECTORY` and the like removed.
      * **The mirror is one per repo URL** (a hash of it), not per remote name: a clone and an `ls-remote` of the same URL under two names made two mirrors.
      * **The choice: (b).** It keeps every feature tested, it is the local server's core too (10.5), and its pushes go through `git receive-pack`, so git's own checks (fast-forward, atomic, leases) are real ones. Its costs are below.
    * **Item 3, numbers on this repo's full history** (585 commits, 5,326 objects, 4.78 MiB as one pack; the session's checkout is shallow, so a full `--bare` clone into the scratchpad):
      * **One push per commit** (585 pushes, topo order, model (a)'s cut): 585 packs, **24.7 MB, 5.2× the one pack** (no deltas across pushes), 109 ms per push here. Every 6th commit: 98 packs, 16.4 MB; every 58th: 11 packs, 7.6 MB.
      * **Clones** (plain `git clone --bare file://` of the one pack: 0.33 s, 4 MB):

        | packs | (a) | (b) | (a) disk | (b) disk: mirror + clone |
        |---|---|---|---|---|
        | 1 | 0.40 s | 0.51 s | 4 MB | 4 + 4 MB |
        | 11 | 0.78 s | 0.68 s | 8 MB | 8 + 4 MB |
        | 98 | 1.88 s | 1.03 s | 17 MB | 17 + 4 MB |
        | 585 | 7.30 s | 1.69 s | 30 MB | 28 + 3 MB |

        (a) grows with the pack count (an `index-pack --strict` per pack); (b) copies the packs into the mirror and `upload-pack` sends the clone one pack.
      * **Memory:** the largest process in every clone is the helper's Node (47 to 58 MB peak RSS, most of it Node's own baseline); git's processes stay below it (a plain clone's largest is 12.7 MB).
      * **The mirror repacks itself:** `git repack -a -d` in the 585-pack mirror took 1.08 s and left 4 MB; push and fetch kept working, since the mirror records which zen packs it has imported by their ids, not by its own files.
      * **Content-defined chunking on packs** (a gear CDC shaped like the fs defaults, 8 KiB min, ~32 KiB average, 88 KiB max): a full repack shares **5.5%** of its bytes with the 585 small packs it replaces, and **21%** with the full repack of the same repo 10 commits earlier (with or without `-f`). So CDC (the fs default) helps a little, and rewriting the whole history on each repack is the cost to avoid.
      * **A geometric repack** (`git repack --geometric=2 -d`) rolled the 585 small packs into one (3.6 MB) in 0.94 s. Later small packs then roll up with each other, and the large pack is rewritten only when the small ones add up to its size: the policy for 10.4.
    * **Item 2, cutting a pack:** `pack-objects --revs --stdout` of `main ^main~20` held exactly the 1,071 objects `rev-list --objects` lists. A `--thin` pack is refused by `index-pack --strict --stdin` ("pack has 38 unresolved deltas"). A pack cut against an older tip is valid and only larger. **`index-pack --strict` needs the objects the pack builds on in its repository** ("did not receive expected object" in an empty one), and **git 2.43 segfaults running it outside any repository**. So a reader imports packs in their push order, or indexes them without `--strict` and checks connectivity once at the end.
    * **Item 4, the `pre-receive` hook:** it ran with the new objects in the quarantine (`objects/tmp_objdir-incoming-…`), readable by `pack-objects`, with the push's `old new ref` lines on stdin (the mirror's refs, so they are the compare-and-set's old values). A refusing hook left no refs and no objects. **The window after the hook:** with the mirror's `refs/heads/main.lock` held, zen committed the push and git then reported `failed to update ref` to the client, though the push had happened; the next sync moved the mirror to zen's tip. A `reference-transaction` hook at `prepared` holds the ref locks, but it runs once per ref unless the push is `--atomic`, which would split one push into several zen commits. So the hook stays `pre-receive`, and the helper holds the mirror exclusively for the whole `receive-pack`, which leaves only a crash or a full disk in that window.
    * **Item 5, HTTP and SSH to a mirror:** `git http-backend` behind 40 lines of Node (CGI env, `Git-Protocol` passed through) served clone, fetch (protocol v2) and push; a wrong token got 401 and a foreign `Host` 421. Over SSH, git runs `ssh -o SendEnv=GIT_PROTOCOL -p <port> git@<host> "git-upload-pack '/repo.git'"`, so protocol v2 needs the server to accept an `env` request for `GIT_PROTOCOL`. The SSH engine has no `env` request handling yet, so stock git gets v0 there, which works; 10.5 adds `env` for `GIT_PROTOCOL` only.
    * **Also checked:** `git push -o ci.skip` is refused ("the receiving end does not support push options") and `git push --signed` too ("the receiving end does not support --signed push"); `--signed=if-asked` pushes unsigned. Both are listed in git.md §12 and TD-GIT-SCOPE.
  * **`spec:` 146a687:**
    * spec/git.md:
      * §1, the three ways in
      * §2, a repo: names, a tree per repo, packs under git's names, the object format
      * §3, the `git` database: `repos`, `refs` and `packs`, `authenticated` by default
      * §4, a push as one transaction
      * §5, a fetch as a sync of the mirror
      * §6, the mirror
      * §7, `git-remote-zen`
      * §8, the local server and the relayed service
      * §9, repack and gc
      * §10, rights
      * §11, what the server sees
      * §12, what isn't supported
    * Also: the index row, four glossary terms, the label `zen/v1/sig/git-ssh-key` (members sign their own SSH keys for the relayed service), and TD-GIT-SCOPE and TD-GIT-REF-POLICY.
    * **Changes from the plan:**
      * **Packs keep git's names** (`objects/pack/pack-<hash>.pack`), not random ids. Node names are sealed in node metadata (fs.md §1), so the server never sees them, and the plan's worry about a pack hash in the clear doesn't apply.
      * **Each repo has a tree of its own,** so pushes to different repos don't serialize on one tree's header (fs.md §7). The cost, in §11: the server can tell repos apart, though not their names.
      * **`packs.seq`** orders a repo's packs, so a sync imports them oldest first for `index-pack --strict`. Repacks roll up only the newest packs (geometric, factor 2), which keeps that order.
      * **A push conflicting only on the `repos` row is retried by the hook** (two pushes to different branches); one conflicting on a ref is refused.
      * **The mirror is per user, not per clone** (`$XDG_CACHE_HOME/zen-git/<fs>/<repo>.git`), so clones on one machine share it. It is locked exclusively for a sync and a `receive-pack`, shared for an `upload-pack`, and repacks itself past 16 packs.
    * `npm run check` passes.
  * **What this changes for the later steps:**
    * **10.3:** `git-remote-zen` is model (b), `connect` to a mirror, and the hook is §4's transaction. `fetch`/`push` over packs isn't built.
    * **10.4:** the repack is §9's geometric roll-up.
    * **10.5:** the SSH engine learns an `env` request for `GIT_PROTOCOL` only (svc.md §7.2), and the HTTP side is `git http-backend` behind the server (item 5's 40 lines).
    * **10.5 and 10.6 share 10.3's mirror code.**
  * Pushed 1f478a4 (the log). **CI's `pure-rust` failed, my mistake:** `registry_matches_code` (`crates/zen-core/tests/labels.rs`) requires spec/labels.md to list exactly `labels::ALL`, and the `spec:` commit added `zen/v1/sig/git-ssh-key` to the spec only (here I had run `npm run check`, not the Rust tests). **The fix:** `labels::SIG_GIT_SSH_KEY`, in `ALL` and `SIG_PURPOSES` (the relayed service signs with it in 10.6). `cargo test -p zen-core` (the registry test included) and clippy `-D warnings` pass.
  * **CI green on both runs of 8bc64b6** (push 43744991670 and pull_request 43744997370), every job. PR #85 is mergeable (clean). **Step 10.2 is done;** PR #85 waits on review and merge. The 18:54 check-in (trig_01Cgzj3Up7qdHVmLS5mpZeLy) is still set: plan mode was on, so it wasn't cancelled.
  * **Noted from CI's logs:** the runners' git is **2.56.1** (the spike ran 2.43.0). 10.3's tests with real git run against both.
* **Step 10.3** (`packages/git` and `git-remote-zen`):
  * Planned in detail below ("Step 10.3 in detail"), in plan mode, while PR #85 waits on merge.
  * **On approval of this plan (it is the "go" for step 10.3):**
    1. Wait for the user's merge of PR #85.
    2. Restart from main by fast-forward, and cancel the 18:54 check-in if it is still pending.
    3. Copy this file to `docs/MILESTONE-10.md` and commit `docs: step 10.3 plan`.
    4. Push, open the PR, and subscribe.
    5. Implement 10.3 as "Step 10.3 in detail" says.
  * **Approved** (the user). PR #85 merged (18:24 UTC); restarted from main by fast-forward (6d4f598); the 18:54 check-in cancelled. This file copied to `docs/MILESTONE-10.md`, the plan committed, a new PR opened. Then the implementation, as "Step 10.3 in detail" says.
  * Committed 6c860b8 and pushed; PR #86 opened and subscribed. **The user asked whether to compact: yes, before the implementation.** After compacting, confirm with the user ("go") before implementing; then start with the `spec:` commit (item 1 of "Step 10.3 in detail"), copying this file to `docs/MILESTONE-10.md` first.
  * **Go** (the user, after compacting). CI on 6c860b8 finished with no failed check (18:36 UTC).
  * **`spec:` af836a9** (local, not pushed yet). git.md:
    * §1: `zen://` over HTTPS, `zen+http://` over plain HTTP; the sign-in origin is the URL's origin; the vault in `$ZEN_GIT_VAULT` or `$XDG_CONFIG_HOME/zen-git/vault`; unlocking by a device keyslot (formats.md §6), with integrity attached first.
    * §6: the lock directory `<repo>.git.lock/` with a pid, taken over from a dead pid; `upload-pack` takes no lock.
    * §7: the hook signs in again and resumes the vault's session. It is refused without the helper's environment (so a push straight into the mirror is refused), and it cuts its pack inside the quarantine.
    * §10: `zen-git setup` grants the topic rights.
    * **Changed from the plan:** §4's transaction is zen-db's retrying `db.transaction`, not a manual one. Its re-run is §4.4's retry rule: it goes on while the refs keep their old values.
  * **Not yet committed** (the working tree):
    * In spec/git.md: §7 says the helper is installed as `git-remote-zen` and `git-remote-zen+http`, since git runs `git-remote-<scheme>`. Amend it into the `spec:` commit.
    * **Fix still needed:** §6's mirror path gained the host (`zen-git/<host>/<fs>/<repo>.git`, so two servers' fs 1 don't collide). The code has it, but spec/git.md still has the old path. Write it into §6 and amend the `spec:` commit too.
  * **`packages/git`**, written (uncommitted):
    * `src/url.ts`
    * `signin.ts`: the vault, integrity, unlock by the device slot, and the `git` database (schema 1: `repos`, `refs` and `packs`, with private `by_repo` indexes)
    * `store.ts`: `readState`, `downloadPack`, and `push`, which uploads with sessions, then runs one transaction with the compare-and-set, the files, the rows and the emit. It reuses a live pack of the same hash.
    * `mirror.ts`: `cleanEnv`, `initMirror` (its config and the guarded hook script; recreated when the format or zen's tree differs), `syncMirror` (packs in `seq` order, `index-pack --strict`, the hash checked, the refs, HEAD, a local repack past 16 packs), the pid lock, and `settlePushed`
    * `hook.ts`: the pack cut in the quarantine, the push, and `forbidden` reported as `push refused`
    * `helper.ts`: `capabilities`, `option` and `connect`, with v2 unless `protocol.version` is 0 or 1
    * `setup.ts`
    * `cli.ts` (`login`, `setup`, `head`, `hook`), `main.ts` (initWasm, `zen: …` errors) and `git-remote-zen.ts`
    * Also: `scripts/build-zen-git.mjs` (two entries and a shared chunk), the root workspaces and `check`, `vitest-setup.ts`, and vitest.config's comment.
  * **Tests** (`packages/git/test/git.test.ts`), 14, all passing here with git 2.43:
    * round trips: create, clone, tags, HEAD, fsck; fetch; a push of known objects only (no pack); delete and `--prune`
    * non-fast-forward refused, `--force`, `--force-with-lease` (a stale lease refused), `--atomic`
    * two concurrent pushes to one branch (exactly one wins; the loser rebases), and to different branches (both land)
    * `--depth 1`, `--filter=blob:none`, sha256
    * an interrupted push: refs, packs, `next_seq` and the mirror unchanged; the upload sessions listed; the next push works
    * the consumer: two events with §4's body
    * carol (fs read only): clones; her push is refused (`push refused: forbidden: no write right`) with nothing changed
    * no vault: a clear error
    * a push straight into the mirror is refused
    * memory
  * **Found while testing:**
    * `zen+http` needs the bin name `git-remote-zen+http`.
    * The wasm must be initialized before `zw` is used (`main.ts`).
    * A read-only member can't create the `git` database: a writer's first push does.
    * Concurrent checkpoints of one device from several processes are handled by integrity (`version_mismatch` adopts the other's head).
  * **Negative controls,** each run once and restored (the sources diffed clean), each failing its test:
    1. no compare-and-set: the one-branch race (both won)
    2. packs imported in reverse `seq`: fresh clones of multi-pack repos (the race test's and carol's)
    3. the hook exits 0 on a refusal: carol's push succeeds
    4. no emit: the consumer times out
  * **Costs** (STATS):
    * **This repo's full history** (584 commits, 5,322 objects, a 3.5 MB pack), two runs: push 1.7–1.8 s, the hook 1.0 s of it; clone 1.0–1.2 s, against 0.33 s for a plain `git clone --bare file://`. Peak RSS: the push's helper 93–100 MB, the hook 115 MB, the clone's helper 121 MB.
    * **The synthetic 300-commit test:** push 0.78 s (the hook 0.37 s), clone 0.5 s, each process about 95 MB.
    * Node with the client's wasm is about 90 MB of that. The hook's second sign-in resumes the vault's session.
  * Plan mode came on mid-step (a worker restart) and was left with the log above. Then:
    * **`spec:` c4a41e3:** af836a9 amended with §7's two helper names and §6's mirror path with the host.
    * **`git:` a0fdffc:** packages/git, the tests, the build script and the workspace entries. `npm run check` passes; `npx vitest run packages/git` 3× green (14 of 14 each time).
  * **`docs:`:**
    * docs/GIT.md, begun: setting up (keyslots, `zen-git setup`, `login`), using it, the mirror, costs, what isn't supported, troubleshooting
    * spec/OPS.md: §1.3's `git` row and a new §9, git pitfalls
    * STATS §5.8: the costs above
    * README: the package's row
    * this log
  * Next: push, and confirm CI is green on both runs (git 2.56.1 there).
  * Pushed 85a6180 (`docs:`).
    * **CI green on both runs of 85a6180,** every job: push 43757240535 and pull_request 43757244816.
    * The pull_request run's `client` job ran on git 2.56.1: 76 test files passed and 8 skipped (the opt-in benches), 712 tests.
    * PR #86 is mergeable (clean).
    * **Step 10.3 is done;** PR #86 waits on review and merge.
    * This line reaches `docs/MILESTONE-10.md` with the next step's restart from main; plan mode was on when CI finished.
  * **Next, on the user's word:**
    1. Restart from main once PR #86 is merged, bringing this line into the docs copy.
    2. Plan step 10.4 in detail here: the repack leader job, its gc, and the dumb-HTTP public mirror.
  * **PR #86 merged** (the user, 21:39 UTC). **Step 10.3 is done.** The PR's subscription ended with it. The user asked whether to compact: yes.
  * **After compacting, on the user's "go":**
    1. Restart from main by fast-forward.
    2. Copy this file to `docs/MILESTONE-10.md`, which brings in the lines since 85a6180.
    3. Plan step 10.4 in detail here (in plan mode), commit the plan, open a new PR, and subscribe.
* **Step 10.4** (repack, gc and the public mirror):
  * **Go** (the user, after compacting). Restarted from main by fast-forward (9aa22ef, PR #86's merge); this file copied to `docs/MILESTONE-10.md`, which brings in the lines since 85a6180. Step 10.4 planned in detail below ("Step 10.4 in detail"), in plan mode.
  * **On approval of this plan:**
    1. Copy this file to `docs/MILESTONE-10.md` and commit `docs: step 10.4 plan`.
    2. Push, open the PR, and subscribe.
    3. Stop there: implementation starts on the user's next "go".
  * **Approved** (the user). This file copied to `docs/MILESTONE-10.md`; the plan committed, pushed, a new PR opened and subscribed. Next, on the user's "go": the `spec:` commit (item 1 of "Step 10.4 in detail"), then the code, the tests and the docs.
  * Committed fec5631 and pushed. PR #87 is open and subscribed.
    * **CI green on both runs of fec5631:** push 43765972554 and pull_request 43765994079.
    * PR #87 is mergeable (clean).
    * A safety-net check-in is set for 22:42 UTC (trig_01UvokdwekTzLSkSP32Z7Puf). Plan mode was on when CI finished, so it hasn't been cancelled.
  * **Once plan mode ends:**
    1. Cancel the 22:42 check-in, since CI is already green.
    2. On the user's "go", start with the `spec:` commit, copying this file to `docs/MILESTONE-10.md` first.
  * The 22:42 check-in was cancelled.
  * **PR #87 merged** (the user, 22:03 UTC). It held only the plan, so step 10.4's implementation needs a new PR. The PR's subscription ended with the merge.
  * **On the user's "go":**
    1. Restart from main by fast-forward.
    2. Copy this file to `docs/MILESTONE-10.md`.
    3. Write the `spec:` commit.
    4. Push, open a new PR, and subscribe.
    5. Then the code, the tests and the docs, as "Step 10.4 in detail" says.
  * **Go** (the user, after compacting). Restarted from main by fast-forward (e022f1c, PR #87's merge); this file copied to `docs/MILESTONE-10.md`.
  * **`spec:` 9aa3a73** (git.md §3–§5, §9–§13, TD-GIT-SCOPE): one repack topic per fs, the geometric roll-up from the rolled-up packs alone, a push skipping known packs, a covered roll-up, `PackGone`, the scheduler's grant, §13's public mirror. Pushed; **PR #88** opened and subscribed.
  * **`git:` fdad63e:** `zen-git worker`, `repack` and `publish`, `gitcmd.ts`, `publish.ts`, `worker.ts`; schema 1's `packs.of` and index `live`; the test world shared (`test/world.ts`); `repack.test.ts` (10 tests). **Found by the tests:** a purged node reads as an empty stream, not an error (the download now checks its byte count); `git repack` writes the dumb-HTTP files itself unless `-n` (so negative control 5 first passed; `publish` now passes `-n`).
  * **The bench found a stall** (2,000 pushes in a row, a worker beside them): in about half the runs the live packs grew to 1,600–1,984, then one repack took 50–98 s. Traced over several runs (the consumer's lease, `next` and ack calls; each handler's start; the group's cursor; the topic's order):
    1. The server was fine: `next` returns the first event after the cursor, and the cursor moves one event at a time.
    2. The repack handler started again and again without finishing: zen-db's consumer reruns a handler that throws `conflict`, without reporting it.
    3. The conflict: every writer of an authenticated database conflicts with every other on its NsRoot (zendb.md §14.5), and commits with tree operations serialize at the tree's header (fs.md §7). The repack's commit read each rolled-up row with a `get` of its own, so once behind by hundreds of packs it never landed between pushes.
    * **Fixed** (`spec:` 28ea8d4 and 4fe1607, `git:` 497f387 and c75b8a9): a repack is short commits, each retried alone: the files with a `pending` row and its gc; one range read that makes the new pack live; the old rows marked replaced 16 per commit, each with its gc. The gc deletes 16 per commit. The worker also renews its lease every 3 s while it works (the client renews only between deliveries), and logs handler errors and retries under `ZEN_GIT_DEBUG` (8c632a8).
    * **After the fix, four runs kept up:** at most 23–44 live packs, 129–131 repacks, the longest 1.0–2.8 s, the worker 188–230 MiB. STATS §5.8 has the figures.
  * **Negative controls,** each run once and restored (the sources diffed clean), each failing its test: (1) the live check removed: the two-repacks test (rewritten so the two runs differ, after the first fix made it pass through the files' commit); (2) the roll-up cover skipped: the cover test downloads them; (3) the `PackGone` retry removed: the stale sync; (4) no `repack` emit: the worker test times out; (5) `publish` without `update-server-info`: the dumb clone fails.
  * **CI:** the `client` job of 497f387 failed in `apps/echo/e2e/echo.spec.ts`: a port that `freePort()` picked was taken before the server bound it (two Playwright workers). Not this PR's code; one re-run passed; a proposed harness patch is in a PR comment, for its own PR. CI on c75b8a9 and 4fe1607 finished with no failed check.
  * **`docs:` 3438c75:** STATS §5.8's repack bench, GIT.md's worker costs and troubleshooting, this log.
  * **Verified here:** `npm run check`; `npx vitest run packages/git` 3× green (24 of 24 each, git 2.43); `packages/db` once (222 passed, 7 skipped); the bench as above. Next: CI green on both runs of the next head; then PR #88 waits on review and merge, and step 10.5 (`zen-git serve`) is planned on the user's word.
  * Committed faf0482 (this verification) and pushed. CI on 3438c75 finished with no failed check; CI on faf0482 was still running when plan mode came on (a worker restart). The working tree is clean.
  * **Once plan mode ends:**
    1. Confirm CI on faf0482 is green on both runs (push and pull_request). On a red, root-cause it as the PR's rules say.
    2. Then copy this file to `docs/MILESTONE-10.md` with the next commit, not on its own: copying now would only start CI again.
    3. PR #88 then waits on review and merge. Step 10.5 (`zen-git serve`) is planned in detail on the user's word.
    4. A safety-net check-in about 50 minutes after the last activity, if CI is green and nothing else is pending.
  * **CI green on both runs of faf0482** (push 43780431988 and pull_request 43780437696), every job; PR #88 mergeable (clean). **Step 10.4 is done;** PR #88 waits on review and merge. This line reaches `docs/MILESTONE-10.md` with the next step's restart from main.
  * **Once plan mode ends:** update PR #88's description, which still says only the `spec:` commit is in (the summary: the worker, repack, publish; the stall and its fix; the bench; the tests and controls; the CI note). No check-in: CI is green and nothing waits on CI.
  * **Next, on the user's word:** restart from main once PR #88 is merged, bringing these lines into the docs copy, and plan step 10.5 (`zen-git serve`) in detail.
  * PR #88's description updated (the whole step). **PR #88 merged** (the user, 2026-11-28 21:15 UTC). **Step 10.4 is done.** The PR's subscription ended with the merge; no check-in is pending. The user asked whether to compact: yes.
  * **After compacting, on the user's "go":**
    1. Restart from main by fast-forward (`git fetch origin main && git merge --ff-only origin/main`).
    2. Copy this file to `docs/MILESTONE-10.md`, which brings in the lines since faf0482.
    3. Plan step 10.5 (`zen-git serve`: SSH and smart HTTP on localhost over the mirror core) in detail here, in plan mode; commit the plan, open a new PR, and subscribe.
    4. Stop there: 10.5's implementation starts on the user's next "go".
* **Step 10.5** (`zen-git serve`, the local server):
  * **Go** (the user, after compacting). Restarted from main by fast-forward (d7b13ff, PR #88's merge); this file copied to `docs/MILESTONE-10.md`, which brings in the lines since faf0482. Step 10.5 planned in detail below ("Step 10.5 in detail"), in plan mode.
  * **On approval of this plan:**
    1. Copy this file to `docs/MILESTONE-10.md` and commit `docs: step 10.5 plan`.
    2. Push, open the PR, and subscribe.
    3. Stop there: implementation starts on the user's next "go".
  * **Approved** (the user). This file copied to `docs/MILESTONE-10.md`; the plan committed, pushed, a new PR opened and subscribed. Next, on the user's "go": the `spec:` commit (item 1 of "Step 10.5 in detail"), then the engine, the server, the tests and the docs.
  * Committed 3150e5c and pushed. PR #89 is open and subscribed.
    * **CI green on both runs of 3150e5c:** push 46191598123 and pull_request 46191618926.
    * PR #89 is mergeable (clean).
    * A safety-net check-in is set for 22:17 UTC (trig_01RP7xUX7nxriyHjsjMnS1yJ).
    * This line reaches `docs/MILESTONE-10.md` with the next commit.
  * The 22:17 check-in found nothing new (same head, mergeable, no comments). Check-ins have stopped, since the user hasn't written since the PR went up; the PR's subscription stays on.
  * **Next, on the user's "go":**
    1. Copy this file to `docs/MILESTONE-10.md`.
    2. Write the `spec:` commit (item 1 of "Step 10.5 in detail").
    3. Then the engine, the server, the tests and the docs.
  * **Go** (the user, after compacting). This file copied to `docs/MILESTONE-10.md`.
  * **`spec:` 9b5da4c.**
    * svc.md §7.2: the `env` request, for named variables only.
    * svc.md §7.3: a layer on a local socket.
    * git.md §1, §6, §8.1, §11 and §12, and TD-GIT-SCOPE.
    * **Changes from the plan:**
      * **§7.3, not §7.4:** svc.md had no §7.3.
      * **The input window is 16 MiB, not 4 MiB.** An SSH channel's window is then `ssh()`'s default, (window − 64 KiB) / 10, about 1.6 MiB. So ten channels and a key exchange fit the input, as §7.2 asks, where an 8 MiB channel window wouldn't.
      * **The server shares the helper's mirrors** (`$XDG_CACHE_HOME/zen-git/<host>/<fs>/<repo>.git`) rather than keeping its own. The lock serializes them, a clone through either reuses the other's packs, and `GIT_PROJECT_ROOT` is the host's directory.
  * **`svc:` 792fba8 and ab6fc33.**
    * The engine: `Options.env`, `Event::Env`, an `env` arm in `on_request`, and the test client's `msg::env`.
    * The wasm binding: the `env` option and the `env` event.
    * `@zen/svc`: `SshLayerOptions.env`, the `env` event (its value as UTF-8), and `SshStep.wakeOn`, which `ssh()` lacked.
    * `local.ts`'s `listen()`, with `onClose`, `unlisten()`, `wake()` and `close()`. The input is paused past `window`, and a step waits for `drain` past `out_window`.
    * **Added beyond the plan:**
      * **`SshStep.wakeOn`:** without it, nothing could wake an SSH handler. It works under `serve()` too, which 10.6 needs.
      * **`onClose`:** a handler learns when a connection ends, so the git server can kill its children.
      * **`unlisten()`:** SIGTERM stops accepting while pushes finish.
  * **`git:` 4c9ba9a.**
    * `mirror.ts`: `serviceEnv`, `repoUrl`, `zenGitPath` and `PROTOCOL`, shared with the helper.
    * `sessions.ts`: one sign-in per fs, closed when idle, reopened once.
    * `serve-ssh.ts`: `gitSsh`, `GitChannel`, `parseCommand` and `parsePath`.
    * `serve-http.ts`: the `Host` check, the token check, the path rule, the lock flow, and the CGI.
    * `serve.ts`: the host keys, `serve()`, `newToken`, and the 30 s grace for pushes.
    * `cli.ts`: `serve` and `token`.
    * The build aliases `@zen/svc` and leaves `@zen/svc-wasm` external.
  * **Tests:**
    * Rust: `env_requests` (`tests/ssh.rs`) and `set_env_reaches_the_application` (`tests/openssh.rs`, OpenSSH 9.6 with `SetEnv`).
    * `packages/svc/test/local.test.ts`, 3 tests: a raw echo with half-close; ssh() with OpenSSH exec, `env`, a refused key and a 50 MiB `cat` checked by SHA-256 (33 MiB/s); `wake` and `close`.
    * `packages/git/test/serve.test.ts`, 9 tests, all passing on their first run with git 2.43:
      * SSH: create (sha1), clone, fetch, git-remote-zen both ways, tags, fsck
      * protocol v2 and the scp form
      * a refused key, then the same key added at runtime
      * a shell, another command, `..`, an unknown fs and a missing repo refused
      * an SSH push racing a helper push: exactly one wins
      * HTTP: a token through `credential.helper store`, clone, push and fetch, v2, a new repo as sha1
      * 401, 421 and `--allow-host`, and 404 for a bad path
      * a server running as carol refuses her push
      * memory
  * **The cost check (this repo's history, 612 commits, a 4.1 MB pack, two runs):**
    * SSH clone 0.56–0.57 s against HTTP's 0.36–0.46 s: **1.2–1.6×, under the plan's 2×**, so the SSH layer keeps restoring the engine per step.
    * SSH push 1.5–1.6 s.
    * The server idles at 77 MB and peaks at 124–130 MB.
    * STATS §5.8 has the table.
  * **Negative controls,** each run once and restored (the sources compared clean), each failing its test:
    1. the `Host` check removed: the 421 test
    2. any token accepted: the 401 test
    3. no sync before `upload-pack`: the SSH fetch of a helper push
    4. `GIT_PROTOCOL` not passed: the v2 test
    5. every key accepted: the refused-key test
    6. the engine accepting an unnamed `env`: `env_requests`
  * **Verified here:**
    * fmt; clippy `-D warnings` on zen-svc (default and `--all-features`) and zen-svc-wasm (host, `--all-features`, wasm32)
    * `cargo test -p zen-svc` 3× green
    * `scripts/build-wasm.sh`; `npm run check`
    * `npx vitest run packages/svc packages/git apps/echo` 3× green (120 passed, 4 skipped each time)
  * **`docs:`:**
    * GIT.md's new §6, the local server: its files, keys, `~/.ssh/config`, tokens, the `Host` check, containers, new repos, rights, trust, and the systemd and launchd units. §7–§9 renumbered, with costs and troubleshooting.
    * CLIENT.md: `env`, `wakeOn` and `listen()`. SVC.md: the same two, in short.
    * STATS §5.8, the local server. OPS §9: `REMOTE_USER` and `HTTP_CONTENT_ENCODING`, `SendEnv` and the scp form's port.
    * The README rows, and this log.
    * The checkout here was unshallowed (`git fetch --unshallow`) for the bench.
  * Next: push, and confirm CI green on both runs (git 2.56.1 and OpenSSH 9.6 there).
  * Pushed 4c9ba9a, then 742c46b (`docs:`). PR #89's description updated for the whole step.
    * **CI green on both runs of 4c9ba9a** (push 46198463627, pull_request 46198467589).
    * **CI green on both runs of 742c46b** (push 46198659366, pull_request 46198662958).
    * Both ran every job, with git 2.56.1 and OpenSSH 9.6.
    * **Step 10.5 is done;** PR #89 waits on review and merge.
    * Plan mode came on as CI finished (a worker restart), so this line reaches `docs/MILESTONE-10.md` with the next step's restart from main.
  * A safety-net check-in was set for 23:57 UTC (trig_01AYQzngvWr2sewKySSH54xj). It found nothing new: the same head 742c46b, mergeable (clean), no reviews or comments. Plan mode was on, so no further check-in was set. Set one about 4 h on once plan mode ends, if the PR is still open.
  * The second check-in (14:52 UTC, trig_01WayoSfuP2fXeRBvcBVYYTv) also found nothing new: the same head 742c46b, mergeable (clean), no reviews or comments. Plan mode was on again. **Once it ends:** set the third and last check-in about 4 h on. If that one finds nothing new too, stop and tell the user once.
  * The third look (2026-12-05, after plan mode ended) found nothing new either: PR #89 is open, its head is still 742c46b, it is mergeable (clean), and it has no reviews or comments. That is three in a row, so check-ins have stopped, and none is pending. The PR's subscription stays on.
  * **Next, on the user's word:**
    1. Restart from main once PR #89 is merged, bringing these lines into the docs copy.
    2. Plan step 10.6 (the relayed git service) in detail. It reuses `gitSsh` under `serve()`; its per-connection state must survive takeovers, which the local server's in-memory map doesn't need.
    3. Then commit the plan, open a new PR, and subscribe.
  * **PR #89 merged** (the user, 2026-12-05 15:30 UTC, 5f6e13e). **Step 10.5 is done.** The PR's subscription ended with the merge.
* **Step 10.6** (the relayed git service):
  * **Go** (the user). Planned in detail below ("Step 10.6 in detail"), in plan mode.
  * **On approval of this plan:**
    1. Restart from main by fast-forward (5f6e13e).
    2. Copy this file to `docs/MILESTONE-10.md`, which brings in the lines since 742c46b.
    3. Commit `docs: step 10.6 plan`, push, open the PR, and subscribe.
    4. Stop there: implementation starts on the user's next "go".
  * **Approved** (the user). Restarted from main by fast-forward (5f6e13e). This file copied to `docs/MILESTONE-10.md`, which brings in the lines since 742c46b. The plan committed, pushed, a new PR opened and subscribed. Next, on the user's "go": the `spec:` commit (item 1 of "Step 10.6 in detail"), then the code, the tests and the docs.
  * Committed 20c08a4 (`docs: step 10.6 plan`), pushed; PR #90 opened and subscribed.
    * **CI green on both runs of 20c08a4** (push 47537026799, pull_request 47537046342). Mergeable (clean).
    * A safety-net check-in (16:26 UTC, trig_01FJSacpjYartCju6RawrZk9) found nothing new. Check-ins stopped; the PR's subscription stays on.
  * **The session moved to a new container** (2026-12-17). The branch is intact at 20c08a4. Lost with the old one: this plan file (recreated from `docs/MILESTONE-10.md` with these lines) and the scratchpad's OpenSSH 10.6p1 build (rebuilt with `scripts/build-openssh.sh` before the opt-in test).
  * **Go** (the user, after a compaction). Plan mode came on with it, so implementation waits for this plan's approval.
  * **Approved** (the user, 2026-12-18). Implementation started.
  * **On approval:** copy this file to `docs/MILESTONE-10.md`, then the `spec:` commit, the `git:` code, the tests (rebuild OpenSSH 10.6p1 into the scratchpad for the opt-in test), the negative controls and the `docs:` commit; push and confirm CI green on both runs.
  * **The container was new:** no `node_modules`, no wasm32 target, no `wasm-bindgen-cli`, no OpenSSH client, no debug zen-server. Set up as CI does: `npm ci`, `rustup target add wasm32-unknown-unknown`, `cargo install wasm-bindgen-cli --version 0.2.129`, `apt-get install openssh-client` (9.6p1), the server with `--features test-utils`, and OpenSSH 10.6p1 into the scratchpad (`scripts/build-openssh.sh`).
  * **`spec:` commit 4832d90** (git.md §3, §4, §6, §8.2, §10–§12; TD-GIT-SCOPE). Beyond the plan: §11 says the host keys are in the fs, readable by every member with fs `read`, so such a reader with the server's operator could pose as the service; §4's event body gains `6?: member`; TD-GIT-SCOPE says what surviving a takeover mid-command would take.
  * **The code** (the `svc:` and `git:` commits):
    * **`serve()` gains `onRelease(conn)`** (packages/svc/src/serve.ts), called once per claim when a connection is no longer held: ended, released, lost with the lease, or `stop()`. **A change from the plan:** it planned a sweep of conns seen against held ones, reported through `onError`; but `serve()` drops a lost claim (`claim_lost`, `conn_closed`) without reporting it, so a sweep couldn't see it. The hook is what `listen()`'s `onClose` is.
    * **zen-wasm's `label()` knows `SIG_GIT_SSH_KEY`:** `SigningIdentity.sign` refuses a purpose outside `SIG_PURPOSES`, which has it since 10.2, but the JS side had no way to name it.
    * **`channel.ts`:** `GitChannel`, `parseCommand` and `parsePath` moved out of `serve-ssh.ts`. Its progress is two byte counts and a `done` flag, from the committed state under `serve()` or its own under `listen()`: one code path. Output is kept from the committed `out` until a later step's committed count passes it. `attach(child)` joins a process (the unit test uses `cat`). A refusal is a message in the output stream, so it is sent again by an attempt that runs again.
    * **`keys.ts`** (`keyMessage`, `keyRecord`, `checkKey`, `rightsOf`, `hostKeys`), **`relay-ssh.ts`** (`gitRelay`: logins, `env`, `exec`, orphans, `onRelease`; the state is JSON: `{v, m, ch: {id: {p, s, r, run, done, in, out}}}`), **`relay.ts`** (`runRelay`), the CLI's `relay` and `key add|import|list|remove`, `setup` granting `consume` on `("svc", "git")` to writers, and `ZEN_GIT_MEMBER` through `serviceEnv` (which drops a stray one from the caller's environment), the hook and the event's field 6.
    * The relay logs each command (`<member>: upload-pack 1/r1`) and each refused login, and prints the host keys' lines at start for `known_hosts`. **A fix from the first run:** it logged refusals of signed logins only, but OpenSSH stops at the refused offer of a key, so it logged none.
  * **Tests:** the local server's 9 (`serve.test.ts`) still pass on the moved `GitChannel`. `channel.test.ts` (3: 600 KB through `cat` with every third attempt not committed; a successor's refusal; a refusal sent again). `relay.test.ts` (11, OpenSSH 9.6 and the 10.6p1 hybrid user key with `ZEN_TEST_SSH`): passed on the second run. Both takeover tests cut their command (exit 128 with the message) in each run so far, and the retries landed. `apps/echo/test/wake.test.ts`'s successor test checks `onRelease` once at `stop()`.
  * **Negative controls,** each run once on the whole file and restored (`git diff` clean of them after), each failing its test:
    1. the key's signature not checked: eve's row (naming bob, signed by alice) logged in
    2. rights not checked: carol's push went through
    3. no input skip on a re-run: `cat` got bytes twice
    4. no orphan refusal: both takeover tests hung to their 180 s timeout
    5. the ACL's head not read at each login: the removed member logged in. **The first try of this control passed its test**: it read `acl.pinned()` instead of `head()`, but the session refreshes its pin itself between logins, so it wasn't a stale ACL. Redone with the ACL fixed at the first login, it failed its test.
    6. no field 6: the event test
  * **Found re-reading the handler:** `serve()` can release a connection while one of its steps still runs (the lease lost mid-step). That step could start a git process after `onRelease`, which nobody would close. The relay now remembers a release during a step and closes what that step started once it ends. Found before the 3× runs, which were restarted with it.
  * **Checks:** `cargo fmt --check`; clippy `-D warnings` on zen-wasm; `scripts/build-wasm.sh`; `npm run check`.
  * **`npx vitest run packages/git packages/svc apps/echo` 3×** (git 2.43, OpenSSH 9.6p1, and 10.6p1 for the opt-in test): 134 passed, 4 skipped in each. **Runs 1 and 2 failed one assertion of mine** in the wake test (raw and TLS): it expected `onRelease` once at `stop()`, but h1 also holds earlier tests' connections not yet reaped (3 there). Corrected to one call per connection held, none twice; run 3 and two more runs of that file passed.
  * **Numbers** (STATS §5.8): a handler idles at 93–100 MB and peaks at 142–172 MB serving a 6 MB clone, which takes 2.2–2.9 s against 0.69–0.85 s through `git-remote-zen` (a debug server; every SSH step a transaction). The cut clone and the cut push ended with exit 128 and the message in all four runs that had them.
  * **Not done, as planned:** the opt-in 10.6p1 test is not added to CI's `openssh-pq` job, which runs only Rust tests; it would need Node, the wasm builds and the bundles there. It passed here in every run.
  * **Docs:** GIT.md §7 "The relayed service" (the service's config, handlers, keys, using it, the trust model), §1.1's grant, §8 costs, §9 not supported, §10 troubleshooting (renumbered); CLIENT.md (`onRelease`); STATS §5.8; spec/OPS.md §9 (steps run twice, `onRelease`, `idle_secs`, logging refused offers); README.
  * Committed 610ce57 (`svc:`), 432041e (`git:`), afe72a8 (`docs:`), after 4832d90 (`spec:`); pushed. PR #90's description updated for the whole step.
    * **CI green on both runs of afe72a8** (push 50402812833, pull_request 50402818269): 10 jobs passed, 6 skipped, with git 2.56.1 and OpenSSH 9.6 there. Mergeable (clean).
    * **Step 10.6 is done;** PR #90 waits on review and merge. Plan mode came on as CI finished, so this line reaches `docs/MILESTONE-10.md` with the next step's restart from main.
  * **Next, on the user's word:**
    1. Restart from main once PR #90 is merged, bringing these lines into the docs copy.
    2. Plan the next step of milestone 10 in detail (see "Steps" below), commit the plan, open a new PR, and subscribe.
    3. Meanwhile, PR #90 stays subscribed. Once plan mode ends, set a safety-net check-in about 50 min after the last activity if the PR is still open.
  * A safety-net check-in was set for 00:36 UTC (trig_01QKW9exsvzFt7bsPhn9yWNW). **PR #90 merged** (the user, 2026-12-24 23:46 UTC). **Step 10.6 is done.** The check-in was cancelled, and the PR's watch ended with the merge.
* **New: two post-quantum hedges, before the benches** (the user, 2026-12-24):
  * **Why:** on 2026-11-30, Anthropic published papers describing a quantum algorithm against the structured (module) lattices under ML-KEM and ML-DSA. Every report found says it is asymptotic and not practical at the standard sizes, and the advice is to keep ML-KEM and ML-DSA, at the highest level you can, in hybrids. Only secondary coverage was read: the network here blocks the sites.
    * We use ML-KEM and ML-DSA everywhere (spec/suites.md, "Post-quantum status").
    * Our hybrids don't help against this threat: a quantum computer that runs the attack also breaks X25519 and Ed25519.
  * **The user's choices:**
    1. **FrodoKEM** (plain LWE, with no ring structure; recommended by BSI and ANSSI; ISO/IEC 18033-2 Amd 2:2026) joins X-Wing for keys at rest. This is step 10.7.
    2. **SLH-DSA** (hash-based, FIPS 205), as a second hedge. The user asked whether it is a good choice. It is, scoped to the long-lived trust roots. This is step 10.8.
  * The benches and the outcome move to step 10.9.
  * **Found by the survey:**
    * **The ACL and the fs header are each stored as one value.** The ACL is `pack("acl", v)` and the header is `pack("hdr", fs)`. On FoundationDB a value holds at most 100,000 bytes.
    * **So neither can hold FrodoKEM's ~15.7 KB keys or ciphertexts per device:**
      * the ACL is already full at about 14 device certificates of 6,619 B each
      * the header is already full at about 70 device slots of 1,284 B each
    * **10.7 therefore keeps FrodoKEM's keys and ciphertexts outside both values.** Each is stored on its own, and named by its hash inside the signed or sealed object, as below.
    * **The ACL's existing limit is a finding of its own:** about 14 devices listed in the ACL on FDB, while the HTTP limit is 1 MiB. Devices in the registry (api.md §15.2) don't count toward it. 10.7's spike confirms it against the FDB store's conformance test, and it gets a TECH_DEBT entry (`TD-ACL-VALUE`). It isn't fixed in this milestone.
  * **Next, on approval of this plan:**
    1. Restart from main by fast-forward (PR #90's merge).
    2. Copy this file to `docs/MILESTONE-10.md`, which brings in the lines since afe72a8.
    3. Commit `docs: steps 10.7 and 10.8 plan (FrodoKEM and SLH-DSA hedges)`, push, open the PR, and subscribe.
    4. Stop there. 10.7's implementation starts on the user's next "go".
  * **Approved** (the user). Restarted from main by fast-forward (62975d2); this file copied to `docs/MILESTONE-10.md`, which brings in the lines since afe72a8; committed ed5d759 and pushed.
  * **Before the PR opened, the user asked about a smaller signature hedge.**
    * **The answer:**
      * SP 800-230 (an NIST draft since April 2026) adds smaller SLH-DSA sets, at most 2^24 signatures per key.
      * LMS and XMSS are stateful, which is unsafe for an identity used on several devices.
      * FN-DSA is a lattice scheme too.
      * MAYO and SQIsign aren't standardized.
      * A third signature hedge adds nothing over SLH-DSA, which assumes only hashes.
    * **The user agreed to the smaller SLH-DSA.** 10.8 now plans SP 800-230's sets, with FIPS 205's SHAKE-128s as the fallback. This line goes in with the next commit, which then opens the PR.
  * Committed ec7baea and pushed. **PR #91** is open and subscribed. CI on ec7baea was running when the user asked to compact.
  * **After compacting, on the user's "go":**
    1. Check CI on PR #91's head, and root-cause any red.
    2. Copy this file to `docs/MILESTONE-10.md`.
    3. Start step 10.7 with its spike (item 1 of "Step 10.7 in detail"), logged here, then its `spec:` commit, as that section says.
    4. If PR #91 has merged by then, restart from main by fast-forward first, and open a new PR for 10.7.
  * **CI green on both runs of ec7baea** (push 51691634053, pull_request 51691660303): 10 jobs passed, 6 skipped. PR #91 is mergeable (clean). Plan mode came on as CI finished, so this line reaches `docs/MILESTONE-10.md` with the next commit. Item 1 above is done.
* **Step 10.7** (FrodoKEM for keys at rest):
  * **Go** (the user, after compacting, 2026-12-28). PR #91 is still open, clean and green at ec7baea, so 10.7 starts on its branch.
  * **The spike** (the scratchpad's `frodo-spike/`, `kems/` and `fdb-limit/`):
    * **KATs:** RustCrypto/KEMs at tag `frodo-kem/v0.2.0`. The packaged crate doesn't ship its tests, so they ran from the clone: `cargo test --release --test frodo --no-default-features --features frodo976shake,frodo976aes,efrodo976shake`. **All 100 official vectors pass for each of the three sets.** The vectors are the FrodoKEM team's (PQCrypto-LWEKE 7a4e721); each checks keygen, encaps and decaps, and `from_seed` on the first.
    * **Sizes** (FrodoKEM-976-SHAKE):
      * public key: 15,632 B
      * ciphertext: 15,792 B, with the salt
      * **shared secret: 24 B** (level 3), not 32
      * seed (`s ‖ seedSE ‖ z`): 88 B; the expanded secret key is 31,296 B, and isn't stored
    * **Native timings** (release, this 2.3 GHz Xeon, 50 rounds):
      * SHAKE: keygen from seed 3.4 ms, encaps 5.4 ms, decaps 6.7 ms
      * AES (log only): keygen 0.6, encaps 2.6, decaps 2.5 ms
    * **wasm32:** it builds with `default-features = false, features = ["frodo976shake"]` and getrandom 0.4's `wasm_js`. In Node 22 through wasm-bindgen 0.2.129, three runs of 20: keygen 7.6 ms, encaps 9.1–10.5 ms, decaps 9.0–11.4 ms. The probe module alone is 57 KB (21 KB gzipped). zen-wasm's real growth is measured once it's integrated.
    * **SHAKE, as planned:** AES is 2–5× faster natively with AES-NI, but wasm has no AES instructions. SHAKE keeps one constant-time code path everywhere.
    * **The FDB value limit:** FDB 7.3.79 (`scripts/install-fdb.sh`) was installed and a single-process cluster started in the scratchpad. Through `zen_store::fdb::Fdb`, 100,000 B committed, and 100,001 B and 120,000 B were refused: `storage I/O: fdb 2103: Value length exceeds limit`. The backend's `set` passes values straight through, so an ACL or a header past 100,000 B fails at commit, as a storage error. That confirms the storage plan (keys and ciphertexts beside the ACL and header) and `TD-ACL-VALUE`.
    * **What the sizes change in the plan:** nothing in the layout. The combiner takes `ss_f` as 24 B. The inbox public key is 1,216 + 15,632 = 16,848 B, and the inbox ciphertext is 1,120 + 15,792 = 16,912 B.
  * **The `spec:` commit** covers formats.md (§6, §7.1, §7.2, §7.4, a new §7.6, a new §12.2 and §13.3), api.md (§3.2, §4.4 and §15.2), keyspace.md, svc.md §2, suites.md, labels.md (and `labels.rs`, so the registry test passes), and TECH_DEBT (`TD-ACL-VALUE`, `TD-HEADER-VALUE`, and TD-SVC-INBOX-ROTATION's wording). **Changes from the plan:**
    1. **The server reconciles extras from the header itself.** It lists the `frodo_ct_fp` of the device slots of each header put, stores the extras sent, and deletes those no slot names. So there's no `drop` list, no client-side bookkeeping of stale extras, and no cap of its own: the header's 256 slots bound it.
       * `header/get {fs, device}` returns the device's extras with the header, in one read, so there's no `header/extra` request.
       * The server now decodes headers (a malformed one gets 400). The header/put body limit is 8 MiB, for 256 extras.
    2. **Device KEM keys have requests of their own**, `devices/kem/put` and `devices/kem/get`, rather than a `kem` field in `devices/get`, whose items are registry entries; ACL devices have none. The device sign-in response gains `device_kem: bool`, so a device publishes its key the first time it signs in without one.
    3. **The combiner's KDF key is `ss_x`** (the KDF takes 32 bytes), with `ss_f ‖ FP(ct_x) ‖ FP(ct_f) ‖ FP(ek_f)` as its info. The ciphertexts are hashed with `FP`, as `frodo_ct_fp` is.
    4. **`XOF88(label, key)`** is defined: BLAKE3's extended output in `derive_key` mode. The inbox's Frodo seed comes from its 32-byte seed by the label `zen/v1/svc-inbox-frodo`, so handlers still keep one 32-byte seed.
    5. **The ACL limit is about 13 devices** with certificates in the ACL (6,651 B each, with the identities), not 14.
  * **Committed:** `spec:` b5d4aef and 8b48b0b, `core:` 3ee0aa9, `server:` 4c36db1, `client:` 35556a7 and f5d42a6.
    * **zen-core:** `kem.rs` (the combined KEM, `XOF88`), the device secret's lazy Frodo key, type-3 slots with their extra (`join_extra`, `device_extra`, `device_extra_fp`), the header's `extras()`, `attach_extras()` and `device_slots()`, and `InboxSecret`/`InboxPublic`. The vectors were regenerated.
    * **zen-server:**
      * the header put reconciles extras: what's sent must be 15,792 B and named; every named fp must be sent or already stored; the rest is cleared
      * `header/get {fs, device}` returns that device's extras
      * `devices/kem/put` and `devices/kem/get` (at most 64)
      * the device sign-in's `device_kem`
      * the inbox `{v: 2}`, with the encapsulation in `spawn_blocking`
      * `inbox_file`
      * header/put's body limit is 8 MiB
    * **The clients** (Rust, wasm, TS):
      * a device publishes its key at its first sign-in, and `enrollDevice` publishes the new device's
      * `addDevice` and `add_device_slot` fetch the key (`no_kem` without one)
      * unlock fetches the device's extras, and the offline copy keeps them
      * a missing or altered extra is `no_extra` in TS
      * the service worker's enrollment sends the new device's key with its public key
  * **Changes from the plan:**
    1. **A missing or altered extra is a parameter error before decapsulation, not a decryption failure.** The TS client then says `no_extra`, not a generic `decrypt`.
    2. **The first try of negative control 3 passed its test.** Without the open's fp check, a tampered extra still failed, as a decryption error: the combined secret hashes `FP(ct_f)`, and FrodoKEM's implicit rejection gives a wrong `ss_f`. So the test couldn't tell the check from the secret. With change 1 the check has an error of its own, which the test now expects. `join_extra`'s check, which the header uses to attach extras, was then removed as a control of its own (below).
  * **Tests:**
    * zen-core: the combined KEM's unit tests, `combine_binds_every_input` among them; the device-slot tests (sizes, a wrong Frodo key, compact, tampered, swapped, `join_extra`, the header's extras); the vectors
    * zen-server: `header_extras_follow_the_slots` and `device_kems` (tests/integrity.rs)
    * zen-client: compact slots, extras, `no_kem`, a rotation with keys
    * TS: `frodokem.test.ts` (4: publish at sign-in, enrollment publishes, a withheld and a tampered extra give `no_extra`, the offline copy keeps extras), and svcvectors' `InboxSecret` (sizes, a flipped Frodo ciphertext)
  * **Negative controls,** each run once and restored (the sources compared clean after):
    1. the combiner without `ss_f`: `keyslot_vectors`, `svc_vectors`, `committed_vectors_match_generator` and `combine_binds_every_input` failed. The wrong-`ct_f` unit test alone didn't fail (`FP(ct_f)` still changes the secret), which is why `combine_binds_every_input` was added.
    2. the server not checking the kem's fp: `device_kems` failed.
    3. the slot open not checking the extra's fp: `keyslots_reject_wrong_secrets` failed. With `join_extra`'s check removed too, the same test and `frodokem.test.ts`'s tampered extra failed.
    4. the inbox on X-Wing alone: `svc_vectors_open_from_files` and `committed_vectors_match_generator` failed.
  * **Checks:**
    * fmt; clippy `-D warnings` (the workspace with all features and default, `--no-default-features`, and wasm32 for zen-wasm and zen-core)
    * `cargo test` green on zen-core, zen-server (16 test files) and zen-client
    * `scripts/build-wasm.sh`; `npm run check`
    * `npx vitest run packages/client packages/svc packages/git apps/echo` 3×: 329 passed, 11 skipped each time
    * **The full `npx vitest run`'s first run failed one test of mine:** `packages/sw/test/enroll.test.ts`'s "the app ignores other origins and other windows" sent a hello without the new `kem`, which the app now ignores. Its hello now carries the key, and a keyless hello from the popup is checked to be ignored too. The second full run: 751 passed, 23 skipped.
  * **Measured** (STATS §5.9, this 4-core 2.3 GHz Xeon, three runs each):
    * A device slot takes 5.1 ms to make or open natively, and 14 ms in the wasm (it was 0.75 ms with X-Wing alone).
    * An inbox encapsulation is 5.1 ms per connection on the owning node.
    * `zen_wasm_bg.wasm` is 2.92 MB, 785 KB gzipped (2.86 MB and 763 KB at b5d4aef).
    * The release server is 10.43 MB (10.32 MB at b5d4aef).
  * **`docs:`:** STATS §1.3 (the value limits), §4, §4.1, §5.2 and a new §5.9; CLIENT.md (device slots and their extras, `addDevice(pub, kem?)`, `no_kem`, `no_extra`, the inbox's keys and `inbox_file`, enrollment); spec/OPS.md §10 (FrodoKEM pitfalls); this log.
  * Pushed through d6bd7f7; PR #91's title and description now cover the step. **CI was red, mostly my doing:**
    1. **`devices` and `rust`:** zen-ublk's and zen-blk's tests made slots for devices that had never signed in, so `init_for` failed with `no_kem`. I had run only zen-core's, zen-server's and zen-client's tests. Their four setups now sign each device in first, as zen-client's integrity tests do. Shown here: `fuse_file` failed with `no_kem` without the fix, and passed with it. The whole workspace's tests, zen-ublk's FUSE device tests (`fuse_file`, `image_import_serve_export`) and its clippy with `device-tests,ublk` now pass. The ublk tests need `ublk_drv`, which this machine lacks, so CI runs them.
    2. **`client` on 8b48b0b:** the enrollment test above, already fixed in 761ce0b.
    3. **`fdb` on 8b48b0b, one of its two runs:** `named_lease` (zen-server tests/integrity.rs), an older test this PR doesn't touch. Its expiry check slept a fixed 400 ms on a 100 ms lease, and the lease expires by the store's versions, which lag on an idle FDB cluster (OPS §3). It now polls with a 10 s deadline. On FDB 7.3.79 here, it passed 5 times, and the whole integrity file passed (17 tests, the new ones included).
    4. **`client` on b5d4aef's push run** (the pull_request run passed): `packages/db/test/patterns.test.ts`'s "retry 'delay'" threw `decrypt` reading the class DLQ. That is TD-TEST-OPEN-FAILURES item 6, seen once in milestone 6. b5d4aef's only code was new label constants. Its diagnostic printed `kind 2, epoch 0, no key, 180 bytes`, the expected fields for a DLQ copy. Recorded as a recurrence in TECH_DEBT; not this PR's, and said so once on the PR.
    * **Also run here, for the first time in this step:** CI's lint and typecheck step (biome and the eleven `tsc -p` projects), and `npx playwright test` (25 passed, 1 skipped). Playwright ran with this machine's Chromium (`executablePath`), through a temporary config deleted after.
  * Committed e7571e0 and pushed; one comment on PR #91 lists the failures and their fixes, and names the DLQ recurrence as not this PR's.
    * **CI green on both runs of e7571e0,** every job (`client`, `devices`, `fdb`, `pure-rust`, `rust`; the benches and `openssh-pq` skipped). PR #91 is mergeable (clean).
  * **One more race, seen on d6bd7f7's `fdb` run** (it passed on both runs of e7571e0): `sequential_gate_and_fencing` (`crates/zen-server/tests/api.rs:867`). Alice's ack was refused with `not_leader: lease token is not current`. This PR doesn't touch that test.
    * **The cause:** Alice's lease is 300 ms (`ttl_ms: Some(300)`), and the test makes five calls on it before the ack: two `consume/next`, Bob's forged commit, and the ack itself. On a loaded runner with FoundationDB, those can take longer than 300 ms, so the lease expires before the ack. api.md §8.2 says expiry is never early, and nothing in `api.rs` advances the version clock, so the lease's length is the cause, not the clock.
    * **The fix, test only:**
      1. Alice takes the lease with the default TTL (10 s), not 300 ms, so the gate and fencing checks can't outlast it.
      2. Just before the segment "The lease expires; Bob takes over", she renews with her token and `ttl_ms: Some(300)`. `consume::lease` keeps the token on a renew by the holder and sets `expires = now + ttl`, so the segment's polling loop and the fenced `late` commit (same token) work as now.
    * **Shown before and after:**
      * With a 400 ms sleep put before the ack temporarily, the old test fails with that same `not_leader`, and the fixed one passes. The sleep is then removed.
      * Then the test 5× on FDB 7.3.79 (the scratchpad cluster, `fdbserver` started and stopped by PID), and the whole `api.rs` file once on FDB and once on the embedded backend.
      * `cargo fmt --check`; clippy `-D warnings` on zen-server's tests.
  * **On approval of this plan:**
    1. Cancel the pending check-in (trig_017dJm4qRHDJZpfqcCqr3ise, 15:26 UTC). It names d6bd7f7, and my earlier delete was interrupted by a worker restart, not refused.
    2. Make the `api.rs` fix and verify it as above.
    3. Log it here, `cp` this file to `docs/MILESTONE-10.md`, and commit `test(server): sequential_gate_and_fencing holds a long lease until its expiry segment`.
    4. Push, and add one line to PR #91's test plan.
    5. Confirm CI green on both runs of the new head. Then arm one safety-net check-in about 50 minutes on, for the PR waiting on review.
    6. **Step 10.7 is then done.** PR #91 waits on review and merge, and step 10.8 (SLH-DSA) is planned on the user's word.
  * **Approved** (the user). The fix is in, as planned:
    * Reproduced: with a 400 ms sleep before the ack, the old test failed with CI's `not_leader: lease token is not current`, and the fixed one passed. The sleep was then removed.
    * On FDB 7.3.79: the test passed 5×, and the whole `api.rs` file (19 tests) passed. `api.rs` also passed on the embedded backend. fmt and clippy `-D warnings` on zen-server are clean.
    * The 15:26 check-in's cancel was refused (by the session's permission check, not the user), so it stays. It only re-checks the PR.
  * Committed 808a8fe and pushed. **CI green on both runs of 808a8fe** (every job; the benches and `openssh-pq` skipped). PR #91 is mergeable (clean), with no reviews.
  * The 15:26 check-in (trig_017dJm4qRHDJZpfqcCqr3ise, written for d6bd7f7) found nothing new on 808a8fe.
  * **Before merging, the user asked which post-quantum hedge costs least.** Nine KEMs were measured in the scratchpad (`pqbench/`, `mcebench/`), on every overhead: transfer, disk, RAM, CPU (native and wasm), and code size.
    * **HQC-128 is the least expensive on every row but code size.** Against FrodoKEM-976-SHAKE: a 2,241 B key (not 15,632) and a 4,433 B ciphertext (not 15,792); about 1 ms to open a slot in wasm (not 9); a 56 KB peak (not 2 MB); no wasm memory kept (not 1.9 MiB). It adds about 9 KB more gzipped wasm and 24 KB more server binary.
    * **HQC-192 is the cheapest at level 3:** a 4,514 B key, an 8,978 B ciphertext, 1.1/2.0/3.0 ms in wasm.
    * HQC's 100 official vectors pass for each level (`hqc-kem` 0.1.0-rc.3, a pre-release).
    * Classic McEliece's 261 KB key doesn't fit one FDB value. FrodoKEM's AES variants are slower in wasm than SHAKE.
  * **The user chose HQC-128** (2026-12-28) as the new hedge, replacing FrodoKEM-976-SHAKE, before PR #91 merges. Planned in detail below ("Step 10.7, the hedge switched to HQC-128").
  * **The user asked what share of disk changes.** None per file, chunk, row, event or message: those are sealed with the fs's symmetric keys. The KEM bytes are per device (its key), per device × fs (a header slot's extra) and per connection to a service with an inbox, never per item, so they don't grow with data.
    * **The worst case is a near-empty fs.** Its disk is then its slots: X-Wing alone 1,284 B per device; +15,824 B with FrodoKEM (about +1,230%); +4,465 B with HQC-128 (about +350%).
    * **An inbox connection record** (about 1.2 KB): about +1,300% with FrodoKEM, +370% with HQC-128. Its stream data is not affected.
    * **With data, the share falls fast.** An fs shared by 10 devices holding 10 MB: +1.6% with FrodoKEM, +0.45% with HQC-128. Holding 1 GB: +0.016% and +0.0045%.
  * **On approval of this plan:** implement it as that section says, on PR #91's branch.
  * **Approved** (the user, after asking whether X-Wing had been broken: it hasn't, and it stays; HQC-128 is insurance beside it).
    * **Item 1:** the crates.io source of `hqc-kem` 0.1.0-rc.3 is the same as the clone's `hqc-kem/src` (`diff -r`), whose KATs passed. Its constant-time check is upstream's BINSEC job (`cargo checkct`), which needs an OCaml toolchain; not run here, and TD-HQC-RC says so.
    * **`spec:`:** formats.md §6, §7.1, §7.2, §7.6, §12, §12.2, §13.3; api.md §3.2, §4.4 (each extra 4,433 B, the body limit 2 MiB), §15.2; keyspace.md; labels.md; svc.md §2; suites.md (why HQC, why level 1); TECH_DEBT (`TD-HQC-RC`, and the wording of three entries). **A change from the plan:** `labels.rs` goes in the `core:` commit, not the `spec:` one, since renaming its constants breaks the build until the code follows.
    * Committed: `spec:` a8b87ab, `core:` e6f0145, `server:` a5d7e4e, `client:` f8f4938.
      * The rename was one scripted pass over the 75 code files naming FrodoKEM, then read over. FrodoKEM's sizes became HQC's; `frodokem.test.ts` became `hqckem.test.ts`; the inbox's field `f` became `h`. Cost comments that said "milliseconds" now give HQC's figures. The vectors were regenerated: the device public's `hqc_fp` changes every device fingerprint, so acl, signatures, integrity and blk changed too.
      * **New:** `kem::tests::implicit_rejection`, which checks HQC's FIPS 207 behaviour (a flipped ciphertext gives another secret, deterministically, never an error).
    * **Negative controls,** each run once and restored (the tree clean after each), each failing its tests:
      1. the combiner without `ss_h`: `combine_binds_every_input`, `committed_vectors_match_generator`, `keyslot_vectors_open_from_files`, `svc_vectors_open_from_files`
      2. the server not checking the kem's fp: `device_kems`
      3. the open not checking the extra's fp: `keyslots_reject_wrong_secrets`. With `join_extra`'s check off too: the same, and `hqckem.test.ts`'s tampered extra (wasm rebuilt for it).
      4. the inbox decapsulating with X-Wing alone: `inbox_round_trip`, `svc_vectors_open_from_files`
    * **Checks:**
      * fmt
      * clippy `-D warnings`: the workspace with all features and default, zen-core `--no-default-features`, wasm32 for zen-wasm and zen-core
      * `cargo test --workspace --features zen-server/test-utils` exit 0; zen-ublk's FUSE device tests (2) pass
      * `scripts/build-wasm.sh`; `npm run check` (biome and the eleven `tsc -p` projects)
      * `npx vitest run packages/client packages/svc packages/git packages/sw apps/echo` 3×: 366 passed, 11 skipped each time. The full suite once: 751 passed, 23 skipped.
      * Playwright: 25 passed, 1 skipped.
    * **Measured** (STATS §5.9): a keyslot takes 0.65 ms to make and 1.0 ms to open natively, and 1.6 and 1.8 ms in WASM (14 and 14 with FrodoKEM). An inbox encapsulation takes 0.63 ms per connection. `zen_wasm_bg.wasm` is 2.94 MB, 791 KB gzipped (2.92 MB and 785 KB with FrodoKEM). The release server is 10,433,736 B (10,431,688 with FrodoKEM).
    * **`docs:`:**
      * STATS §5.9 rewritten: the HQC figures, the disk-share table, and §5.9.1, the nine candidates compared
      * STATS §1.3, §4, §4.1, §5.2
      * CLIENT.md
      * spec/OPS.md §10, now "HQC pitfalls"
      * this log
    * Committed 6307c39 (`docs:`) and pushed. PR #91 is now "Milestone 10 steps 10.7 (HQC-128 beside X-Wing for keys at rest) and the 10.8 plan", with a description covering the switch, the costs and the comparison.
    * **CI green on both runs of 6307c39** (push and pull_request): `client`, `devices`, `fdb`, `pure-rust` and `rust` passed; the benches and `openssh-pq` were skipped. PR #91 is mergeable (clean), with no reviews.
    * **Step 10.7 is done, with HQC-128;** PR #91 waits on review and merge. Plan mode came on as CI finished, so this line reaches `docs/MILESTONE-10.md` with the next step's restart from main. Copying it now would only start CI again.
  * **Once plan mode ends:**
    1. Leave the 19:40 UTC check-in (trig_012bnex1Srj2RV1kvaT4dC7z) as it is. It names 808a8fe, but it only re-checks the PR, and it will find 6307c39 green.
    2. If PR #91 is still open after that check-in, set the next one about 4 h on, up to the limit of 3 empty check-ins in a row.
  * **Next, on the user's word:**
    1. Once PR #91 is merged, restart from main by fast-forward, bringing these lines into `docs/MILESTONE-10.md`.
    2. Then step 10.8 (SLH-DSA on the trust roots): its spike first, as "Step 10.8 in detail" says.
  * **The user asked** whether the 2000% figures were per chunk (no: per device × fs and per inbox connection), and whether signatures are per event (no: events carry a 52 B hash chain; a device signs a checkpoint, about 4.4 KB, after 64 changes or 5 s idle, at most 1,024 kept per device per fs).
  * **Then whether to keep FrodoKEM after all,** since its costs aren't extravagant. Recommended: yes. FrodoKEM-976 is at level 3 like X-Wing, rests on plain LWE, and is standardized with a released crate. HQC-128 is level 1, a draft, and a pre-release. FrodoKEM's costs are per device, per slot and per inbox connection, never per byte. **The user chose to revert to FrodoKEM-976.**
    * **Reverted** a8b87ab, e6f0145, a5d7e4e, f8f4938 and 6307c39 in one commit, 4c51d2b (`git revert`, no force push). Its tree is byte-for-byte 808a8fe's, which CI passed on both runs.
    * **`docs:`:** STATS §5.9 gains the disk-share table (FrodoKEM, with HQC for comparison) and §5.9.1, the nine candidates compared, saying why FrodoKEM was kept. suites.md gains "Why FrodoKEM and not a cheaper KEM". The log.
    * The "Step 10.7, the hedge switched to HQC-128" section below is history now: the switch was made and undone.
    * **Checked here:** `npm run check` passes after rebuilding the wasm from the reverted source. The full `npx vitest run`'s first run failed `rustclient.test.ts`'s 3 tests: `target/debug/zen-client` was still the HQC build (17:22). Rebuilt with `cargo build -p zen-client`, they passed 3×; the rest of the run passed (748, 23 skipped). `cargo test -p zen-core` passes.
    * Committed 4c66dc3 (`docs:`) and pushed. PR #91's title and description are back to FrodoKEM, with a section on the comparison and the revert.
    * **CI green on both runs of 4c66dc3** (`client`, `devices`, `fdb`, `pure-rust`, `rust` passed; the benches and `openssh-pq` skipped). PR #91 is mergeable (clean), with no reviews. **Step 10.7 is done, with FrodoKEM-976;** PR #91 waits on review and merge. Plan mode came on as CI finished, so this line reaches `docs/MILESTONE-10.md` with the next step's restart from main.
  * **Once plan mode ends:** nothing to do but wait. The 19:40 UTC check-in (trig_012bnex1Srj2RV1kvaT4dC7z) re-checks the PR; if it is still open after that, one more about 4 h on, up to 3 empty check-ins in a row.
  * **Next, on the user's word:** once PR #91 is merged, restart from main by fast-forward, bringing these lines into `docs/MILESTONE-10.md`; then step 10.8 (SLH-DSA on the trust roots), its spike first.
  * **PR #91 merged** (the user, 2026-12-28 18:44 UTC). **Step 10.7 is done, with FrodoKEM-976.** The PR's subscription ended with the merge, and the 19:40 check-in was cancelled.
  * **Next, on the user's "go":**
    1. Restart from main by fast-forward.
    2. Copy this file to `docs/MILESTONE-10.md`, which brings in the lines since 4c66dc3.
    3. Plan step 10.8 in detail (its spike first), commit the plan, open a new PR, and subscribe.
* **Step 10.8** (SLH-DSA on the trust roots):
  * **Go** (the user, 2026-12-28). Plan mode came on with it. `origin/main` is 3f48957 (PR #91's merge), a fast-forward of the branch.
  * **Survey begun** (read-only):
    * `crates/zen-core/src/sig.rs`: `SIGNATURE_LEN` (:26) is `2 + ED25519_SIG_LEN + ML_DSA_65_SIG_LEN`. `PUBLIC_IDENTITY_LEN` (:28) is `2 + 32 + ML_DSA_65_VK_LEN`. `SigningIdentity::from_seed` is at :55, `sign(purpose, msg)` at :79, `PublicIdentity::verify` at :132, and `verify_device_cert` at :286.
    * `crates/zen-core/src/labels.rs`: `SIG_ACL` (:141) and `SIG_FS_HEADER` (:155) are the trust-root purposes; `SIG_PURPOSES` is at :242.
  * **The user asked whether to compact first: yes.** The survey is short so far and is logged above.
  * **After compacting, on the user's "go":**
    1. Restart from main by fast-forward (3f48957).
    2. Copy this file to `docs/MILESTONE-10.md`, which brings in the lines since 4c66dc3.
    3. Finish the survey:
       * where `SIG_ACL` and `SIG_FS_HEADER` are signed and verified: zen-core, zen-server's ACL acceptance and header check, zen-client, zen-wasm and `packages/client`
       * everything that hardcodes `PUBLIC_IDENTITY_LEN` or `SIGNATURE_LEN`, including TS and the vectors
       * the `slh-dsa` crate's newest version, and whether it has SP 800-230's sets
    4. Refine "Step 10.8 in detail" with what the survey finds, in plan mode.
    5. Commit the plan, push, open a new PR, and subscribe.
    6. Stop there: the spike and the code start on the user's next "go".
  * **Go** (the user, after compacting). Restarted from main by fast-forward (3f48957); this file copied to `docs/MILESTONE-10.md`, which brings in the lines since 4c66dc3. The survey finished, and "Step 10.8 in detail" refined with it. **What it changes:**
    * Only user identities carry the SLH key. Its public key costs a tree of hashes to derive, so devices, which never sign trust roots, don't make one, and the device public stays 3,234 B.
    * The server checks the third half of both (corrected in the spike: it already verifies signed headers on `header/put`).
    * `slh-dsa` 0.2.0 is still the newest release, and upstream has no SP 800-230 sets; its parameter traits are crate-private and w is fixed at 16. So the spike's choice is between a pinned patch and SHAKE-128s.
    * The spike's set choice also bounds the keygen (about 1 s in the wasm), since a password sign-in pays it.
  * **Next:** commit `docs: step 10.8 plan`, push, open a new PR, and subscribe. Then stop: the spike and the code start on the user's next "go".
  * Committed 02427ea and pushed; **PR #92** opened and subscribed. CI on 02427ea is running. This line reaches `docs/MILESTONE-10.md` with the next commit. Next, on the user's "go": the spike (item 1 of "Step 10.8 in detail"), logged here, then the `spec:` commit.
  * **CI green on both runs of 02427ea** (push 52390804940, pull_request 52390826440): `client`, `devices`, `fdb`, `pure-rust` and `rust` passed; the benches and `openssh-pq` skipped. PR #92 is mergeable (clean), with no reviews. A safety-net check-in is set for 22:28 UTC (trig_011KX6RoW9wmucdtoi9mayjf). Plan mode came on as CI finished, so it hasn't been cancelled.
  * **On approval of this plan (the "go" for 10.8's spike):**
    1. Cancel the 22:28 check-in, since CI is already green.
    2. Run the spike (item 1 of "Step 10.8 in detail"), logging each answer here.
    3. Then the `spec:` commit, copying this file to `docs/MILESTONE-10.md` first; push, and confirm CI green on both runs.
  * **Approved** (the user). The 22:28 check-in was cancelled.
  * **The spike** (the scratchpad's `slh-spike/`):
    * **SP 800-230's sets, from NIST's own ACVP-Server** (github.com/usnistgov/ACVP-Server, 3adf083, 2026-12-21; NIST's site is blocked here). Its `Sp800-230ParameterSets.cs` lists six sets, `SLH-DSA-{SHA2,SHAKE}-{128,192,256}-24`. There is **one level-1 SHAKE set, `SLH-DSA-SHAKE-128-24`**: n 16, h 22, d 1, h′ 22, a 24, k 6, **lg_w 2 (w = 4)**, len 68, m 30, a 32 B public key, **a 3,856 B signature** (`AttributesHelper.cs`). NIST's ACVP vectors for it exist (the `-tr1` keyGen, sigGen and sigVer files, with expected results).
    * **The crate:** `slh-dsa` 0.2.0 is the newest release; upstream (RustCrypto/signatures c988c2c) has no SP 800-230 sets. **All 24 of NIST's ACVP vectors for SHAKE-128s pass** through 0.2.0: 10 keyGen, 7 deterministic sigGen through the external interface (with contexts), 7 through the internal one.
    * **Measured** (this 2.3 GHz Xeon; release, and Node 22 through wasm-bindgen 0.2.129; two runs each):

      | | keygen | sign | verify | signature |
      |---|---|---|---|---|
      | SHAKE-128s native | 91 ms | 735 ms | 0.69 ms | 7,856 B |
      | SHAKE-128s wasm | 117–126 ms | 0.97–1.35 s | 1.04–1.08 ms | 7,856 B |
      | SHAKE-128f native | 1.5 ms | 37 ms | 2.4 ms | 17,088 B |
      | SHAKE-128f wasm | 2.3 ms | 53–56 ms | about 3 ms | 17,088 B |

      One SHAKE256 call of F's size is 267 ns natively and 330–510 ns in the wasm. The probe module with both sets is 105 KB.
    * **SHAKE-128-24's cost, estimated** from its hash calls, at 128s's measured 316 ns per call natively (and about 420 ns in the wasm):
      * With d = 1, a key's only tree has 2^22 leaves. Each leaf costs 68 PRF calls, 68 × 3 chain steps, one compression and one node: 274 calls, so **about 1.15 × 10^9 calls for keygen**, which is **about 6 minutes natively and 8 in the wasm**.
      * Signing (stateless) builds the same tree again for the auth path, plus 6 FORS trees of 2^24 leaves (about 3 × 10^8 calls): **about 1.45 × 10^9 calls, 7.6 minutes natively and about 10 in the wasm**. Even with the tree kept (64 MiB per key), FORS alone is about 95 s natively.
      * Against the plan's bounds (signing ≤ about 5 s, keygen ≤ about 1 s in the wasm), that is **about 100× and 500× over**. These sets are meant for rare signing on dedicated hardware (firmware), not an admin's browser.
    * **The choice, by the plan's order:** no release has the sets (1); a patch fails twice (2): the crate's WOTS+ fixes w = 16 while 128-24 uses w = 4, and the cost above rules it out anyway. So **(3), FIPS 205's SHAKE-128s.** Its 2^64-signature bound removes the need for the version caps (planned only for 2^24), so the `spec:` commit has none. **No TECH_DEBT entry to switch:** the only level-1 SP 800-230 set is too slow for interactive signing, so switching wouldn't be wanted.
    * **What SHAKE-128s costs here:**
      * An ACL version and a signed header each grow by 7,856 B (once per version).
      * The ACL value's room (TD-ACL-VALUE, about 13 devices with certificates in the ACL) shrinks by about one device; the header's (TD-HEADER-VALUE, about 70 slots) by about six slots.
      * An admin waits about 1 s more per ACL or header change in the browser.
      * A user identity's key derivation costs about 120 ms in the wasm, paid once per process (and once per password sign-in).
      * Verifying a version costs about 1 ms more.
  * **`spec:`** formats.md §7.1 (the SLH-DSA seeds by `XOF48`; user identities have the key, devices' signing identities don't), §7.2 (the user's public identity 2,018 B, the device's 1,986 B, the trust-root signature 11,231 B), §7.3 (trust roots: the third half, FIPS 205's pure external interface, deterministic, empty context; all three verify; a two-half trust-root signature and a three-half other one are refused), §9.2 and §12.1; labels.md (`zen/v1/sig-slh-dsa`, the two trust-root purposes) and `labels.rs` (`SIG_SLH_DSA`, so the registry test passes); suites.md (the table's trust-root row, "Why SLH-DSA on the trust roots"); TECH_DEBT (TD-ACL-VALUE about 12 devices, TD-HEADER-VALUE about 64 signed slots). **Changes from the plan:** no version caps (128s allows 2^64 signatures); STATS's section is §5.10. `npm run check`, `cargo fmt --check` and the labels test pass.
  * Committed 199f1f1 and pushed. **CI green on both runs of 199f1f1** (push 52395448023, pull_request 52395455844); PR #92 mergeable (clean). This line reaches `docs/MILESTONE-10.md` with the next commit. **Next, on the user's word:** 10.8's code on SHAKE-128s (item 3 of "Step 10.8 in detail"), then the tests, controls and docs.
  * **The 23:04 check-in** (trig_012LaJjbenbPEBinCSuVkG5T) found nothing new: the head is 199f1f1, the PR is mergeable (clean), and there are no reviews or comments. Plan mode was on, so no further check-in was set. Items 3–4 of "Step 10.8 in detail" were refined for SHAKE-128s.
  * **On approval of this plan (the "go" for 10.8's code):**
    1. Copy this file to `docs/MILESTONE-10.md`.
    2. Write the code, tests and controls as items 3 and "Tests and controls" say, in `core:`, `server:` and `client:` commits.
    3. Then the `docs:` commit; push, and confirm CI green on both runs.
  * **Approved** (the user). This file copied to `docs/MILESTONE-10.md`.
  * **The code** (`core:` 493a45b, `server:` 3acf70a, `client:` 2b30364):
    * **zen-core:** `slh-dsa = "=0.2.0"`; `kem::xof::<N>` (XOF88 and XOF48); `SigningIdentity::from_seed` (user: the SLH-DSA seeds, the key and the public identity made once, in `OnceLock`s) and `device_from_seed` (no SLH-DSA key, used by `DeviceSecret`); `PublicIdentity` with an optional SLH-DSA key, `decode` (1,986 or 2,018 B), `decode_user` (2,018 B only) and `is_user`; `sign` and `verify` with the third half for `labels::TRUST_ROOTS`; device certificates need a user identity on both sides; `SignedHeader::decode` checks `TRUST_ROOT_SIGNATURE_LEN`. The vectors regenerated (acl, integrity, pwkey, signatures), and `signatures.json` gains a deterministic trust-root signature.
    * **zen-server and zen-client:** `decode_user` at the listed sites. **zen-wasm:** doc comments only; signing and verifying go through zen-core. **TS:** no change.
  * **Found while building:**
    1. **SLH-DSA's code is generic, so it compiles in zen-core, at zen-core's opt level.** Unoptimized, the new unit tests took 246 s and the vector generator 4.5 min. The workspace now sets `[profile.dev.package.zen-core] opt-level = 3`: the tests take 6.7 s.
    2. **zen-wasm was about 2× slower than the spike's probe** (keygen 190–270 ms, signing 1.5–2.1 s). Not the `zeroize` feature, not LTO (each tried on the probe): the lock had keccak 0.2.2, the probe 0.2.4. `cargo update -p keccak --precise 0.2.4` (and cpufeatures 0.3.2) halves it in WASM, makes native 20–30% faster, and speeds FrodoKEM's keyslots in WASM from 14 ms to 9–13 ms.
    3. **The disk filled** during the first verification run (51 GB of stale test binaries in `target/debug/deps`, new hashes after the profile change and the bump). Artifacts over 50 MB older than 15 minutes were deleted (41 GB), with this session's scratch builds and unmounted test dirs; the run was repeated.
  * **Tests:** zen-core `trust_root_signature_needs_three_halves` and `user_and_device_identities_encode_apart`; the header's decode of a two-half signature; the vectors; zen-server `acl_versions_need_the_trust_root_signature`, `signed_header_chain` (no SLH half), the password test (a device-form key).
  * **Negative controls,** each run once and restored (the sources compared clean after):
    1. the SLH half not checked in `verify`: `trust_root_signature_needs_three_halves` failed.
    2. a two-half signature accepted for a trust root: `acl_versions_need_the_trust_root_signature` failed.
    3. `SignedHeader::decode` accepting the old length: **its first try passed every test**, since `verify` refuses the short signature anyway. A decode assertion was added to `successor_rules`, which then failed.
    4. (added) `decode_user` accepting the device form: the password test and `user_and_device_identities_encode_apart` failed. The ACL test still passed: its device-form member's certificate is refused too.
  * **Measured** (STATS §5.10; a shared VM, about 30% noise): natively a user identity's key 74–114 ms, a trust-root signature 0.56–0.86 s, verifying 0.64–0.97 ms; in WASM 100–135 ms, 0.77–1.03 s, 1.3–1.7 ms. `zen_wasm_bg.wasm` 2,943,583 B, 792,817 gzipped.
  * **Checks:** fmt; clippy `-D warnings` (the workspace with all features and default, zen-core `--no-default-features`, wasm32 for zen-wasm and zen-core); `cargo test --workspace --features zen-server/test-utils` exit 0 (after the keccak bump too); zen-ublk's FUSE device tests (2); `scripts/build-wasm.sh`; `npm run check`; `npx vitest run packages/client packages/svc packages/git packages/sw apps/echo` 3× (366 passed, 11 skipped each time); the full suite once (751 passed, 23 skipped); Playwright (25 passed, 1 skipped). The release server is 10,457,048 B (+25 KB).
  * **`docs:`:** STATS §5.10 (new), §1.3, §4, §4.1, §5.2 and §5.9 (keccak); CLIENT.md (ACL updates and signed headers); spec/OPS.md §11 (new, SLH-DSA pitfalls) and §10's limits; this log. Next: push, and confirm CI green on both runs.
  * Pushed through f368981; PR #92's title and description cover the step. **CI green on both runs of f368981** (`client`, `devices`, `fdb`, `pure-rust`, `rust`; the benches and `openssh-pq` skipped). **Step 10.8 is done;** PR #92 waits on review and merge. This line reaches `docs/MILESTONE-10.md` with the next step's restart from main.
  * **Next, on the user's word:** once PR #92 is merged, restart from main by fast-forward, and plan step 10.9 (the benches and the outcome).
  * **The 02:26 check-in** (trig_017uZ4ouj7ExqG8NFRAWvNSd) found nothing new: PR #92 is open, its head is f368981, it is mergeable (clean), and it has no reviews or comments. Plan mode was on, so no further check-in was set.
  * **Once plan mode ends:** if PR #92 is still open, set the next check-in about 4 h on (the second of at most 3 empty ones in a row).
  * **On approval of this plan:** nothing is implemented. Step 10.9 is planned in detail here only on the user's word, after PR #92 merges (restart from main by fast-forward, copying this file to `docs/MILESTONE-10.md`).
  * A second check-in was set for 11:55 UTC (trig_0181oFDUZa494fNr8Ty8XYgG).
* **Step 10.9** (benches, docs/GIT.md, the outcome):
  * **The user said "plan"** (after compacting, 2026-12-29). PR #92 is still open (f368981, green, clean), so this is planned on its branch, in plan mode. Planned in detail below ("Step 10.9 in detail").
  * **On approval of this plan:**
    1. Wait for the user's merge of PR #92. Then restart from main by fast-forward, and cancel any pending check-in for #92.
    2. Copy this file to `docs/MILESTONE-10.md`, commit `docs: step 10.9 plan`, push, open a new PR, and subscribe.
    3. Stop there: the bench and the docs start on the user's next "go".
  * **Approved** (the user). PR #92 was still open then, so item 1 waits on its merge. The PR's subscription and the 11:55 check-in stay on.
  * **The user said "Merged PR 92",** but GitHub still showed it open and unmerged, and `main` still at 3f48957, including 20 s later. I asked the user to check it; nothing was changed.
  * **The 11:55 check-in** (trig_0181oFDUZa494fNr8Ty8XYgG) found the same: PR #92 open, head f368981, mergeable (clean), no reviews or comments, `main` at 3f48957. Plan mode was on, so no further check-in was set.
  * **Once plan mode ends:**
    1. Re-check PR #92.
    2. If it is merged, do this step's "On approval" items 1–3.
    3. If it is still open, tell the user once that the merge hasn't reached GitHub. Set the third and last check-in about 4 h on; if that one finds nothing new too, stop and say so once.
  * The third check-in was set for 03:02 UTC, then cancelled: **PR #92 merged** (the user, 2026-12-29 23:02 UTC, d35fbed). **Step 10.8 is done.** The PR's subscription ended with the merge.
  * Restarted from main by fast-forward (d35fbed); this file copied to `docs/MILESTONE-10.md`, which brings in the lines since f368981; the plan committed, pushed, a new PR opened and subscribed. Next, on the user's "go": the bench (item 1 of "Step 10.9 in detail"), then CI's job and the docs.
  * **Go** (the user). The checkout here was shallow again, so it was unshallowed (`git fetch --unshallow`, 651 commits).
  * **The bench,** `packages/git/test/bench.test.ts` (`test(git):` ea9ce34), as item 1 says, plus:
    * **10 new commits pushed, then fetched,** rather than a fetch of nothing, so the fetch moves data.
    * **Disk per path over all its runs,** not per push: `du` of the store moves in steps (redb grows its file in regions), and the trial run read 0 for three paths' pushes and 65 MB for the relay's. The bench now loops path-outer, and logs the store's growth per run of each path, the packs' logical bytes, the mirror's size, and zen-serve's RSS after each run.
    * **Options for looking closer:** `ZEN_GIT_BENCH_PATHS` (a subset), `ZEN_GIT_BENCH_WINDOW` (the relay's `window`) and `ZEN_GIT_BENCH_KEEP` (a copy of the store at the end).
    * The synthetic repo has 20 incompressible files, not 20 per 100 MB: `round((MB − 20) / 4)`, so 89 MB packed at the default.
  * **`ci:` 36b1597:** `files-bench` checks out the whole history, installs `openssh-client`, and runs the bench after the other benches.
  * **Run twice here** (the release server, 10,457,048 B; 4 cores, Xeon 2.8 GHz; git 2.43.0, OpenSSH 9.6p1, Node 22.23): both passed, in 388 s and 353 s. The figures are in STATS §5.8. With `ZEN_BENCH` unset, both tests were skipped.
  * **Negative control:** an `update-ref -d refs/heads/main` on each clone before the check failed both tests (`git rev-parse refs/heads/main … exited 128`). The line was removed, and the file compared clean against its copy.
  * **What the bench found:**
    1. **The relay pushes at about 3 MB/s:** the 89 MB pack took 30–38 s, against 6–7 s through the other ways in. That is the relayed-service throughput milestone 5.5 measured (2.7 MB/s for an SSH `cat`, STATS §5.5): every step a transaction, and SSH channel windows of 98 KB at `window = 1048576`. At `window = 16777216` the push took 23 s. Not a fault of this milestone: recorded as **TD-SVC-THROUGHPUT** (new), with GIT.md's advice to push large histories through `git-remote-zen`. Clones and small commands are fine.
    2. **The relay grows the store's file 3–4× more than the other paths** (21–23 MB against 5.5 MB per run on this repository). Not a leak: a key tally of the store (a scratch tool over `zen_store::embedded`) after a relayed run and after a helper run found the same live data, 15.1 and 15.0 MB. The relay's input and output records are written and cleared, and redb keeps the freed pages; over four relayed runs of the large repo the file grew by 11, 12, 12 and 0.4 MB. Logged in OPS §9.
    3. **The hook and a clone's helper grow with the pack** (to about 190 and 180 MB for 89 MB), though both stream it. Not separated yet; recorded in TD-MEMORY.
    4. **zen-serve grows to its page cache** plus about 130 MB (330–387 MB): `cache_bytes`, as OPS §6 says.
    5. **A wrong claim in the spec:** git.md §10 and TD-GIT-REF-POLICY said the local server and the handlers enforce a repo's ref rules. There are none: they run `receive-pack` with git's defaults. Corrected in `spec:` 2d91e29; TD-GIT-REF-POLICY now says what a rules table would take.
  * **`docs:`:** GIT.md (a new opening section "Which way in": the three ways side by side, what each trusts, the post-quantum status of each; §8 costs from the release bench; a troubleshooting line); STATS §5.8 (the bench, three tables, the reading; the earlier debug-server figures kept, labelled); OPS §9 (four pitfalls); TECH_DEBT (TD-SVC-THROUGHPUT new, TD-MEMORY's git line, TD-GIT-SCOPE read and unchanged); CLIENT.md's link; README and DESIGN-3 §6 item 10 done; the Outcome below; this log.
  * **CI:** dispatch run 52638189957 (`files_gib` 1, since only the git bench's figures are wanted) runs `files-bench` on 36b1597.
  * Committed 94d250d (`docs:`) and pushed; PR #93's description covers the step. **CI green on both runs of 94d250d;** PR #93 mergeable (clean). The 23:55 check-in found nothing to act on.
  * **The `files-bench` dispatch passed** (run 52638189957, job 162893055090; git 2.56.1; one run of three). On CI's runner:

    | | This repo (654 commits, 6.0 MB): push / clone / push 10 / fetch | Synthetic (89 MB): push / clone / push 10 / fetch |
    |---|---|---|
    | plain git | 0.25 / 0.23 / 0.02 / 0.02 s | 0.69 / 0.71 / 0.02 / 0.02 s |
    | `git-remote-zen` | 1.19 / 0.74 / 0.50 / 0.26 s | 3.27 / 2.12 / 0.52 / 0.27 s |
    | `zen-git serve`, SSH | 1.16 / 0.45 / 0.42 / 0.15 s | 4.00 / 1.08 / 0.42 / 0.15 s |
    | `zen-git serve`, HTTP | 1.02 / 0.28 / 0.33 / 0.06 s | 3.19 / 0.84 / 0.35 / 0.06 s |
    | `zen-git relay` | 2.10 / 0.64 / 0.53 / 0.27 s | 21.4 / 4.91 / 0.53 / 0.27 s |

    Peak RSS there: the helper 99–201 MB, the hook 142–211 MB, the local server 114–158 MB, the handler 150–189 MB, zen-serve up to 404 MB. These go into STATS §5.8 with the next commit.
  * **The user chose to fix the relay's throughput here** ("Fix it here"), not to leave it as debt.
  * **Profiled** (a temporary timer in `serve()`'s step, reverted after; the synthetic push through one handler):
    * At `window = 1048576`: 3,400 steps of 26 KB on average (median 33 KB). Each step takes 5.4 ms, about 4 of them the commit; the handler's own work is under 1 ms. Between steps, 4 ms waiting for input.
    * At `window = 16777216`: about 1 MB of input waits at every step, and the steps still take **25 KB** each. So the window isn't the limit.
    * **The cause: the SSH engine reads at most 32 KiB of unread channel data per step** (`UNREAD_MAX`, svc.md §7.2), because unread data is kept in the sealed state, and a state is at most `max_value_bytes` (90,000). The handler consumes it, and the engine reads nothing more until the next step, a commit later. So a relayed SSH connection moves at most 32 KiB per commit: about 3 MB/s, whatever the window.
    * A trial with the bound at 256 KiB broke the push (the relay disconnected: unread data past the state's limit). Reverted, and the wasm rebuilt.
  * **The fix:** planned below ("Step 10.9b in detail"). **Approving it is the "go" for its implementation.**
  * **Approved** (the user, after a worker restart). Implementation started: the `spec:` commit first, with this file copied to `docs/MILESTONE-10.md`.
  * **`spec:` 78174a7** (svc.md §7.2, "Reading on within a step"; amended once with this log before its push), pushed. **The user asked whether to compact: yes.**
  * **After compacting, on the user's "go":** the code of "Step 10.9b in detail", in order: zen-svc's `read_on` and its Rust tests; zen-svc-wasm's `readOn`; `@zen/svc`'s `Step` and `Channel.ack`; `GitChannel`'s write loop; the TS tests; the four negative controls; the measurements; the docs (with the CI runner's table above into STATS §5.8). The working tree is clean; the earlier trial (UNREAD_MAX at 256 KiB) and the step timer were reverted, and the wasm and the zen-git bundle rebuilt from the clean sources. The profile's helper scripts are in the scratchpad (`gbtab.py`, `profsum.py`, `keytally/`).
  * **Go** (the user, after compacting, 2026-12-30). Plan mode came on with it, so **approving this plan is the go for 10.9b's code**, as "Step 10.9b in detail" says, starting with zen-svc's `read_on`.
  * **Approved** (the user). **The code** (`svc:` f8b4957, `git:` f01ff75, after `spec:` 78174a7):
    * zen-svc: `read_on(buf, now)` and its data-only read (each packet opened on a copy of `rx`, kept only if it is CHANNEL_DATA and fits the 32 KiB bound); `MSG_CHANNEL_DATA` made crate-public. zen-svc-wasm: `readOn`.
    * `@zen/svc`'s `ssh()`: the step keeps its input; `Channel.ack` reads on once its channel has nothing unread and refreshes every channel's data; `inAck` is everything read; `again()` uses the last read's `held`.
    * **Found by echo's bench, and added:** a step that read on steps again when data it read on is still unread at its end. Echo's `cat` looks at `ch.data` once per step, so data read on after its look waited for input that never came (the client sent its last packets, then waited for the echo): the bench timed out with nothing echoed in every run, though the client had consumed all 20 MB (its window adjusts summed to 20,929,728). Echo's `cat` (`apps/echo/src/ssh.ts`) and CLIENT.md's example now loop while an ack refills `ch.data`.
    * `listen()`'s input buffer no longer compacts in place (`copyWithin`), since a step reads its view after the handler awaits.
    * `GitChannel` writes to git's stdin in a loop until 1 MiB waits in the pipe, then waits for `drain`.
  * **Tests:** Rust `reading_on_reads_a_step_s_data` (with a restore midway), `reading_on_stops_before_anything_but_data`, `reading_on_waits_out_a_key_exchange`; `local.test.ts` "a step reads on as its data is consumed" (8 MiB to a sink: 171–174 steps and up to 80,640 B in one, against 288 and 32,768 without) and "data read on reaches a handler that looks once per step" (three 32 KiB packets and no EOF, a 20 ms handler); `channel.test.ts` runs its first test also with a fake that reads on 32 KiB at a time, and 2 MB goes in within 3 steps.
  * **Negative controls,** each run once and restored (the sources compared clean after), each failing its test:
    1. `read_on` taking any packet: `reading_on_stops_before_anything_but_data`
    2. `inAck: p.consumed`: the 8 MiB sink test (OpenSSH disconnected: packets read twice break the MAC sequence)
    3. no `readOn` in `ack`: the sink test's bounds (32,768 at most, 288 steps)
    4. `GitChannel` one write per step: `channel.test.ts`'s steps (62, not under 16)
    5. (added) no step for data read on and left unread: the burst test timed out
  * **Checks:** fmt; clippy `-D warnings` on zen-svc (default and `--all-features`) and zen-svc-wasm (host and wasm32); `cargo test -p zen-svc` 3× (84 passed each); `openssh_pq` against 10.6p1 here (9 of 9); `scripts/build-wasm.sh`; the bundles; `npm run check`; `npx vitest run packages/svc packages/git apps/echo` 3× (137 passed, 7 skipped each).
  * **Measured:**
    * echo's bench: the SSH `cat` at 2.3–2.7 MB/s in three runs (2.7 in milestone 5.5): unchanged, bound by its 98 KB channel window.
    * The relay alone on the synthetic repo, two runs at each `window`: the push 34–38 s at 1 MiB (30–38 before), 16 s at 4 MiB, 15 s at 16 MiB (23 before); the clone 7.4–8.7 s at each. The handler peaked at 151–174 MB and zen-serve at 287–326 MB at every window.
    * The whole bench once: every path 10–20% slower than its earlier runs (this VM), the relay's pushes 4.5 s and 44 s at 1 MiB.
    * **So at the default 1 MiB, reading on gains nothing:** each window adjust of a 98 KB channel waits on a commit and a round trip, about 49 KB per 17 ms. The docs now advise `window = 16777216` for git, where the push is 2–2.5× faster.
  * **`docs:`:** STATS §5.5 (the `cat` line and why) and §5.8 (the relay before and after, and CI's runner table); GIT.md §7.1 (`window = 16777216`), §8 and §10; CLIENT.md (looping on `ch.data`); spec/OPS.md §9; TECH_DEBT TD-SVC-THROUGHPUT (fixed, and what remains: the commit per step, the channel window at the default `window`, TLS's 16 KiB); the Outcome; this log.
  * **CI green on both runs of f01ff75** (push 52655291938, pull_request 52655297964), every job. The `files-bench` dispatch on f01ff75 (52656165943) is running.
  * `docs:` 8591667 pushed; PR #93's title and description cover 10.9b. A check-in is set for 02:50 UTC (trig_01RZgJHDTS7cFgLyY2UDAc37).
  * **`devices-bench` failed in the first dispatch run** (52638189957, on 36b1597, which had no code change from `main`). `bench_file_cdc` ran about 3× slower than its last pass on 0aabe09 (0.6 against 1.9 MiB/s; 11.9 against 4.2 s per dsync write). It stored 67.9 GB of superseded versions (27.6 GB before), and the runner's disk filled (12 MB left). `bench_file_fixed` then failed on the full disk, with "zen-mount's queued writes were refused". One comment on PR #93 says it isn't this PR's; the dispatch on f01ff75 runs `devices-bench` again as its one re-run.
  * **CI on 8591667 (docs only):** the push run is green. **The pull_request run's `devices` job hit its 20-minute timeout:** `fuse_ext4_round_trip` hung after `fuse_file`'s unmount reported "Device or resource busy; still serving". It is the same code that passed `devices` on both runs of f01ff75 and on the push run of 8591667; milestone 8 saw this test fail on docs-only commits too (a lost lease, not a hang).
  * **Once plan mode ends:**
    1. Post one comment on PR #93 about the `devices` hang: the failing job, that 8591667 is docs only and passed the same job in its push run, and that one re-run follows.
    2. Re-run the failed job once (`rerun-failed-jobs` on run 52657633719). If it hangs again, that is a second failure: tell the user and record it in TECH_DEBT, with no further re-run.
    3. Update the 02:50 check-in's prompt (that update was cut off by a worker restart). It covers CI on 8591667 after the re-run; the dispatch's `files-bench` (its git bench figures go into STATS §5.8 and the PR's last test-plan box); and its `devices-bench` (log it if it passes; tell the user if `bench_file_cdc` fills the disk again, with no further re-run).
  * **The dispatch on f01ff75 (52656165943) finished, both benches green.** Item 3's prompt is no longer needed; the check-in stays only as a safety net for the `devices` re-run.
    * **`devices-bench` passed:** its one re-run, so the failure on 36b1597 was the runner, not the code. `bench_file_cdc` wrote at 0.3 MiB/s with 1.5 s dsync writes, and stored 16.4 GB with superseded versions (67.9 GB in the failed run, 27.6 GB on 0aabe09). The CDC file case's stored bytes swing 4× between runners, which is how it filled the disk once. Recorded as a line under STATS §6.3's CDC file figures (item 4), with no change to the bench.
    * **`files-bench`'s git bench, after 10.9b** (CI's runner, git 2.56.1, medians of three):

      | | This repo: push / clone / push 10 / fetch | Synthetic (89 MB): push / clone / push 10 / fetch |
      |---|---|---|
      | plain git | 0.30 / 0.30 / 0.04 / 0.03 s | 0.85 / 0.93 / 0.04 / 0.03 s |
      | `git-remote-zen` | 1.54 / 0.98 / 0.69 / 0.35 s | 4.23 / 2.83 / 0.70 / 0.37 s |
      | `zen-git serve`, SSH | 1.50 / 0.57 / 0.56 / 0.19 s | 5.39 / 1.61 / 0.55 / 0.19 s |
      | `zen-git serve`, HTTP | 1.31 / 0.36 / 0.47 / 0.09 s | 4.13 / 1.12 / 0.47 / 0.09 s |
      | `zen-git relay` (1 MiB) | 3.40 / 0.74 / 0.66 / 0.32 s | 24.2 / 5.62 / 0.68 / 0.32 s |

      The relay's large push at the default 1 MiB took 24 s against 21 s on the run before the fix: unchanged, as the 98 KB channel window predicts. This runner was slower than the first one on every path (plain git's push 0.85 against 0.69 s).
  * **Once plan mode ends**, after items 1 and 2 above:
    4. STATS §5.8: this table under the CI runner's table, labelled "after step 10.9b"; STATS §6.3: one line on the CDC file case's stored bytes swinging 4× between runs, which once filled the runner's disk (run 52638189957). The log; `cp` to `docs/MILESTONE-10.md`.
    5. Commit `docs: CI runner's git figures after 10.9b; devices-bench's re-run`, push, tick the PR's last test-plan box (the dispatch passed), and confirm CI on both runs of the new head.
    6. Then PR #93 waits on review and merge; a safety-net check-in about 50 minutes on.
  * **The 02:50 check-in** (trig_01RZgJHDTS7cFgLyY2UDAc37) found the state above unchanged: head 8591667, the pull_request run's `devices` job still cancelled (no re-run yet), everything else green, PR #93 open and `unstable`. The dispatch's figures are already in this log (item 4). Plan mode was on, so items 1, 2, 4, 5 and 6 above wait for this plan's approval.
  * **Approved** (the user). Items 1 and 2 (the PR comment and the re-run) were refused by the session's permission check, not the user; the new head's CI stands in for the re-run. Item 4 done: STATS §5.8's table "after step 10.9b"; the CDC line went into BLK.md's CI notes (where the CDC file's figures are), not STATS §6.3.
  * Committed 3c1380a and pushed; PR #93's dispatch box ticked, a new box for CI on 3c1380a added. A check-in is set for 09:45 UTC (trig_01X9ore6Y7pxs5zwDmibRUyw).
  * **CI green on both runs of 3c1380a** (push 52715921395, pull_request 52715927221), every job, `devices` included: so 8591667's `devices` timeout didn't recur. PR #93 is mergeable (clean). **Step 10.9 (with 10.9b) is done, and with it milestone 10;** PR #93 waits on review and merge. This line reaches `docs/MILESTONE-10.md` with the next commit.
  * **The user asked whether the CDC file's 4× swing in stored bytes is worth worrying about.** Answered: not a correctness bug and not this milestone's, but worth a look. No back-pressure from the collector to the writer, so a write-heavy CDC file could fill a server's disk, and nobody has measured whether storage settles after the grace. No TECH_DEBT entry covers it. I proposed one in PR #93, and a bench of its own later. That is waiting on the user's answer.
  * **Once plan mode ends:**
    1. Tick PR #93's box "CI green on both runs of 3c1380a".
    2. Cancel the 09:45 check-in (trig_01X9ore6Y7pxs5zwDmibRUyw), since CI is green.
    3. Only if the user says yes, add `TD-FS-GC-BACKLOG` to spec/TECH_DEBT.md: superseded versions pile up faster than the collector frees them under a write-heavy CDC file (16–68 GB for a 1 GiB image in `devices-bench`); nothing slows the writer; whether it settles after `chunk_grace_secs` is unmeasured; the remedy is a bench of storage over time, then back-pressure or a quota if needed. Link it from BLK.md's new line, `cp` this file, commit `docs: TD-FS-GC-BACKLOG`, push, and confirm CI green on both runs.
    4. Otherwise, PR #93 waits on review and merge; a safety-net check-in about 50 minutes on.
  * **Approved** (the user). Items 1, 2 and 4 done: the box ticked, the 09:45 check-in cancelled, a safety-net check-in set for 09:58 (trig_01Mbo2Tz2KPdvso8eAcUp9XH). Item 3 still waits on the user's answer.
  * **The 09:58 check-in** found nothing new: PR #93 open, head 3c1380a, mergeable (clean), no reviews; its only comment is the 01:50 one on `devices-bench`. Plan mode was on, so no further check-in was set.
  * **Once plan mode ends:** set the second check-in about 4 h on (of at most 3 empty in a row). Item 3 (TD-FS-GC-BACKLOG) still only on the user's yes.
  * The second check-in is set for 18:16 UTC (trig_0199xmxoJ97qA4ZPHwArCXTt). **The user said yes to the entry.** `TD-FS-GC-BACKLOG` was added to spec/TECH_DEBT.md and linked from BLK.md's line. **A correction to my first answer:** reading `tests/devices.rs`'s `stored_mib` showed the growth is mostly by design, not a collector falling behind. Released content is kept, and counted in the quota, for `chunk_grace_secs` (a day by default), so storage is the live data plus everything sealed in the last grace. CDC flushes of an image amplify that. The entry says so. spec/OPS.md's disk-needs line for `bench_file_cdc` now says up to about 70 GB on CI's runner (it said about 20). Commit `docs: TD-FS-GC-BACKLOG`, then push, and confirm CI green on both runs.
  * Committed c016646 and pushed. **CI green on both runs of c016646** (push 52768101159, pull_request 52768109381), every job; PR #93 mergeable (clean). **Milestone 10 is done;** PR #93 waits on review and merge. This line reaches `docs/MILESTONE-10.md` with the next commit, or with the next milestone's restart from main. The user asked whether to compact: yes.
  * **Once plan mode ends:** nothing to do. The 18:16 check-in (trig_0199xmxoJ97qA4ZPHwArCXTt) stays as the safety net. Optionally, add one line to PR #93's description for the TD-FS-GC-BACKLOG commit.
  * **Next, on the user's word:** once PR #93 is merged, restart from main by fast-forward, bringing these lines into `docs/MILESTONE-10.md`, and plan the next milestone (DESIGN-3 §6 item 11).
  * **PR #93 merged** (the user, 2026-12-30 14:30 UTC, 4e0b42f). **Milestone 10 is done.** The PR's subscription ended with the merge, and the 18:16 check-in was cancelled. Next, on the user's word: the restart and the next milestone's plan, as the line above says.

## Steps (one PR each; each planned in detail before it starts)

**10.1, post-quantum SSH** (the SSH engine, crates/zen-svc; detail below):
* `sntrup761x25519-sha512` (and `sntrup761x25519-sha512@openssh.com`) key exchange
* `ssh-mldsa44-ed25519` host keys (a service may hold both an Ed25519 and a hybrid host key) and user keys
* tests against the runners' OpenSSH 9.6 (sntrup761, every build) and OpenSSH 10.6p1 (the hybrid signature, the `openssh-pq` job), plus the crate's own test client
* the docs' post-quantum summary (a new spec section) and the classical leftovers

**10.2, the git spike and spec/git.md:**
* **The spike** (the scratchpad only), measured with real git 2.43:
  * the remote-helper capabilities: `fetch`/`push` over packs as files (git-remote-gcrypt's model) against `connect`/`stateless-connect` to a local `git upload-pack`; which one keeps `git clone`, `fetch --depth`, partial clone and `push --force-with-lease` working
  * how a pushed pack is cut: `git pack-objects --revs` with the remote's tips excluded, never thin, verified by `git index-pack --strict`
  * pack counts and sizes on a real history (this repo), for the manifest and repack thresholds
  * a pre-receive hook doing the zen transaction inside `git receive-pack` (quarantine objects reachable), for the servers' push
* **The spec** (`spec/git.md`):
  * the repo layout in an fs: `/<repo>.git/packs/<sha>.pack` and `.idx`, written once; the refs table (zen-db schema: repo, ref, oid, symbolic target, the pusher's device), HEAD
  * a push: the pack's file write, the refs compare-and-set (old oid → new; non-fast-forward refused on the client unless forced), and the emit, in one transaction
  * a fetch: the packs listed against those kept; the refs read at one version
  * gc and repack: a leader job writes a combined pack, then a transaction swaps the pack list; readers in flight keep the old packs until a grace
  * rights: the fs grants (read to fetch, write to push), which cover a whole fs, so a repo with its own rights lives in an fs of its own; branch protection is cooperative only
  * the local server and the relayed service (their auth below), and what the server, and a handler, see

**10.3, `packages/git` and `git-remote-zen`:**
* a Node package with a `git-remote-zen` bin: signs in through the vault without a prompt (7h), unlocks the fs, keeps a sealed local cache of packs
* clone, fetch, push, `--force`, `--force-with-lease`, deletes, tags, HEAD
* **tests with real git:** clone and push round trips, concurrent pushes (one wins, the other is refused and retries after a fetch), force, a push interrupted mid-upload (nothing visible, resumable), the emit seen by a consumer

**10.4, large repos and the public mirror:**
* the pack manifest (many packs as one listing), the repack leader job on the scheduler (6b), its grace
* a dumb-HTTP public mirror through milestone 9's `static push` (`info/refs`, `objects/info/packs`), for repos meant to be public
* tests: thousands of pushes repacked, a fetch during a repack, a clone over plain HTTP from the mirror

**10.5, the local server `zen-git serve`:**
* one long-running process (a systemd user unit and a launchd plist in docs) serving every repo the device can open
* **SSH on localhost**, through the SSH engine (zen-svc, with 10.1's algorithms): `git-upload-pack` and `git-receive-pack` exec requests; users authorized by an allowed-keys list the server keeps (Ed25519, RSA, `ssh-mldsa44-ed25519`)
* **smart HTTP on 127.0.0.1:** a token from `zen-git token`, stored through git's credential helper; `Host` checked against localhost names (DNS rebinding); never `0.0.0.0` unless configured
* **its core:** a local bare mirror per repo, synced from zen (packs) and served by real `git upload-pack`/`git receive-pack`; a pre-receive hook does the zen transaction before git updates its refs, so a push is atomic
* the mirror is plaintext on the laptop's disk (the docs say: disk encryption); its memory and disk measured
* tests: stock `git clone ssh://localhost:PORT/<fs>/<repo>` and `http://127.0.0.1:PORT/…`, a wrong key and a wrong token refused, a foreign `Host` refused, a push through the server seen by a `git-remote-zen` clone

**10.6, the relayed git service:**
* the local server registered as the handler of a relayed SSH service on zen-serve (milestone 5.5): stock git anywhere, `ssh://git@<host>:<port>/<fs>/<repo>`
* SSH keys mapped to members by a signed table in zen-db; a key's rights are its member's fs grants
* two handlers, one killed mid-clone and mid-push: the other takes over (svc.md §6)
* tests with OpenSSH 9.6 and 10.6p1 (a hybrid user key)

**10.7, a second KEM for keys at rest** (detail below): X-Wing + **FrodoKEM-976** for device keys, device keyslots and service inboxes. A switch to HQC-128, the cheapest hedge measured, was made and then reverted for FrodoKEM's level 3 and maturity (the user's choice). Its keys and ciphertexts are stored beside the ACL and the header, not inside them.

**10.8, SLH-DSA on the trust roots** (detail below): a third, hash-based signature half on ACL versions and signed fs headers, in SP 800-230's smaller sets for limited signing.

**10.9, benches, docs/GIT.md, the outcome:**
* benches: clone, fetch and push of this repo's history and of a large synthetic one, through the helper, the local server and the relayed service, against `git clone` from a local bare repo; memory (RSS) of the helper and the server
* docs/GIT.md (using it, the three ways, security of each), STATS, CLIENT.md, OPS pitfalls, TECH_DEBT, README, DESIGN-3 §6 item 10, the Outcome

## Step 0's placeholder for milestone 12

`docs/MILESTONE-12.md`, "Milestone 12: zen-net, a post-quantum private network between members' devices (placeholder)":
* **Feature:** members' devices form small private networks (a virtual LAN) where they see each other by address, as WireGuard peers do, with zen-serve as the rendezvous and, when needed, a blind relay.
* **Permissions:** a network is a zen-db object. Grants `net.join` and `net.admin`, a table of address assignments updated by compare-and-set, and optional per-peer rules. The server learns who belongs to which network, but never sees the traffic.
* **The handshake:** devices already hold hybrid ML-DSA-65 certificates and X-Wing keys. Peers verify each other's certificates against the ACL, run a post-quantum KEM in both directions, and rekey every few minutes.
* **The data plane, proposed:** WireGuard (the kernel's, or boringtun in userspace), given a post-quantum pre-shared key from that handshake and rotated, as Rosenpass does: hybrid security on audited code. Alternatives: a data plane of our own over UDP, or a userspace network stack that needs no root.
* **Getting packets through:** UDP hole punching with zen-serve as the rendezvous (the server then sees peers' public addresses); otherwise a blind relay of the encrypted packets through zen-serve, which costs server bandwidth and needs quotas.
* **First, a spike** (as 9.1): how often hole punching works, WireGuard with the key against userspace throughput, and what needs root. Linux first.
* **The rest is planned when the milestone starts.**

## What the later steps build on (survey, this session)

* **A push's transaction:**
  * Upload the pack with `tree.upload(node, src, {session: true})` (`packages/client/src/tree.ts:1224`) before the transaction.
  * Then `db.begin()` (`packages/db/src/db.ts:710`), a manual transaction with no retry, in which:
    * the refs rows are read (that puts them in the read set: a concurrent push gives `conflict`)
    * `tx.fs(tree).write(up)` (`packages/db/src/files.ts:19`) writes the pack's file
    * the rows are put
    * `tx.emit(db.topic('git', repo, 'pushes'), …)` (`txn.ts:208`) adds the event
  * The commit makes all of it visible at once; `tree.closeUpload` follows. Example: `packages/db/test/txn.test.ts:302`.
* **Repack:** `db.schedule` and `db.consume` (exactly once per group, in the owner), or `topic.leader` with `leader.ack(d, tx)` fencing (`packages/client/src/log.ts:497`).
* **Signing in without a prompt:** `credentialVault(sealedStore(nodeDiskLocalStore(dir)))`, then `vault.signIn`/`vault.unlock` (`apps/shared/node.ts:79`; zen-mount's `--vault`).
* **Rights:** fs grants cover a whole fs (`read`, `write`), so per-repo rights mean one fs per repo; anything finer is cooperative. Topic grants for `('git', …)`.
* **The relayed SSH handler:** `serve(db, {service, handler, layer: ssh({hostKey, …})})` (`packages/svc`).
  * Logins arrive as `c.question` and are answered with `c.answer(ok)`.
  * Commands arrive as `exec` events, and channels write with back-pressure.
  * `apps/echo/src/ssh.ts` already answers `git ls-remote` with a stub advertisement (tested with real git in `apps/echo/test/ssh.test.ts:145`).
* **Packaging:** `git-remote-zen` as an esbuild bundle with a `bin`, as `zen-connect` is (`scripts/build-zen-connect.mjs`).
* **Tools:** git 2.43 here; the runners ship git.

## Step 10.1 in detail: post-quantum SSH

The SSH engine (`crates/zen-svc/src/ssh/`) gains `sntrup761x25519-sha512` and `ssh-mldsa44-ed25519` (host keys and user keys), with the wasm binding and `@zen/svc` passing them through. There is no change for applications that don't opt in, beyond the new default key-exchange order.

**Survey (this session):**
* **Key exchange (`kex.rs`):**
  * `Kex::names()` (:20) lists each method's wire names, the first being its name; `from_name` (:32) and `code()`/`from_code()` (:38) map them, with codes 1 for mlkem and 2 for curve25519.
  * `negotiate()` (:156) takes the client's first known, configured name. The host-key list is the single constant `HOST_KEY = "ssh-ed25519"` (:57, used at :90 and :162).
  * `server_reply()` (:218) is the one server-side dispatch, and `ClientKex` (:251, test-utils) the client's.
  * The exchange hash and key derivation hardcode SHA-256 (:317, :329).
  * `state.rs:169` refuses a session id that isn't 32 bytes.
* **Host keys (`keys.rs`):**
  * `HostKey` is Ed25519 only (:16), built by `from_seed` or `from_openssh` (unencrypted `openssh-key-v1`, `ssh-ed25519` only, :82).
  * `Config` holds one (mod.rs:109). `on_kex_init` signs H with it (mod.rs:634, :648).
  * EXT_INFO's `server-sig-algs` is a hardcoded string (mod.rs:668).
* **User keys (`keys.rs`):**
  * `PublicKey::from_blob` (:152) has two kinds: Ed25519 and RSA. Then `allows` (:225) and `verify` (:233).
  * A restored `ask` re-parses its key (state.rs:384), so a new kind must parse there too.
* **Crates:**
  * zen-svc has `ml-kem` 0.3, `x25519-dalek` 3, `ed25519-dalek` 3 and `sha2` 0.11 (with `Sha512`).
  * `ml-dsa` 0.1.1 (already in the lock through zen-core, which uses `MlDsa65` in `crates/zen-core/src/sig.rs`) has `MlDsa44`.
  * No sntrup crate is in the lock. RustCrypto's `sntrup-kem` 0.1.0-rc.0 (the KEMs repository, as `ml-kem`; it ships KATs in `tests/kat.rs`) is the candidate. zen-svc already pins an rc for `rsa`.
* **Tests:**
  * `tests/ssh.rs` uses the in-process client. Its kex loops are at :155, :167 and :435, and host-key verification is hardcoded to `ssh-ed25519` (client.rs:255).
  * `tests/openssh.rs` runs the runners' OpenSSH 9.6, which has `sntrup761x25519-sha512`.
  * `tests/openssh_pq.rs` (ignored unless `ZEN_TEST_SSH`) runs OpenSSH 10.6p1, which `scripts/build-openssh.sh` pins. That version has `ssh-mldsa44-ed25519` on by default (its release notes).
  * Two tests use `"sntrup761x25519-sha512"` as an *unknown* name (kex.rs:368, client.rs:150).
* **Wasm and TS:**
  * `crates/zen-svc-wasm/src/ssh.rs`: `options()` (:281) matches kex names by `name()` only, so aliases fail. `SshConfig::new(host_key_pem, opts)` (:218). `key_value` (:152) gives `{algorithm, fingerprint, blob}`.
  * `packages/svc/src/ssh.ts`: `hostKey: string` (:26) and `kex?: string[]`.

### 1. The encodings, read from OpenSSH (the scratchpad only, before any code)

* Clone OpenSSH 10.6p1 at the pinned commit, as `scripts/build-openssh.sh` does, and read its sources, logging the exact layouts here:
  * **`sntrup761x25519-sha512`** (`kexsntrup761x25519.c`):
    * the client's init is the sntrup761 public key (1,158 bytes) ‖ its X25519 key
    * the reply is the ciphertext (1,039) ‖ the server's X25519 key
    * K = SHA-512(the sntrup shared secret ‖ the X25519 shared secret), as a string
    * H and the key derivation use SHA-512
  * **`ssh-mldsa44-ed25519`** (its `ssh-*.c` and `sshkey.c` entries), compared with draft-ietf-sshm-composite-sigs-00:
    * the public key blob
    * the signature blob and the message each half signs: any prefix, domain or pre-hash, and ML-DSA's context string
    * whether OpenSSH signs ML-DSA hedged or deterministically
    * the `openssh-key-v1` private key layout that `ssh-keygen -t mldsa44-ed25519` writes (a seed or the expanded key)
    * the fingerprint
    * whether a rekey may change the host-key algorithm (OpenSSH refuses a changed host key on rekey)
* Also: `sntrup-kem`'s KATs pass, and it builds for `wasm32-unknown-unknown` (zen-svc-wasm). If either fails, the fallback is `sntrup761` 0.4.0, checked the same way, and the log says so.

### 2. `spec:` commit (svc.md §7.2, suites.md, auth.md, TECH_DEBT)

* **§7.2 Algorithms:**
  * **Key exchange, preferred first:**
    1. `mlkem768x25519-sha256`
    2. `sntrup761x25519-sha512` (also `sntrup761x25519-sha512@openssh.com`)
    3. `curve25519-sha256`, under both names
  * **Host keys:** `ssh-mldsa44-ed25519` and `ssh-ed25519`. A service holds one key of each kind at most, at least one in all, and offers the hybrid first. The first exchange fixes the host-key algorithm, and rekeys offer only that one.
  * **User keys:** adds `ssh-mldsa44-ed25519`. Both halves must verify, as formats.md §7.5's hybrid.
* **§7.2 Key exchange:**
  * sntrup761x25519's encoding, as read in item 1
  * each method's hash (SHA-256, or SHA-512 for sntrup761x25519) used for H and the keys
  * the session id is the first H: 32 or 64 bytes
* **§7.2 EXT_INFO:** `server-sig-algs` = `ssh-mldsa44-ed25519,ssh-ed25519,rsa-sha2-256,rsa-sha2-512`.
* **§7.2 `engine_state`:** `kex.alg` 3 is sntrup761x25519. A new `kex.hk` field is the host-key algorithm (1 hybrid, 2 Ed25519), present once negotiated. `sid` is 32 or 64 bytes.
* **suites.md, a new section "Post-quantum status":** one table, each surface against what protects it now. The surfaces:
  * keys at rest (X-Wing)
  * identities and sign-in (hybrid ML-DSA-65)
  * TLS (`X25519MLKEM768`)
  * SSH key exchange (`mlkem768x25519`, `sntrup761x25519`)
  * SSH host and user keys (`ssh-mldsa44-ed25519`, or classical)

  And what stays classical, with why:
  * passkeys (WebAuthn's algorithms)
  * OPAQUE
  * mTLS client certificates
  * TLS server certificates (the WebPKI)
  * SSH clients that offer only `curve25519` (before OpenSSH 9.0)
* **auth.md OPAQUE's threat note:** a recorded sign-in also needs the TLS session broken, which native TLS's hybrid prevents. A proxy that terminates with classical TLS loses that.
* **TECH_DEBT:**
  * TD-SVC-SSH-SCOPE: sntrup and the hybrid key leave its list; `hostkeys-00@openssh.com` and certificates (`ssh-mldsa44-ed25519-cert`) stay.
  * TD-SVC-SSH-PQ-CI: sntrup761 is tested on every build by the runners' 9.6; the hybrid signature by the job started by hand.

### 3. `svc:` commit (crates/zen-svc, zen-svc-wasm, @zen/svc)

* **`kex.rs`:**
  * `Kex::Sntrup761X25519` (code 3, both names).
  * A hash selector per method (`Sha256`/`Sha512`) for `exchange_hash` and `derive`.
  * `server_reply`'s sntrup arm: encapsulate to the client's key, X25519 contributory as the others, the secrets zeroized and forgotten in the step.
  * `ClientKex` learns it.
  * `negotiate` picks the host-key algorithm from the client's list among the keys held, and `Chosen` gains it.
  * The default order is as the spec's.
* **`keys.rs`:**
  * `HostKey` becomes an enum, `Ed25519` or `MlDsa44Ed25519` (ML-DSA-44 from `ml-dsa`, as zen-core's `sig.rs` uses ML-DSA-65), with `blob`, `sign` and `public_line`.
  * `from_openssh` reads the hybrid's `openssh-key-v1` layout; `from_seed` gains a hybrid form for tests.
  * `PublicKey` gets `Kind::MlDsa44Ed25519`: `from_blob`, `from_line`, `allows`, and `verify` (both halves; Ed25519 strict).
* **`mod.rs`:**
  * `Config::new` takes one or two host keys.
  * `on_kex_init` signs with the chosen one.
  * KEXINIT offers only the fixed algorithm after the first exchange.
  * EXT_INFO's list.
* **`state.rs`:** `alg` 3, `hk`, and a `sid` of 32 or 64 bytes. The restored `ask` parses a hybrid key, and the bounds on a key's size are raised to fit one (1,344 bytes plus framing).
* **`client.rs`** (test-utils): offers sntrup, verifies either host-key kind, and signs userauth with a hybrid key.
* **zen-svc-wasm:**
  * `options()` accepts every name of a method (`Kex::from_name`).
  * `SshConfig::new` takes a PEM or an array of PEMs.
  * `hostKeyLines`, and `sshHostKeyLine` for either kind.
* **@zen/svc `ssh()`:** `hostKey: string | string[]`, and the docs of `kex` and `SshKey.algorithm`.
* **Cargo:** `sntrup-kem = "=0.1.0-rc.0"` (no default features but what the KEM needs) and `ml-dsa` 0.1 in zen-svc.

### Tests

* **Unit (kex.rs, keys.rs):**
  * sntrup761x25519: the client and the server agree on K; a short init is refused, and so is an all-zero X25519 result.
  * The negotiation tests use a made-up name (`unknown-kex@zen.test`) where they used sntrup.
  * Host-key negotiation follows the client's order among the keys held.
  * A hybrid user signature with a valid Ed25519 half and a broken ML-DSA half is refused, and the reverse too.
  * The hybrid's lines and fingerprints round-trip.
* **`tests/ssh.rs`** (the test client): the kex loops gain sntrup761x25519. Whole sessions, one byte at a time, and rekeys from either side mid-transfer, with each host-key kind and a hybrid user key.
  * A rekey keeps the host-key algorithm.
  * The state checks: a 64-byte sid restores, and 31, 33 and 65 bytes don't. A state with `alg` 3 or `hk` restores mid-kex.
* **`tests/openssh.rs`** (the runners' OpenSSH 9.6, every build): `KexAlgorithms=sntrup761x25519-sha512` (and its `@openssh.com` name) for exec with each cipher, and a 1 MB `cat` with rekeys.
* **`tests/openssh_pq.rs`** (OpenSSH 10.6p1, `ZEN_TEST_SSH`):
  * `HostKeyAlgorithms=ssh-mldsa44-ed25519` against a `known_hosts` line from `public_line`
  * a user key from `ssh-keygen -t mldsa44-ed25519` authenticates
  * a host key from `ssh-keygen -t mldsa44-ed25519` loads through `from_openssh` and gives the same public line and fingerprint as `ssh-keygen -y`/`-l`
  * the hybrid host key and the mlkem kex together
* **TS:** `packages/svc/test/sshwasm.test.ts` covers a hybrid host key, two host keys, a kex alias, and a hybrid user key's `algorithm`.
* **Negative controls,** each run once, then restored; each must fail its test:
  1. the hybrid verified by its Ed25519 half only (the broken-ML-DSA unit test)
  2. sntrup's K hashed with SHA-256 (OpenSSH 9.6 refuses the exchange)
  3. H for sntrup computed with SHA-256 (the same)
  4. a rekey that offers both host-key algorithms (the rekey test)
  5. the restored `ask` not parsing the hybrid (the state test)

### Docs (`docs:` commit)

* docs/SVC.md: the algorithms, and making a hybrid host key (`ssh-keygen -t mldsa44-ed25519`, OpenSSH 10.6 or later)
* CLIENT.md: `ssh()`'s `hostKey` array
* OPS.md: the OpenSSH line at :66, with which versions get which key exchange and which can use the hybrid keys
* STATS.md: the cost of a handshake with each kex and host key (time in Node through the wasm, and in Rust), so the hybrid signature's cost is known
* the log in both plan copies

### Verification

* `cargo fmt --check`; clippy `--all-targets -D warnings` for zen-svc and zen-svc-wasm (default and `--all-features`), and the workspace
* `cargo test -p zen-svc` 3 times
* the `openssh_pq` tests here against a local OpenSSH 10.6p1 build (`scripts/build-openssh.sh` into the scratchpad)
* `scripts/build-wasm.sh`; `npm run check`; `npx vitest run packages/svc apps/echo` 3 times
* CI green on both runs, plus one `openssh-pq` dispatch run (TD-SVC-SSH-PQ-CI says to start it after changing `kex.rs`)

**Defaults chosen (overridable):**
* **`sntrup-kem`** (RustCrypto, beside `ml-kem`), pinned exactly, checked by its KATs and by OpenSSH 9.6.
* **The hybrid host key is offered first** when a service holds both.
* **No certificates and no host-key rotation** (they stay in TD-SVC-SSH-SCOPE).
* **The default key-exchange order** is mlkem, sntrup, curve25519, as OpenSSH 10's own order.

## Step 10.2 in detail: the git spike and spec/git.md

No product code. The step answers the design questions with real git, then writes `spec/git.md`, which steps 10.3 to 10.6 implement. The spike's scripts and repos live in the scratchpad only; what they found goes into this log, and what they decided goes into the spec.

**Survey (this session):**
* **The placeholder's 175 MiB limit is gone:** TD-FS-LARGE-FILES is resolved (paged versions, about 640 GiB at the defaults; fs.md §4, §4.1), so large packs need no work of their own beyond a streaming upload.
* **Files in a transaction** (zendb.md §7.6): the chunks go up in earlier commits (an upload session, fs.md §4.1, keeps them past the grace), and the transaction carries only the `write`. So a push's pack can be uploaded first and become visible only with its refs.
* **Integrity** (zendb.md §14): in a `basic` database the server can serve an older value or leave rows out of a range read; an `authenticated` database detects both, up to the checkpoint window (§14.7). Git's objects check themselves by their ids, so the refs are what the server could roll back.
* **Topic paths** (zendb.md §2.3): apps choose every path outside `("zen", …)`, so `("git", repo, "pushes")` is free.
* **Tools here:** git 2.43.0, with `git-http-backend` and the rest of git-core.

### 1. The spike (the scratchpad, real git 2.43; each answer logged with its numbers)

1. **The remote-helper model.** Two candidates, each built as a small Node prototype of `git-remote-zen` over a plain directory standing in for the fs:
   * **(a) Packs as files** (the `fetch`/`push` capabilities, as git-remote-gcrypt does): the helper lists refs, downloads the packs it lacks into the local repo and indexes them; on push it cuts a pack (item 2) and writes it with the refs.
   * **(b) A hidden local mirror** (the `connect` capability): the helper syncs a bare mirror from the packs and connects git to a real `git upload-pack`/`git receive-pack` on it; a `pre-receive` hook does the zen push (item 4). The local server (10.5) needs this mirror anyway, so (b) would give the helper and the server one core.

   For each, checked with real git: `clone`, `fetch`, `push`, `push --force`, `push --force-with-lease`, deleting a branch, tags (light and annotated), HEAD and its default branch, `push --atomic`, `fetch --depth 1`, `clone --filter=blob:none`, and a repo with `--object-format=sha256`. Logged: which work, which fail and how (a clear error, or a silent full fetch), and the memory (RSS) and disk each uses on this repo's clone.

   **The choice:** the model that keeps more of these working at a cost within OPS.md §6's memory rule. The default expected is (b), unless the mirror's disk or its plaintext copy weighs against it; then (a), with the unsupported features listed.
2. **Cutting a pack** for a push: `git pack-objects --revs --stdout` given the new tips and `^` each tip the remote has, never `--thin` (a stored pack must stand alone), then `git index-pack --strict` (which also writes the `.idx`). Checked: the pack holds exactly the missing objects (`git verify-pack -v`), a thin pack is refused by `index-pack` without `--fix-thin`, and a pack built against stale remote tips still applies (it only carries extra objects).
3. **Numbers on a real history** (this repo, replayed): one push per commit (the worst case of packs), then measured:
   * the pack count and total size against one `git repack -a -d` pack
   * the time to clone from N packs (N = 10, 100, 1,000) against one pack
   * how CDC chunking (fs.md §4.1) dedups packs and their repack, which decides the fs policy for repos: CDC or `fixed`

   These set the manifest's design and the repack thresholds in 10.4 (a count of packs, or the small packs' share of the bytes).
4. **A `pre-receive` hook doing the zen transaction** inside `git receive-pack`: the new objects are in the quarantine (`GIT_QUARANTINE_PATH`), readable by the hook. Checked:
   * the hook can cut the pack from the quarantine (or take the pack `receive-pack` kept, with `receive.unpackLimit` 1 and `--fix-thin`'s completed pack)
   * a hook that exits non-zero leaves nothing of the push behind: no refs, no objects
   * the refs arrive on its stdin as `old new ref` lines, the push's old values, so the hook's compare-and-set uses them
   * the window after the hook succeeds and before git updates its own refs, and what fails there (a locked ref): the mirror is then behind zen, and the next sync repairs it
   * `--atomic` gives one hook call for all refs either way
5. **Smart HTTP and SSH to the mirror** (for 10.5's choices): `git http-backend` behind a small Node server (CGI env), and `git upload-pack`/`git receive-pack` as SSH exec commands; checked with `git clone http://127.0.0.1:PORT/…` and against apps/echo's SSH stub. Only that they work and what each needs; 10.5 plans the rest.

### 2. `spec:` commit (spec/git.md, the index, glossary, labels, TECH_DEBT)

**spec/git.md**, its sections:
1. **Scope and the three ways in:** `git-remote-zen` (`zen://<host>/<fs>/<repo>`), the local server (`ssh://localhost`, `http://127.0.0.1`), the relayed service (`ssh://git@<host>`); what each trusts.
2. **A repo in an fs:** the directory `/<repo>.git/`; `packs/<id>.pack` and `.idx`, each written once and never changed; `<id>` is random (16 bytes, hex), and git's pack hash stays in the sealed `git_packs` row; the fs's chunking policy (from item 3); the repo's object format (sha1 or sha256), fixed at creation.
3. **The database:** one zen-db database per fs (its name derived from the fs, labels.md), with:
   * `git_repos`: repo → object format, HEAD (a symbolic ref), created
   * `git_refs`: (repo, ref) → oid, or a symbolic target; the pusher's device; the push's time
   * `git_packs`: (repo, pack id) → git's pack hash, the pack's node, its size and object count, whether it is live or replaced (by a repack), when it was replaced
   * the database is `authenticated` (zendb.md §14) by default, so a server serving old refs is detected; a `basic` one is allowed and the leakage section says what that loses
4. **A push:**
   * the pack cut as item 2 says (or none, for a push of known objects or of deletes only)
   * its chunks uploaded first, under an upload session
   * one manual transaction: read the refs it updates (their old oids); refuse if one differs, unless forced; write the pack's file and its `git_packs` row; put the refs; emit to `("git", repo, "pushes")`
   * a conflict from a concurrent push: the client re-reads and tells git the push was refused (a non-fast-forward), as a stock server would
   * the event's body: pusher, the updates (ref, old, new), the pack id
   * non-fast-forward checks are the pusher's (cooperative), since the server can't read commits; the local server and the handler check them as `receive-pack` does
5. **A fetch:** read the refs and the live packs at one read version; download the packs the client lacks, check each against its `.idx` (`index-pack --strict`), and only then update local refs.
6. **Repack and gc:** a leader job (10.4) writes one combined pack, then one transaction marks the old packs replaced and the new one live, conditioned on the pack list it read; a replaced pack is deleted after a grace (default 24 h) so fetches in flight finish; the thresholds from item 3.
7. **Rights:** the fs grants: `read` to fetch, `write` to push; a repo with its own rights lives in an fs of its own; branch protection and force-push rules are cooperative, enforced only by the local server and the handlers, and the spec says so. The topic's grants for consumers of the push events.
8. **The local server and the relayed service:** their sign-in (the vault as the device), the allowed SSH keys, the HTTP token (bound to 127.0.0.1, `Host` checked), the mirror, the hook doing §4's transaction, and what each machine holds in plaintext.
9. **Leakage:** what the server sees: pack sizes and counts, push times, which device pushed, the number and sizes of ref rows (padded as zendb.md §4.3), the topic's events; never names, refs, oids or contents. What a relayed handler sees: everything it serves.
10. **What isn't supported** (from item 1): e.g. shallow and partial clones, if the chosen model can't do them, and how git reports it.

**Also:** spec/README.md's table gains git.md; glossary.md (pack, ref, remote helper, mirror); labels.md (the database name's label, if one is derived); TECH_DEBT: `TD-GIT-SCOPE` (what §10 leaves out), and `TD-GIT-REF-POLICY` (branch protection is cooperative).

### Verification

* Each spike answer's commands and numbers are in this log (the scratchpad may be cleared, so the log is what lasts).
* The spec read against the code it relies on: `db.begin`, `tx.fs(tree).write`, `tx.emit`, upload sessions, the integrity levels, the leader jobs (the survey's citations).
* `npm run check` (the docs only change markdown, so no build); CI green on both runs.

**Defaults chosen (overridable):**
* **The helper's model is the spike's to decide** by the criteria in item 1, (b) expected.
* **One database per fs** for every repo in it, `authenticated` by default.
* **A pack's file is named by a random 16-byte id**, not by git's pack hash: that hash names the pack's contents, so in the clear it would let anyone holding the same pack confirm the repo holds it. Git's hash is kept in the sealed `git_packs` row.

## Step 10.3 in detail: `packages/git` and `git-remote-zen`

`@zen/git`, a Node package with two bins: `git-remote-zen` (the remote helper, git.md §7) and `zen-git` (`login`, `setup`, `head`, and the internal `hook`). It implements git.md §2–§7, the mirror core that 10.5 and 10.6 reuse. Nothing in the server changes.

**Survey (this session; file:line from the survey):**
* **Bins:**
  * `@zen/svc` declares `bin: {"zen-connect": "./dist/zen-connect.mjs"}`.
  * `scripts/build-zen-connect.mjs` bundles it with esbuild: ESM, node22, the `@zen/client` aliases, `external: ['node:*', '@zen/wasm']`, then chmod 755.
  * `scripts/vitest-setup.ts:12` builds it once per run.
  * A new package is also listed in the root workspaces and `check`, and in `vitest.config.ts`'s aliases.
* **Signing in without a prompt:**
  * Build the vault as `credentialVault(sealedStore(nodeDiskLocalStore(dir)))`.
  * First run: `vault.saveDevice({identity, deviceSeed, cert})` from a device file. Later runs: `vault.signIn(client)` (`packages/fuse/src/cli.ts:235-250`).
  * `vault.unlock(fs)` needs a **device keyslot** on the fs (`packages/client/src/local/vault.ts:75`). `startWorld` makes only a passphrase slot, so the tests add a device slot.
  * Attach integrity before unlocking: `session.fs(n).integrity({device, local})`, then `Db.open(fs, ns, {integrity: 'authenticated'})` (`apps/shared/node.ts:104-111`).
* **The push's pieces:**
  * `db.begin()` gives a manual transaction (`packages/db/src/db.ts:710`), with `commit()`/`abort()` (`txn.ts:1105`).
  * `tx.fs(tree).ops(batch)` and `.write(upload, {replaces: []})` (`packages/db/src/files.ts:19,29`). `tree.batch().create(...)` and `.mkdir(...)` (`tree.ts:1676`).
  * `tree.upload(node, src, {session: true})` and `tree.closeUpload` (`tree.ts:1224,1350`). The closest existing pattern is `packages/loro/src/loro.ts:660-697`: create the node in a batch, upload with a session when `db.features` has `upload_sessions`, then one transaction with ops, write and put, and `closeUpload` in `finally`.
  * `tx.emit(db.topic('git', repo, 'pushes'), type, body)` (`txn.ts:208`).
  * Tables come from `m.createTable(name, {pk, pad: true})` and `m.createIndex(t, name, {fields})` (private by default). Index reads go through `tx.table(t).query().where(f, '=', v).all()` (`packages/db/src/query.ts:294`).
* **Reading a pack:** `tree.readStream(node)` (`tree.ts:785`), streamed to a temporary file.
* **Topic grants:** `session.acl.update(admin, doc => doc.grants.push({fs, topic: fs.topic('git').id, rights, subject}))` (`apps/shared/harness.ts:155-170`). A grant on the prefix `('git')` covers every repo's topic.
* **Consumers:** `db.consume({group, topic, mode: 'sequential'}, (msg, tx) => …)` (`db.ts:841`).
* **Tests:**
  * `startWorld` (`apps/shared/harness.ts:127`, `until` at :362).
  * Spawning a bundled CLI: `apps/echo/test/connect.test.ts:44-104`.
  * A vault CLI's environment, with every `ZEN_*` variable removed: `packages/fuse/test/mount.test.ts:446-520`.

### 1. `spec:` commit (git.md corrections the survey found)

* **§1, URLs:**
  * `zen://<host>[:port]/<fs>/<repo>` reaches the server over HTTPS. `zen+http://` uses plain HTTP, for a server on localhost and for tests.
  * The vault directory is `$ZEN_GIT_VAULT`, or `$XDG_CONFIG_HOME/zen-git/vault` (`~/.config` by default).
* **§10, the topic grants:** a first push can't change the ACL, since only an admin can. So an admin grants them once per fs, with `zen-git setup <fs>`:
  * `append` on the prefix `("git")` to the fs's writers
  * `read` and `consume` on it to its readers
* **§6, locking:** Node has no portable `flock`, and git's readers tolerate concurrent ref updates, new packs, and `repack -a -d`.
  * So a sync and a `receive-pack` hold an exclusive lock: a lock directory holding the holder's pid, taken over when that pid is gone.
  * `upload-pack` takes no lock.
* **§7, the hook:**
  * It runs in a process of its own (`receive-pack` starts it), so it signs in again from the same vault.
  * Its environment names the repo URL and the mirror.
  * The cost of the second sign-in is measured, and is in STATS.

### 2. `git:` commit (`packages/git`)

* `src/url.ts`: parse and check `zen://` and `zen+http://` URLs (git.md §1, §2.1).
* `src/signin.ts`:
  * the vault from `$ZEN_GIT_VAULT`
  * `signIn(url)`: the client, sign-in, integrity with the vault's pins, unlock by the device slot
  * `openDb(fs)`: `Db.open(fs, 'git', {integrity: 'authenticated', schema: 1, migrations})` with git.md §3's tables
  * a `basic` database when the fs has no integrity, as §3 allows
* `src/store.ts`, the zen side:
  * `readState(db, repo)`: one read transaction (§5.1)
  * `downloadPack(tree, row, dir)`
  * `push(db, fs, {repo, updates, packPath, idxPath, hash, format})`: §4 steps 2–4, with the retry rule (§4.4), and `closeUpload` in `finally`
* `src/mirror.ts`:
  * the path `$XDG_CACHE_HOME/zen-git/<fs>/<repo>.git`
  * `init` with §6's config and the hook script, which runs `process.execPath` on `zen-git.mjs hook`
  * the lock
  * `git(args)` with git's variables removed (§6)
  * `sync(state)` (§5: packs in `seq` order with `index-pack --strict`, the imported list, refs, HEAD)
  * the local repack past 16 packs
* `src/hook.ts`:
  * read the `old new ref` lines
  * cut the pack (§4.1)
  * sign in, push
  * on refusal, exit non-zero with a message git shows as `remote: zen: …`
* `src/helper.ts` (the `git-remote-zen` bin), git.md §7:
  * `capabilities`, `option`, `connect`, reading stdin one byte at a time
  * `GIT_PROTOCOL=version=2` for `upload-pack` unless `protocol.version` is 0 or 1
* `src/cli.ts` (the `zen-git` bin):
  * `login --server URL --device FILE`: saves the device in the vault
  * `setup <fs>`: the admin's topic grants
  * `head <url> <branch>`
  * `hook`: internal
* `scripts/build-zen-git.mjs` (as `build-zen-connect.mjs`), the workspace entries, `vitest-setup.ts`.

### Tests (`packages/git/test/`, a real server through `startWorld`, real git, the bundled bins on `PATH`)

Each test gives git a `GIT_CONFIG_GLOBAL` of its own, and the child processes get no `ZEN_*` variables but the vault's.
* **Round trips** (git.md §4, §5):
  * the first push creates the repo (its `repos` row, and HEAD at the first branch); clone it back, `fsck --strict`
  * fetch after another clone's push
  * tags, light and annotated
  * deleting a branch, seen by `fetch --prune`
  * `--force` and `--force-with-lease`, including a stale lease refused
  * `--atomic` with one non-fast-forward ref: nothing pushed
* **Concurrency:**
  * two pushes to one branch at once: exactly one wins, and the loser's `pull --rebase` and push work
  * two pushes to different branches at once: both land (the retry rule)
* **Features:** `clone --depth 1`, `clone --filter=blob:none`, and a sha256 repo.
* **An interrupted push:** the hook killed after its upload, before the transaction (a test-only variable). Then no refs and no `packs` row changed, the upload session is listed, and the next push succeeds.
* **The emit:** a consumer of `("git", repo, "pushes")` sees one event per push, with §4's body.
* **Rights:** a member with fs `read` only can clone. Their push is refused with nothing visible: zen unchanged, and their mirror's refs unchanged.
* **Sign-in:** a helper with no vault fails with a clear message, not a prompt.
* **Memory:** the helper's and the hook's peak RSS during a clone and a push of this repo's history (585 commits), logged for STATS.
* **Negative controls,** each run once and restored, each failing its test:
  1. the hook skips the refs' compare-and-set (the concurrent-push test)
  2. the sync imports packs in reverse `seq` (`index-pack --strict` refuses: the round trip)
  3. the hook exits 0 when the transaction fails (the read-only member's test)
  4. the emit left out of the transaction (the consumer test)

### Docs (`docs:` commit)

* docs/GIT.md, begun:
  * setting up (`zen-git setup`, `login`)
  * `git clone zen://…`
  * the mirror, and that it is plaintext
  * what isn't supported (git.md §12)
* spec/OPS.md, the pitfalls:
  * git's `GIT_DIR` for helpers
  * `index-pack --strict` outside a repository segfaults in 2.43
  * `push.negotiate` needs protocol v2
* STATS: the helper's and the hook's memory and the sign-in cost
* README's package list, and the log

### Verification

* `npm run check`; `npx vitest run packages/git` 3× green; the touched suites (`packages/db`, `packages/client`) once.
* With git 2.43 here, and with CI's 2.56.1 on both runs.
* CI green on both runs.

## Step 10.4 in detail: repack, gc and the public mirror

`@zen/git` gains three commands: `zen-git worker` (a long-running repack and gc job for one fs), `zen-git repack` (a one-shot roll-up of one repo) and `zen-git publish` (a dumb-HTTP copy of a repo, for `/unencrypted`). The push and the sync change a little (below). Nothing in the server changes.

**Survey (this session):**
* **git.md §9 as written:** past 16 live packs, a consumer of a `sequential` group `"repack"` on each repo's `pushes` topic rolls up the newest packs geometrically (factor 2). Its transaction checks the rolled-up rows are still `live`, marks them `replaced` (`replaced_ms`, `by`), and puts the new pack's row with `seq` = the highest rolled-up `seq`. Gc is a delayed message at `replaced_ms` + 24 h.
* **Consumers:**
  * `db.consume(opts, (msg, tx) => …)` runs the handler inside the delivery's transaction (short by default).
  * `db.consumeManual(opts, msg => …)` lets the handler do slow work first, then `msg.ack()` or a `db.begin({consumes: msg})` it commits (`packages/db/src/db.ts:856`). A throw nacks, and the message is redelivered.
  * `ConsumeOptions` (`packages/db/src/broker.ts:456`): `sequential` hands out events under a lease that is renewed automatically, so a long repack keeps it.
* **The scheduler** (`packages/db/src/sched.ts`):
  * It runs in the owner unless `DbOptions.scheduler` is false; the helper's `openGitDb` sets false.
  * It leads through `topic('zen', 'db', ns, 'sched').leader('sched')`.
  * `tx.schedule(topic, type, body, {delayMs})` adds a `$sched` row (`txn.ts:231`).
  * So the worker needs rights on `("zen", "db", "git", "sched")`, which `zen-git setup` doesn't grant yet.
* **Deleting files:** `tree.batch().remove(node)` moves a node to `TRASH` (`packages/client/src/tree.ts:1715`), and the sweeper purges it after the horizon (fs.md §6). `tx.fs(tree).ops(batch)` carries it in a transaction (`packages/db/src/files.ts:29`).
* **Compound indexes:** `planRange` (`packages/db/src/query.ts:169`) uses an index whose leading fields are bound by `=`, ordered by the next field. So an index `[repo, state, seq]` reads only a repo's live packs, in `seq` order.
* **`/unencrypted`** (`crates/zen-server/src/statics.rs:587`):
  * It serves `GET /unencrypted/<path>` by the URL's path, ignoring the query (git's `info/refs?service=…`), and a missing file is a real 404.
  * Its source is `unencrypted_dir` or `static push`'s generation (operations.md §9); a push replaces the whole set.
  * The test harness's server takes `server.top.unencrypted_dir` (`apps/shared/harness.ts:132`).

### 1. `spec:` commit (git.md §3, §4, §5, §9, a new §13, §10, §11)

* **§9, one repack topic per fs:** `("git", "repack")`, `sequential` group `"repack"`, not each repo's `pushes`.
  * One consumer then serves every repo of the fs, including repos created later. A group per repo would need a consumer, and a long-poll, per repo.
  * **§4 step 3.5:** a push whose pack makes the repo's live packs more than 16 also emits `repack` `{1: repo}` there, in the same transaction. The count is a range read of the new index (17 rows or so).
* **§9, the roll-up's pack:**
  * It is built in a temporary repository holding only the rolled-up packs (`index-pack` without `--strict`, since their bases' older objects aren't there).
  * Then `pack-objects --stdout` of every object in it (`cat-file --batch-all-objects`), never thin.
  * Its object count must equal the union of the rolled-up packs'.
  * So the job needs no mirror, and it downloads only the newest packs (the geometric rule keeps them small, except when the roll-up reaches the oldest).
* **§9, choosing the run:** at least the newest two packs, and the shortest such run that leaves every older pack at least twice the bytes of all the packs after it.
* **§9, its transaction:** as written, plus the new row's `of` (the rolled-up hashes) and a `gc` message scheduled in the same transaction (`tx.schedule`, the grace: 24 h by default) to `("git", "repack")`, carrying `{1: repo, 2: [hash], 3: [node]}`.
* **§9, gc:** the job moves the listed nodes to `TRASH`, purged by the sweeper (fs.md §6), and deletes the rows still `replaced`.
* **§3:**
  * `packs` gains `of: [text]` (absent for a pushed pack).
  * Its index `by_repo` becomes `live` on `[repo, state, seq]`.
* **§4 step 3.3:** the pack is skipped when its hash has a row, `live` or `replaced`. A replaced pack's objects are in a live pack, so a re-push of the same pack bytes adds nothing, and no two nodes get one name.
* **§5:**
  * A live pack whose `of` hashes are all imported is marked imported without a download, since the mirror already has its objects. So a mirror that kept up never downloads a roll-up.
  * A pack that has gone (gc after a very old listing) makes the helper read the state again and sync once more.
* **New §13, the public mirror:**
  * `zen-git publish <url> <dir>` writes `<dir>/<repo>.git` for git's dumb HTTP protocol: one pack (`repack -a -d`), `info/refs` and `objects/info/packs` (`update-server-info`), and `HEAD`.
  * It is built in a temporary directory and swapped in by a rename. The previous copy is removed after the swap.
  * It is served by `/unencrypted` (an `unencrypted_dir`, or the site that `static push` uploads).
  * It is plaintext and public by design: the repo's whole history, its refs and its names.
  * Dumb HTTP has no shallow or partial clones, and it is read only.
  * `zen-git worker --publish <repo>=<dir>` publishes again after each push: a `consumeManual` group `"publish"` on that repo's `pushes` topic.
* **§10:**
  * The worker needs fs `write`.
  * `zen-git setup` also grants writers `read`, `append` and `consume` on `("zen", "db", "git", "sched")`, the scheduler's lease topic (the exact rights are confirmed against `Leader` in the code).
* **§11:**
  * The server sees each repack: a new pack's size, the replaced rows, and the `repack` topic's events and their times.
  * It doesn't see the public mirror's contents unless the mirror is published; once published, they are public.
* **The pack manifest the placeholder named is not built:** the `packs` table is that manifest, one range read on `live`. §3 says so.

### 2. `git:` commit (`packages/git`)

* **`signin.ts`:**
  * Schema 1 changed in place (no deployed data): `packs.of`, and the index `live` `[repo text, state text, seq int]`.
  * `openGitDb(…, {scheduler})`, true for the worker only.
* **`store.ts`:**
  * `readState` reads through `live`.
  * `push`: skips a known hash (§4 3.3), and counts the live packs and emits `repack` (§4 3.5).
  * `repackTopic(db)`.
  * `rollUp(packs): PackRow[] | undefined`, a pure function (§9's run).
  * `repack(db, fs, repo, {graceMs})`, which in order:
    1. reads the state and chooses the run
    2. downloads the run's packs into a temporary bare repo
    3. builds and checks the new pack
    4. uploads it under a session
    5. runs the transaction (the rows still `live`, else `{ok: false}`; mark them `replaced`; put the new row; `tx.schedule` the gc)
    6. closes the upload, and removes the temporary repo in `finally`

    A test variable makes it SIGKILL itself after the upload, as the hook's does.
  * `collect(db, fs, body)`, the gc.
* **`mirror.ts`:** `syncMirror` marks a pack covered by `of`. A pack that is missing on download throws a typed `PackGone`, which the helper and the hook's callers catch once to re-read the state.
* **`worker.ts`, `zen-git worker <zen://host/fs> [--grace 24h] [--publish <repo>=<dir>]…`:**
  * signs in, opens the db with the scheduler, and runs `consumeManual` on `repackTopic`
  * `repack` messages: `repack` when the live packs still exceed 16, else ack
  * `gc` messages: `collect`
  * the publish groups
  * stops cleanly on SIGINT and SIGTERM, releasing its leases
  * logs one line per repack (`repo: N packs → 1, X MB, T s`) to stderr
* **`publish.ts`:** the sync under the mirror lock, then §13's directory.
* **`cli.ts`:** `worker`, `repack <url>` (one-shot) and `publish <url> <dir>`.
* **`setup.ts`:** the scheduler's grant.

### Tests (`packages/git/test/`, the same world as 10.3's, real git and the bins)

* **Unit:** `rollUp` on hand-made size lists: nothing at 16 or fewer; the newest two at least; the shortest run; a run reaching the oldest pack.
* **Many pushes, repacked:**
  * 300 pushes through `store.push` (packs cut by `git pack-objects` from a local repo, so the test takes seconds, not 300 helper runs), with a `zen-git worker --grace 3s` process running.
  * Then:
    * the live packs settle at 16 or fewer
    * a fresh `git clone` passes `fsck --strict`, with every ref
    * a clone made before the repacks fetches without downloading any roll-up (no `pack-<roll-up hash>.pack` in its mirror)
    * after the grace, the replaced rows and their nodes are gone
* **A fetch during a repack:**
  * A state read before a repack still syncs a fresh mirror after the repack, within the grace.
  * After the gc, a sync from that stale state hits `PackGone`, re-reads, and succeeds.
* **Concurrency:**
  * A push during a repack: both commit (the repack reads only the rows it replaces).
  * Two `zen-git repack` at once: one commits, the other is refused (`the packs changed`). Nothing is lost, and `fsck` passes.
* **A worker killed after its upload:** nothing changes. The unacked message is redelivered to the next worker, which repacks.
* **A re-pushed pack after a repack:** no new row, the refs move, and a clone works.
* **The public mirror** (the world's server with `unencrypted_dir` set to a temporary directory):
  * `zen-git publish`, then `git clone http://127.0.0.1:<port>/unencrypted/<…>/<repo>.git` (dumb HTTP): refs, tags, HEAD, `fsck --strict`.
  * After a push, `worker --publish` brings the copy up to date, and a `git fetch` from it gets the new commit.
* **Setup:** `zen-git setup` adds the scheduler's grant, and running it twice adds nothing.
* **Bench (opt-in, `ZEN_GIT_BENCH_PUSHES`):** 2,000 pushes with a worker. Logged:
  * the repack count and each one's time
  * the live packs over time and `readState`'s time
  * the roll-ups' total bytes against one `git repack -a -d` of the same history
  * the worker's peak RSS
* **Negative controls,** each run once and restored, each failing its test:
  1. the repack transaction not checking the rows are still `live`: the two-repacks test
  2. the `of` cover skipped: the old clone downloads a roll-up
  3. the helper's `PackGone` retry removed: the stale sync after gc
  4. the push not emitting `repack`: the live packs never settle
  5. `publish` without `update-server-info`: the dumb clone fails

### Docs (`docs:` commit)

* **docs/GIT.md:**
  * running the worker: one per fs, on an always-on machine; a systemd user unit; what happens without one (packs pile up, so fresh clones slow down; the mirrors repack themselves)
  * `repack`
  * publishing a public repo (with an `unencrypted_dir`, or with `static push`, which replaces the whole site)
  * setup's new grant
* **STATS §5.8:** the repack and gc costs, and the bench's figures.
* **spec/OPS.md §9:**
  * a `static push` of a published repo replaces the whole site
  * dumb HTTP is read only
* **TECH_DEBT:** TD-GIT-SCOPE gains dumb HTTP's limits.
* **The log.**

### Verification

* `npm run check`.
* `npx vitest run packages/git` 3× green, with git 2.43 here; `packages/db` once.
* CI green on both runs (git 2.56.1 there).
* The bench run once here, its figures logged.

**Defaults chosen (overridable):**
* **One `("git", "repack")` topic per fs,** not a group on each repo's `pushes` topic (a spec change to §9).
* **The roll-up is built from the rolled-up packs alone** in a temporary repo, so it needs no mirror. If its packs are much larger than `git repack`'s (measured against the spike's 3.6 MB), pack-objects is given paths from `rev-list --objects` for its delta heuristics, and the log says so.
* **A push skips any known pack hash,** live or replaced.
* **The worker runs the scheduler** (gc by delayed messages, as §9 says), and the grace is 24 h.
* **`publish` writes one full pack each time,** not incrementally.

## Step 10.5 in detail: the local server `zen-git serve`

`zen-git serve <zen://host>` is one long-running process. It serves every repo of every fs on that host that the vault's device can unlock, to stock git on the same machine:
* `ssh://git@127.0.0.1:<port>/<fs>/<repo>.git`, through our SSH engine
* `http://127.0.0.1:<port>/<fs>/<repo>.git`, through `git http-backend`

Both sit over the mirrors and the hook that `git-remote-zen` already uses (git.md §5–§7), so a push through the server is the same zen transaction. Three pieces are new:
1. the SSH engine accepts an `env` request for `GIT_PROTOCOL`
2. `@zen/svc` gains a way to run a layer on a local socket, with no relay
3. `packages/git` gains the server and `zen-git token`

The git side of the SSH code is written against `SshStep`, so 10.6 can run the same handler under `serve()`.

**Survey (this session):**
* **git.md §8.1 as written:**
  * SSH runs the exec commands `git-upload-pack '<path>'` and `git-receive-pack '<path>'` only, with `<path>` = `/<fs>/<repo>`.
  * The allowed keys are `authorized_keys` lines.
  * `GIT_PROTOCOL` is accepted from an `env` request.
  * HTTP is `git http-backend` on `127.0.0.1` and `::1`. `Host` is checked (421 otherwise), and Basic auth's password is a `zen-git token` (hashed on the server; 401 when wrong). `Git-Protocol` is passed through.
* **The engine refuses `env`** (svc.md §7.2: "`pty-req`, `env`, … get CHANNEL_FAILURE"). The code is `on_request` (`crates/zen-svc/src/ssh/channel.rs:241`), and the events are `Event` (`ssh/mod.rs:231`). OpenSSH sends `env` with want-reply false, before `exec`.
* **The `ssh()` layer is relay-shaped:**
  * `LayerConn` runs `prepare(input, eof, finSent, wake)`, then `open(p, ctx)` → `view` → the handler → `finish()` → `committed(p, f)` (`packages/svc/src/layer.ts:141`).
  * The SSH layer restores the wasm `SshConn` from its sealed state in both `prepare` and `open` (`ssh.ts:230`, :276).
  * `starttls.test.ts`'s `Driver` (:103) already drives a `LayerConn` over a `net.Socket` one step at a time, with no relay.
  * A layer opens with a `SvcInfo`: `window`, `out_window`, `handshake_secs`, `idle_secs` and the rest.
* **`serve()`'s handler** is `(step, tx) => void | Promise<void>`, and `ServeHandle.wake(key)` wakes the connections registered by `step.wakeOn(key)` (`serve.ts:51`, :248).
* **The helper's connect** (`packages/git/src/helper.ts:61`) does, in order:
  1. lock the mirror
  2. `signIn`
  3. `syncRepo`
  4. unlock for `upload-pack`
  5. run the service with the hook's environment (`ZEN_GIT_URL`, `ZEN_GIT_MIRROR`, `ZEN_GIT_NODE`, `ZEN_GIT_HOOK`, plus `GIT_PROTOCOL=version=2` for `upload-pack`)
  6. `settlePushed` after `receive-pack`

  The hook signs in again in its own process (`hook.ts`).
* **The object format of a new repo** comes from the client's `GIT_DIR` (`localFormat()`). A server can't see that.
* **Tests:**
  * `packages/client/src/testing/ssh.ts` has test keys, `known_hosts` and `sshArgs`.
  * `apps/echo/test/ssh.test.ts:145` runs real git over SSH with `GIT_SSH_COMMAND`.
  * `packages/git/test/world.ts` is `GitWorld`.
  * `git-http-backend` is in `/usr/lib/git-core` here.

### 1. `spec:` commit (svc.md §7.2 and a new §7.4, git.md §8.1, §11, §12)

* **svc.md §7.2, channel requests:** a service may name environment variables it accepts (`env` in its options, none by default; git's server names `GIT_PROTOCOL`).
  * An `env` request for a named variable, before the channel's `exec`, `shell` or `subsystem`, reaches the application once, as an event with the name and the value. The value is at most 256 bytes.
  * The request gets CHANNEL_SUCCESS when a reply is wanted.
  * Any other `env` request gets CHANNEL_FAILURE, as now. Nothing of it is kept in `engine_state`.
* **svc.md, a new §7.4, a layer on a local socket:**
  * A handler can serve a layer on a TCP listener of its own, with no relay: the same steps, the same views, and the engine's state kept in memory.
  * Nothing is sealed or taken over, and a step never runs twice.
  * It is for a server on the user's own machine (git.md §8.1).
* **git.md §8.1:**
  * **The command:** `zen-git serve <zen://host> [--ssh ADDR:PORT] [--http ADDR:PORT] [--allow-host NAME]…`.
    * The defaults are `127.0.0.1:2422` and `127.0.0.1:2480`, and either side can be turned off with `off`.
    * Port 0 picks a free port. It prints `ssh 127.0.0.1:N` and `http 127.0.0.1:N` once it listens.
  * **Its files,** in `$XDG_CONFIG_HOME/zen-git/serve/`, mode 0600:
    * `ssh_host_ed25519_key` and `ssh_host_mldsa44-ed25519_key`, made on first start
    * `authorized_keys`, which the user writes. It is read at each login, and with no file every key is refused (with a line saying where it goes)
    * `tokens`, one SHA-256 of a token per line
  * **Paths:**
    * SSH takes `'/<fs>/<repo>[.git]'` and `'<fs>/<repo>[.git]'` (scp-style `host:1/repo`).
    * HTTP takes `/<fs>/<repo>.git/…`.
    * Any other path, a `..`, or another command is refused: exit 128 with `zen: …` on stderr, or HTTP 404.
  * **The fs sessions:**
    * One signed-in `Opened` per fs, opened on first use and shared.
    * It closes after 10 minutes unused.
    * After an error it is reopened once.
  * **Each SSH connection** syncs as the helper does. The lock is held for `receive-pack`'s whole run, and for `upload-pack` only during the sync.
  * **HTTP's two requests:**
    * `GET …/info/refs?service=…` syncs under the lock, then releases it.
    * `POST …/git-receive-pack` takes the lock, syncs again (a refs read when nothing changed), runs the backend, and settles.
    * `POST …/git-upload-pack` neither locks nor syncs.
    * A ref that moved between the two requests is refused by `receive-pack` itself, as a stale push.
  * **A repo created through the server is sha1.** A sha256 repo is created by a first push through `git-remote-zen`, and then served either way.
  * **`zen-git token [--url http://127.0.0.1:PORT]`:**
    * It adds a token's hash to `tokens` and prints the token.
    * It also hands the token to git's credential helper (`git credential approve`, user `zen`), so a configured helper stores it.
* **git.md §11:**
  * The local server holds the plaintext mirrors, as the helper does, plus the server's own files above.
  * Anything on the machine that can reach `127.0.0.1` and holds a key or a token can read and push every repo the device can.
* **git.md §12:**
  * sha256 repos can't be created through the server.
  * SSH user certificates aren't accepted.
  * The user name is ignored: the key decides.

### 2. `svc:` commit (the engine's `env`, the wasm binding, and `@zen/svc`'s `env` and `listen`)

* **`crates/zen-svc`:**
  * `Options.env: Vec<String>` (default empty).
  * In `on_request`, an `env` arm for a free channel: a named variable with a value of at most 256 bytes gives `Event::Env { ch, name, value }` and success; anything else gives failure.
  * The test client (`client.rs`) can send `env`.
* **`zen-svc-wasm`:**
  * `SshConfig`'s options gain `env: string[]`.
  * The event `{type: 'env', ch, name, value}`.
* **`@zen/svc`:**
  * `SshLayerOptions.env?: string[]`, and `SshEvent`'s `env` variant.
  * **A new `local.ts`:** `listen(opts)` → `Promise<LocalServer>`.
    * `opts` is `{layer, handler: (step) => void | Promise<void>, host, port, window?, outWindow?, onError?}`.
    * The server is `{address: {host, port}, wake(key), close()}`.
    * It drives a `LayerConn` per socket, as `starttls.test.ts`'s `Driver` does.
    * It makes up a `SvcInfo`: a 4 MiB `window` and `out_window`, an 8 MiB channel window for `ssh()` unless one is given, `idle_secs` 0, and `handshake_secs` 60.
    * Output goes out with the socket's back-pressure: the next step waits for `drain` once 4 MiB are queued.
    * `wake` and `wakeOn` work as `ServeHandle`'s do. `close()` stops listening, ends the connections and frees the engine.
  * It is exported from the package index.
* **The cost to watch:** the SSH layer restores the engine from its state twice per step. The local server's SSH clone is measured against its HTTP clone. If SSH is more than 2× slower on this repo's history, the local driver keeps one live `SshConn` per connection instead (an internal option of `ssh()`'s `LayerConn`), and the log says so.

### 3. `git:` commit (`packages/git`)

* **`mirror.ts`:**
  * `serviceEnv(u, m, service, protocol?)`: the hook's environment, now shared with the helper. `protocol` is the client's `GIT_PROTOCOL` (checked against `^[a-z0-9=:.,]{1,64}$`), passed through only when it is set.
  * `repoUrl(server, fs, repo)` builds the `RepoUrl` a mirror is named by.
* **`sessions.ts`:**
  * `Sessions(server, vault)`, whose `get(fs)` shares one sign-in per fs.
  * It closes a session after it has been idle, and reopens once after a failed sync.
  * `close()`.
* **`serve-ssh.ts`:**
  * `gitSsh(ctx)` returns the `SshStep` handler:
    * the login question, answered from `authorized_keys` (by fingerprint, read at each question)
    * the `env` events, then `exec`, parsed by a strict path rule
  * Per channel, a `GitChannel`:
    1. an async start (sync, unlock for `upload-pack`), then a spawned `git upload-pack` or `git receive-pack` with pipes
    2. its stdout and stderr buffered, at most 1 MiB, with the child paused above that. They are written to the channel as its window allows, and the connection is woken (`wake(conn)`) when output arrives.
    3. the channel's data written to the child's stdin and acked, but only while `write()` returns true; `drain` wakes the connection
    4. on EOF, the child's stdin is ended
    5. once the child has exited and its output is all sent, `exit(code)` and `close()`
  * A closed channel or connection kills `upload-pack` and ends `receive-pack`'s stdin. A push already in its hook finishes, since its zen transaction is atomic.
  * Errors reach the client as `zen: …` on stderr, with exit 128.
* **`serve-http.ts`:**
  * A `node:http` server on the configured address.
  * It checks `Host` (421), then Basic auth against `tokens` (401 with `WWW-Authenticate`, compared with `timingSafeEqual` of the hashes).
  * Then the path rule, the sync and lock flow of §8.1, and `git http-backend` as a CGI child:
    * `GIT_PROJECT_ROOT` is the host's mirror directory and `PATH_INFO` the request's path
    * `GIT_HTTP_EXPORT_ALL` and `REMOTE_USER=zen` are set
    * `Git-Protocol` becomes `GIT_PROTOCOL`
    * the hook's environment is added
  * The request body is streamed in, and the CGI headers parsed off the output.
* **`serve.ts`:** `serve(opts)`:
  * the host keys (made with `sshGenerateHostKey` on first start)
  * `listen({layer: ssh({hostKey: [hybrid, ed25519], env: ['GIT_PROTOCOL']}), handler: gitSsh(…)})`
  * the HTTP server
  * the log lines
  * SIGINT and SIGTERM: stop listening, wait up to 30 s for `receive-pack`s in flight, then close the sessions
* **`cli.ts`:** `serve` and `token`.

### Tests (`packages/git/test/serve.test.ts` on `GitWorld`; `packages/svc` and `crates/zen-svc` for the engine and `listen`)

* **Engine (Rust):**
  * `tests/ssh.rs`:
    * an `env` for a named variable gives the event and success
    * an unnamed one, a 257-byte value, and one after `exec` all give failure and no event
    * a state taken between `env` and `exec` restores
  * `tests/openssh.rs` (9.6): `ssh -o SetEnv=GIT_PROTOCOL=version=2` delivers it.
* **`@zen/svc`** (`packages/svc/test/local.test.ts`):
  * `listen` with `raw()` echoes
  * `listen` with `ssh()` serves OpenSSH `exec` and a 50 MB `cat` whose SHA-256 matches
  * `wake` calls the handler without input
  * `close()` ends the connections
* **The server** (real git, the bundle, a `zen-git serve` process per test file, as alice):
  * **SSH:**
    * clone `ssh://git@127.0.0.1:N/<fs>/<repo>.git` (`fsck --strict`, every ref, HEAD), push, and fetch
    * a `git-remote-zen` clone sees the SSH push, and an SSH fetch sees a helper push (the sync)
    * `GIT_TRACE_PACKET` shows protocol v2
    * the scp form `127.0.0.1:1/repo` works
  * **SSH refusals:**
    * a key not in `authorized_keys` is refused (`Permission denied (publickey)`), and a key added to the file while the server runs is let in
    * a shell, another command, `'/1/../x'` and an unknown fs all fail with a clear message
  * **HTTP:**
    * `zen-git token`, then clone, push and fetch through `credential.helper=store` (a temporary file), with protocol v2
    * no auth and a wrong token get 401
    * `Host: evil.example` gets 421 (a raw request)
    * `--allow-host` lets a named host in
  * **Both:**
    * a new repo pushed over SSH is created (sha1)
    * a missing repo's clone says "no such repo"
    * an SSH push and a helper push to one branch at once: exactly one wins
  * **Rights:** a server running as carol (fs read only) serves clones, and refuses her push with `zen: push refused: forbidden …`, with nothing changed.
  * **Memory:** the server's RSS idle, and its peak during a clone and a push of this repo's history over each protocol (logged for STATS).
* **Negative controls,** each run once and restored, each failing its test:
  1. the `Host` check removed: the 421 test
  2. any token accepted: the 401 test
  3. no sync before `upload-pack`: the SSH fetch of a helper push
  4. `GIT_PROTOCOL` not passed to the child: the v2 test
  5. every key accepted: the refused-key test
  6. the engine sending success for an unnamed `env`: the Rust failure test

### Docs (`docs:` commit)

* **docs/GIT.md, a new §6, "The local server":**
  * starting it; its files
  * adding keys; `~/.ssh/config`'s `Host` entry
  * `zen-git token` and the credential helper
  * IDEs and containers: `--network host`, or `--allow-host`
  * a systemd user unit and a launchd plist
  * that the mirrors are plaintext (disk encryption)
  * The later sections are renumbered.
* **CLIENT.md:** `listen()`, and `ssh()`'s `env`.
* **SVC.md:** `env`.
* **STATS §5.8:** the server's clone and push times over SSH and HTTP, against the helper's, and its memory.
* **spec/OPS.md §9:**
  * `http-backend` enables `receive-pack` only with `REMOTE_USER` set
  * git's SSH sends `GIT_PROTOCOL` with `SendEnv`
* **README** and **the log.**

### Verification

* `cargo fmt --check`; clippy `-D warnings` on zen-svc and zen-svc-wasm (default and `--all-features`); `cargo test -p zen-svc` 3×.
* `scripts/build-wasm.sh`; `npm run check`; `npx vitest run packages/svc packages/git apps/echo` 3×.
* CI green on both runs (git 2.56.1 and OpenSSH 9.6 there).

**Defaults chosen (overridable):**
* **Ports `127.0.0.1:2422` (SSH) and `127.0.0.1:2480` (HTTP),** loopback only.
* **`authorized_keys` is the user's to write:** the server doesn't copy `~/.ssh/*.pub` on its own.
* **One server per zen host.** The path is `/<fs>/<repo>`, as §8.1 says.
* **The hook still signs in in its own process,** as with the helper (about 1 s per push, STATS §5.8). The server doesn't pass it its session.
* **A local driver for `ssh()`,** not a second SSH code path, so 10.6 reuses the handler.

## Step 10.6 in detail: the relayed git service

`zen-git relay zen://<host>/<fs>` is a handler of a relayed SSH service on zen-serve (svc.md). Teammates then `git clone ssh://git@<host>:<port>/<fs>/<repo>` with stock git and nothing installed. The server stays a blind relay, and two or more handlers take over from each other.

It reuses 10.5's pieces:
* the `ssh()` layer, now under `serve()` instead of `listen()`
* the mirror, the sync and the hook
* the git side of `serve-ssh.ts`

Four things are new:
1. Who a key belongs to: a signed `ssh_keys` table, checked against the signed ACL.
2. Rights per member, checked before git runs.
3. Steps that may run twice: `serve()` re-runs a step on a conflict, and a successor takes the connection over.
4. Host keys shared by every handler.

**Survey (this session):**
* **`serve(db, {service, handler, layer, leaseTtlMs, renewMs, onError})`** (`packages/svc/src/serve.ts:58`).
  * The handler is `(step, tx)` and runs inside the step's transaction.
  * A commit conflict re-runs it with the same committed state and input. A throw is a `HandlerError`, which closes the connection and isn't retried.
  * `ServeHandle.wake(key)` works with `SshStep.wakeOn` (10.5).
* **The model app:**
  * `apps/echo/src/ssh.ts` keeps each channel's progress in `c.state`, as JSON, so a successor continues it.
  * Its worker (`apps/echo/workers/handler.ts`) is `serve(db, {service: ['svc', name], layer: await sshLayer(db), handler, leaseTtlMs})`, with the host key read from a `certs` row.
  * Takeover tests: `apps/echo/test/ssh.test.ts:164`, 50 MB through `cat` across two kills.
* **Services in tests:** `startWorld({services: [{name, path: ['svc', name], more: {window: 1048576}}]})`, then `w.servicePort(name)` (`apps/shared/harness.ts:87`). A handler needs topic `consume` on the service id (svc.md §2).
* **The signed ACL:**
  * `session.acl.head()` (`packages/client/src/acl.ts:100`) returns the verified `AclVersion`, whose `doc` holds `admins`, `members` (`{identity, devices}`) and `grants` (`{fs, topic?, rights, subject}`).
  * `zw.fingerprint(publicIdentity)` gives a member's user id.
  * `zw.verifySignature(publicIdentity, purpose, msg, sig)` checks a hybrid signature, and `SigningIdentity.sign(label, msg)` makes one.
  * The label `zen/v1/sig/git-ssh-key` exists (`labels::SIG_GIT_SSH_KEY`, 10.2).
* **The vault keeps only the identity's public bytes** (`packages/client/src/local/vault.ts:6`). So signing a key needs the member's device file (`identity_seed`), as `zen-git setup` uses it.
* **git.md §8.2 as written:**
  * the `ssh_keys` table, `fingerprint` → `{member, key, sig}`, with `sig` over `u32(fs) ‖ lp(fingerprint) ‖ lp(key)`
  * rights are the key's member's fs grants
  * the handler pushes as its own device, and the event's field 6 is the member
* **OpenSSH 10.6p1** is built in the scratchpad (`openssh-10.6/ssh`), and CI's `openssh-pq` job builds it (`ZEN_TEST_SSH`).

### 1. `spec:` commit (git.md §3, §6, §8.2, §10, §11, §12)

* **§3, two new tables** in the `git` database (schema 1, changed in place):
  * `ssh_keys`: pk `fingerprint` (`SHA256:…`), with `{member: user id, key: the public line, sig, added: ms}`
  * `host_keys`: pk `alg`, with `{pem}`. The relayed service's host keys, one per kind, made by the first handler to start: an insert in a transaction, re-read on conflict. Every handler serves with the same keys, so clients pin one `known_hosts` line.
* **§8.2, `zen-git relay zen://<host>/<fs> [--service svc/git] [--lease-ttl 5s]`:**
  * It signs in from the vault as its device and serves the `[[service]]` whose id is the service path's topic id. The handler's member needs topic `consume` there, and fs `write` to push for others.
  * The steps run in a database of their own (`git-svc`), so they never conflict with pushes on the `git` database's NsRoot (zendb.md §14.5).
  * `ssh_keys` is read outside the step's transaction.
* **§8.2, logins.** A key logs in when, all checked at each login:
  1. `ssh_keys` holds its fingerprint
  2. the row's `sig` verifies with the public identity of `member` in the signed ACL head
  3. that member is still in the ACL
  4. they have fs `read`

  The user name is ignored. The member's id goes into the connection's state, so a successor knows it.
* **§8.2, rights.**
  * `git-upload-pack` needs the member's fs `read`, and `git-receive-pack` their fs `write`. Each is checked when the command arrives, against the ACL head, before git runs. A refusal is `zen: forbidden: …`, exit 128.
  * The path's fs must be the service's fs.
  * The hook pushes as the handler's device, with the member in the event's field 6 (`ZEN_GIT_MEMBER` in its environment).
* **§8.2, steps that run twice.** Each channel's state (in `c.state`) holds:
  * the service, the repo, `GIT_PROTOCOL`
  * `in`: bytes written to git's stdin
  * `out`: bytes of git's output taken by the channel
  * the phase

  A re-run step starts from the committed counts:
  * input git already has is acked again, not written again
  * output is resent from the committed `out`, since what an uncommitted attempt wrote was never sent

  So a re-run step is invisible to git and to the client.
* **§8.2, a takeover mid-command.**
  * A successor finds a channel with a command in its state but no process of its own: git's service can't be resumed.
  * It ends that channel: `zen: the git service's handler changed mid-command; run it again` on stderr, exit 128.
  * The SSH connection itself continues: its login and its other channels.
  * A push cut off this way either committed in zen or didn't (§4's transaction is atomic). The next fetch or push shows which.
* **§8.2, the service's settings** in docs: `window = 1048576` (svc.md §7.2's advice for SSH), `idle_secs` (a long clone that sends nothing for minutes waits on git, not idle), and `resume = true`.
* **§6:** a handler's mirrors are its user's (`$XDG_CACHE_HOME`), shared with that machine's helper and local server.
* **§10:** the relayed service enforces fs `read` and `write` per member. Branch rules stay cooperative.
* **§11:** what a handler machine sees, as written: every repo it serves, in plaintext, and the members' keys. Encryption ends there.
* **§12:**
  * a command in flight doesn't survive a takeover
  * no SSH user certificates
  * no per-repo rights finer than the fs's

### 2. `git:` commit (`packages/git`)

* **`signin.ts`:** the tables `ssh_keys` and `host_keys`.
* **`keys.ts`** (new):
  * `keyRecord(identity, fs, line)`: the fingerprint, and `sig` over §8.2's bytes
  * `checkKey(row, acl, fs)`: the signature, membership and fs `read`
  * `rightsOf(acl, member, fs)`
  * `hostKeys(db)`: make them if absent, then read
* **`relay-ssh.ts`** (new), `gitRelay(ctx)`, a `serve()` handler `(c, tx)` built on 10.5's `GitChannel`. Steps 1 to 6 below; the first three of them before the move from `serve-ssh.ts` and after:
  * **Moved out of `serve-ssh.ts`:** `GitChannel`, `parseCommand` and `parsePath` go to `channel.ts`. `GitChannel` gains a committed-offsets mode, `step(ch, st)` reading and writing `st.in`/`st.out`, and an `env` hook for `ZEN_GIT_MEMBER`. `serve-ssh.ts` keeps using it without offsets.
  1. **Logins:** the question is answered by `checkKey`, and the member is stored in `c.state`.
  2. **`exec`:** the path, the fs, then `rightsOf`. Then `GitChannel` starts, keyed by `hex(conn)/ch` in a process-wide map, and wakes by `ServeHandle.wake`.
  3. **Each step:** a channel in the state with no `GitChannel` here is a takeover's orphan, refused as above. Otherwise `step(ch, st)`.
  4. **`close` events:** the `GitChannel` is closed.
  5. **A connection no longer held** (released, lease lost): its `GitChannel`s are closed. `serve()` reports these through `onError`, so the relay keeps a sweep of conns seen against the held ones.
  6. **`c.state`:** small JSON (the member, then per channel the service, repo, protocol, `in`, `out` and phase), well under the state's bound.
* **`relay.ts`** (new), `runRelay({server, fs, service, leaseTtlMs, signal})`:
  * sign in, open `git` and `git-svc`
  * `hostKeys`, `ssh({hostKey: [hybrid, ed25519], env: ['GIT_PROTOCOL']})`
  * `serve()`
  * SIGINT and SIGTERM: `stop()`, then close the session
* **`store.ts`:** the push event's field 6 from `ZEN_GIT_MEMBER` (`hook.ts` passes it through).
* **`cli.ts`:**
  * `relay`
  * `key add <zen://host/fs> <pubfile> --device FILE`: signs and writes, with fs `write`. With `--out FILE`, it writes the signed record for a writer to add.
  * `key import <zen://host/fs> FILE`
  * `key list <zen://host/fs>`
  * `key remove <zen://host/fs> <fingerprint>`
* **`setup.ts`:** writers also get `consume` on `("svc", "git")`, so any writer can run a handler. Running it again adds only what is missing.

### Tests (`packages/git/test/relay.test.ts`, on `GitWorld` with a `tcp` service `git`, `window` 1 MiB; two `zen-git relay` processes, as alice and as bob, `--lease-ttl 1s`)

* **Unit** (`channel.test.ts`): a fake `SshChannel` and a `cat` child.
  * An attempt whose state isn't committed, then the same step again: the child receives each byte once, and the client gets each output byte once.
  * A successor (no `GitChannel`) refuses the orphan with exit 128 and the message.
* **Keys:**
  * `zen-git key add` by alice: her key logs in.
  * A key row signed by another member (alice's row naming bob, or a forged `sig`) is refused.
  * A key of a member removed from the ACL is refused.
  * `key remove`: refused at the next login.
* **Stock git through the relay** (OpenSSH 9.6):
  * clone, fetch and push, protocol v2, fsck
  * interop with `git-remote-zen` both ways
  * the push's event has field 6, the member, and `device`, the handler's
* **Rights:**
  * carol (fs `read`, her key added by a writer through `--out` and `key import`) clones, and her push is refused before git runs (`zen: forbidden`). zen is unchanged.
  * A path naming another fs is refused.
* **Takeover:**
  * A 3 MB-pack clone with the serving handler SIGKILLed mid-transfer: the clone fails with the message, or finishes if the cut came after its last byte. The retry through the other handler succeeds.
  * A push with its handler SIGKILLed mid-transfer: zen's ref is the old tip or the new one, never anything else. The retried push lands or says `up to date`, and a fresh clone passes `fsck`.
  * A fetch after a takeover on the same connection's next command works (`ssh -o ControlMaster` isn't needed: git opens one connection per command, so the test uses two commands in a row).
* **Host keys:** both handlers serve the same `known_hosts` line.
* **OpenSSH 10.6p1** (opt-in with `ZEN_TEST_SSH`, as CI's `openssh-pq` job; run here with the scratchpad build): a hybrid user key from `ssh-keygen -t mldsa44-ed25519`, with `HostKeyAlgorithms=ssh-mldsa44-ed25519`, clones.
* **Memory:** each handler's RSS idle and its peak during the clone, logged for STATS.
* **Negative controls,** each run once and restored, each failing its test:
  1. the key's signature not checked: the forged-row test
  2. the member's rights not checked: carol's push lands (the handler can write)
  3. no offset skip on a re-run: the unit test's child gets bytes twice
  4. no orphan refusal after a takeover: the clone hangs until the test's timeout
  5. ACL membership not checked: the removed member's key logs in
  6. no field 6: the event test

### Docs (`docs:` commit)

* **GIT.md, a new §7, "The relayed service":**
  * the admin's `[[service]]` table (`window`, `idle_secs`, `resume`) and `zen-git setup`
  * running `zen-git relay` on two machines, with systemd
  * members adding keys (`key add`, or `--out` and `import` for read-only members)
  * the `known_hosts` line, and URLs
  * what a takeover does to a command in flight
  * the trust model: the handler machines see every repo they serve, in plaintext
  * §8–§10 renumbered
* **STATS §5.8:** a clone and a push through the relay against the local server and the helper, and each handler's memory.
* **spec/OPS.md §9:** `idle_secs` against a long `upload-pack` that sends nothing, and steps re-run on conflicts.
* **TECH_DEBT:** TD-GIT-SCOPE gains §12's items.
* **README, and the log.**

### Verification

* `npm run check`.
* `npx vitest run packages/git packages/svc apps/echo` 3× green, with git 2.43 and OpenSSH 9.6.
* The 10.6p1 test once, here.
* CI green on both runs: git 2.56.1 and OpenSSH 9.6 there. `openssh-pq` once by dispatch, if the opt-in test joins that job.

**Defaults chosen (overridable):**
* **A command in flight fails at a takeover** (exit 128 and a message); the SSH connection survives. Git's own retry is the user's.
* **The host keys live in the `git` database,** made by the first handler, so every handler serves the same ones.
* **The steps run in a database of their own** (`git-svc`), apart from the `git` database's pushes.
* **Keys are signed by the member's identity,** from their device file. A writer adds a read-only member's signed record.
* **The service path is `("svc", "git")`,** one service per fs.

## Step 10.7 in detail: FrodoKEM for keys at rest

X-Wing (ML-KEM-768 + X25519) gains a third KEM, **FrodoKEM-976-SHAKE**, wherever a key is wrapped for later. Its security rests on plain LWE, with no ring or module structure. This is the European agencies' conservative pick, and the structured-lattice attack doesn't apply to it. An attacker must then break X-Wing *and* FrodoKEM.

**What it covers:**
* device keys (formats.md §7.1–§7.2)
* device keyslots (§6, type 3)
* service inboxes (§13.3)

Suite 1 changes in place, since no deployed data needs compatibility.

**Survey (this session):**
* **The three uses of X-Wing:**
  * `sig.rs`: `DeviceSecret`'s `kem`, and `DevicePublic` = identity ‖ `xwing_ek[1216]`
  * `keyslot.rs`: `create_device` and the type-3 open
  * `svc.rs`: `inbox_public`, `inbox_encaps` (the server's node, once per connection) and `inbox_decaps` (handlers)
* **Callers:**
  * zen-wasm `crypto.rs` and `integrity.rs`
  * zen-client `fs.rs` (`init_for`, `add_device_slot`), `device.rs` and `integrity.rs`
  * zen-server `svc/conn.rs`
  * packages/client `fs.ts`
  * the vectors (`crates/zen-core/src/vectors.rs` → `spec/test-vectors/*.json`)
* **Where things are stored:**
  * The ACL is one value (`pack("acl", v)`, `crates/zen-server/src/acl.rs:346`), and so is the fs header (`pack("hdr", fs)`, `/v1/fs/header/put`).
  * FoundationDB caps a value at 100,000 B (zen-store's conformance tests write exactly that).
  * The device registry (`/v1/devices/register|get`, `crates/zen-server/src/integrity.rs:243`) keeps each certificate in a value of its own.
  * A connection record (`pack("rc", …)`, keyspace.md §3.9) is a value of its own.
* **The crate:** RustCrypto `frodo-kem` 0.2.0, from the same KEMs repo as `ml-kem` and `sntrup-kem`. It is pure Rust. Its README lists FrodoKEM-976-SHAKE as passing, and its CONFORMANCE.md reviews it against ISO/IEC 18033-2 Amd 2:2026, the salted FrodoKEM. It has `FromSeed::from_seed` and `encapsulate_with_rng`.

### 1. Spike (scratchpad, logged here before any code)

* **The crate:**
  * the KATs for FrodoKEM-976-SHAKE pass
  * it builds for `wasm32-unknown-unknown`, with no default features but `frodo976shake`
  * log the exact sizes: public key, ciphertext with its salt, shared secret, the seed's length
* **Timings:** keygen from seed, encaps and decaps, in Rust and in Node through the wasm. Also the growth of `zen_wasm_bg.wasm` and of the server binary.
* **SHAKE, not AES:** wasm has no AES instructions, and a table AES is slow and not constant-time. Measure the AES variant once, natively, for the log only.
* **The FDB value limit:** confirm it applies to the ACL and the header with the FDB store's conformance test. This decides the storage below and `TD-ACL-VALUE`.

### 2. `spec:` commit (formats.md §6, §7, §13.3; api.md §4.4, §15.2; keyspace.md; svc.md §2; suites.md; labels.md; TECH_DEBT)

* **The combined KEM** (a new formats.md §7.6, "X-Wing + FrodoKEM"):

  ```
  (ct_x, ss_x) = X-Wing.Encaps(ek_x)
  (ct_f, ss_f) = FrodoKEM-976-SHAKE.Encaps(ek_f)
  secret = KDF("zen/v1/kem-combine", ss_x ‖ ss_f, BLAKE3(ct_x) ‖ BLAKE3(ct_f) ‖ FP(ek_f))
  ```

  Each KEM is IND-CCA on its own; hashing both ciphertexts in makes the pair IND-CCA if either holds. The KDF's output replaces the X-Wing secret wherever that was used.
* **Device keys:**
  * A device secret derives `FrodoKEM seed = XOF("zen/v1/device-kem-frodo", secret)`, at the seed length the spike logs.
  * The device public becomes `public identity ‖ xwing_ek[1216] ‖ frodo_fp[32]`, 3,234 B, with `frodo_fp = FP(frodo_ek)`. So the certificate, and with it the ACL, grows by only 32 B.
* **The Frodo public key, beside the certificate:**
  * A new `POST /v1/devices/kem {device, kem}`, stored at `pack("dkem", device_fp)`.
  * It is accepted only when `FP(kem)` equals the `frodo_fp` of that device's certificate, in the ACL or the registry. That makes it self-authenticating, so any member may upload it: a device for itself, or an admin for a device listed in the ACL.
  * `devices/get` returns `kem` with each device.
* **Device keyslots (type 3):**
  * The params become `recipient_fp[32] ‖ xwing_ct[1120] ‖ frodo_ct_fp[32]`, 1,316 B in all. The KEK's secret is the combined KEM's.
  * The Frodo ciphertext is a **header extra**, stored at `pack("hdrx", fs, fp)`.
  * `header/put` gains `extras: [bytes]` to add and `drop: [fp]` to remove, applied in the header's transaction, with at most 256 per fs.
  * A new `header/extra {fs, fp} → bytes`.
  * A device reads only its own extra.
  * **What the server can do with an extra:** withhold one, which is a denial of service, the same as dropping a slot. A tampered extra fails its fp, so it can't open the slot.
* **Inboxes:**
  * The service's `inbox` public key is `xwing_pk ‖ frodo_ek`, about 16.8 KB.
  * svc.md §2 gains `inbox_file`, a path to the binary key, since 33 KB of hex in TOML is unwieldy. The hex form stays allowed.
  * The connection record's `inbox` becomes `{v: 2, ct: xwing_ct ‖ frodo_ct}`, about 16.9 KB, in its own value.
* **suites.md:**
  * The post-quantum table: keys at rest are now "X-Wing + FrodoKEM-976 (plain LWE)".
  * A paragraph on the 2026 structured-lattice result, and why FrodoKEM.
* **labels.md:** `zen/v1/kem-combine` and `zen/v1/device-kem-frodo`.
* **TECH_DEBT:**
  * `TD-ACL-VALUE`: the ACL is one value, capped by FDB at 100,000 B, which is about 14 device certificates in the ACL. The fix would be the ACL split across values, or devices in the registry only.
  * `TD-HEADER-VALUE`: the header is one value, capped at about 70 device slots.

### 3. Code (`core:`, `server:`, `client:` commits, as the repo's prefixes)

* **zen-core:**
  * the `frodo-kem` dependency (`frodo976shake` only)
  * `kem.rs`, the combined KEM: `HybridEk`, `HybridDk` from a seed, `encaps` and `decaps`
  * `sig.rs`: `DevicePublic.frodo_fp`, and `DeviceSecret`'s Frodo key
  * `keyslot.rs`: `create_device` takes the Frodo key and returns the slot and the extra; the type-3 open takes the extra
  * `svc.rs`: the inbox functions on the combined key
  * `labels.rs`
  * `vectors.rs`, with the vectors regenerated (`keyslots.json`, `svc.json`, the device vectors)
* **zen-server:**
  * `devices/kem` and the `kem` field in `devices/get`
  * the header's `extras`, `drop` and `header/extra`
  * `svc/conn.rs`'s encapsulation per connection
  * `inbox_file`
* **zen-client (Rust) and zen-wasm:** device creation uploads `kem`, `init_for` and `add_device_slot` fetch the `kem` and check it, and unlock fetches the slot's extra.
* **packages/client** (`fs.ts`, the device and vault code): the same flows in TS.
* **@zen/svc:** handlers decapsulate the v2 inbox.

### Tests

* **Unit:**
  * the combined KEM round-trips
  * a wrong `ct_f`, `ct_x` or `ek_f` gives another secret, so the slot fails to open
  * the seed derivation is deterministic
* **Vectors:** regenerated, and checked by Rust (`crates/zen-core/tests/vectors.rs`) and by TS.
* **Server:**
  * `devices/kem` refuses a key whose FP doesn't match, and a device it doesn't know
  * `header/put`'s extras and `drop` are atomic with the header
  * more than 256 extras returns 429
* **End to end:**
  * a new device is enrolled, an admin adds its slot, and it unlocks
  * an extra withheld or tampered with makes the unlock fail with a clear error
  * a relayed service's sealed input still opens: echo's SSH takeover tests, and git's relay tests, with an inbox configured
* **Negative controls,** each run once and restored, each failing its test:
  1. the combiner leaving out `ss_f`: the vector test, and the wrong-`ct_f` unit test
  2. the server not checking the kem's FP: the server test
  3. the slot open not checking the extra's fp: the tampered-extra test
  4. the inbox using X-Wing alone: the vector and the handler test

### Docs (`docs:` commit)

* suites.md's table (in the `spec:` commit)
* **docs/STATS.md:**
  * the sizes: device public, slot plus extra, inbox, connection record
  * the costs: keygen, encaps and decaps in Rust and wasm, the server's cost per accepted connection, the wasm's growth
* **OPS.md:** `inbox_file`, and the ACL's and the header's value limits
* **CLIENT.md:** device enrollment uploads its kem
* the log

### Verification

* fmt and clippy `-D warnings` on the touched crates (default, `--no-default-features`, `--all-features`, and wasm32 for zen-wasm)
* `cargo test` on zen-core, zen-server and zen-client
* `scripts/build-wasm.sh`; `npm run check`
* `npx vitest run` of packages/client, packages/svc, packages/git and apps/echo, 3×; then the full suite once
* CI green on both runs

**Defaults chosen (overridable):**
* **FrodoKEM-976-SHAKE** (NIST level 3, as ML-KEM-768), salted (ISO), not eFrodoKEM: device and inbox keys are static and receive many encapsulations.
* **Added to X-Wing, not replacing it.**
* **Keys and ciphertexts beside the ACL and the header,** named by their hash, because of the 100,000 B value limit.
* **Suite 1 changed in place** (no deployed data).

## Step 10.7, the hedge switched to HQC-128

**Context:** before PR #91 merged, the user asked which post-quantum hedge costs least, and chose **HQC-128** (NIST's code-based KEM, draft FIPS 207) to replace FrodoKEM-976-SHAKE beside X-Wing. Measured in the scratchpad (`pqbench/`), HQC-128 is cheaper on every overhead but code size:
* key: 2,241 B, not 15,632
* ciphertext: 4,433 B, not 15,792
* about 1 ms per slot in wasm, not 9
* peak memory 56 KB, not 2 MB; no wasm memory kept, not 1.9 MiB
* about +9 KB more gzipped wasm, and +24 KB more server binary

**The trade-offs:**
* It is level 1, below X-Wing's level 3.
* It rests on codes, not lattices, so it also hedges against an attack on plain lattices.
* The crate is a pre-release, `hqc-kem` 0.1.0-rc.3, pinned exactly. NIST's 100 vectors per level pass.

**The design stays:** extras beside the header, device keys beside certificates (`devices/kem/put|get`, `device_kem`), the v2 inbox, the combiner's shape. Only the second KEM, its sizes, the seed derivation, labels, vectors and docs change. Suite 1 changes in place, since no data is deployed.

**Survey (this session):**
* **`hqc-kem` 0.1.0-rc.3's API** (`hqc_kem::hqc128`):
  * `generate_key_deterministic(&[u8; 32])`, so the 88-byte `XOF88` goes away.
  * `EncapsulationKey::try_from(&[u8])`, `Ciphertext::try_from(&[u8])`.
  * `encapsulate_deterministic(m: &[u8; 16], salt: &[u8; 16])` takes its randomness as bytes, so our `Rng` fills them, and the `rand_core10` adapter and dependency go.
  * `decapsulate(&ct)`, with FIPS 207's implicit rejection.
  * The shared secret is 32 B, not 24.
  * Default features `kgen, ecap, dcap, std`; it depends on `rand` 0.10 (no default features), `sha3`, `shake`, `ctutils` and `subtle`. It built for wasm32 in the scratchpad.
* **Where FrodoKEM is named:** 154 files, mostly comments and the getter `frodoPublic` (70 uses in TS tests).
  * zen-core: `kem.rs` (`FrodoKeys`, `FrodoPublic`, `FRODO_*`, `xof88`, the `Adapter`), `sig.rs` (`frodo_seed`, `frodo()`, `frodo_public()`, `frodo_fp`), `keyslot.rs` (`DEVICE_EXTRA_LEN`), `svc.rs` (`INBOX_*_LEN`, `InboxSecret`), `labels.rs` (`DEVICE_KEM_FRODO`, `SVC_INBOX_FRODO`), `vectors.rs`.
  * zen-server: `acl.rs` (`frodo` map, the extra's length), `integrity.rs` (`device_frodo_fp`, the key's length), `lib.rs:284` (header/put's 8 MiB limit).
  * zen-client `session.rs`; zen-wasm `crypto.rs` (`frodoPublic`, `create_device_slot`); zen-proto.
  * TS: `packages/client/src/{client,fs,session}.ts`, `packages/sw/src/enroll.ts`, `packages/svc/src/serve.ts`, `packages/client/test/frodokem.test.ts`.

### 1. Checks before the spec (scratchpad, logged)

* The crates.io source of `hqc-kem` 0.1.0-rc.3 is the same as the KEMs clone's `hqc-kem/` whose KATs passed (959bbcc), by a `diff -r` of `src/`.
* Its constant-time check (`cfg(hqc_checkct)`, the ignored `checkct_hqc128_decoder`) is run if this machine has its tool; otherwise the log says so.

### 2. `spec:` commit

* **formats.md:**
  * **§7.6:** X-Wing + HQC-128, with `ss_h` 32 B.
    ```
    secret = KDF("zen/v1/kem-combine", ss_x, ss_h ‖ FP(ct_x) ‖ FP(ct_h) ‖ FP(ek_h))
    ```
  * **§7.1:** the device's HQC seed is `KDF("zen/v1/device-kem-hqc", secret, "")`, 32 B. `XOF88` is removed.
  * **§7.2:** `hqc_fp` replaces `frodo_fp`; the device public stays 3,234 B.
  * **§6, §12.2:** `hqc_ct_fp` replaces `frodo_ct_fp`; the extra is 4,433 B.
  * **§13.3:** the inbox key is 3,457 B and its ciphertext 5,553 B. The inbox's HQC seed is `KDF("zen/v1/svc-inbox-hqc", seed, "")`.
* **api.md:**
  * §15.2: `devices/kem/put` takes 2,241 B.
  * §4.4: each extra is 4,433 B, and header/put's body limit drops to **2 MiB** (256 extras are 1.13 MB).
* **keyspace.md** and **svc.md §2:** the sizes. `inbox_file` stays; a 6,914-digit hex key is still unwieldy in TOML.
* **suites.md:**
  * The table: keys at rest are "X-Wing + HQC-128 (codes)".
  * The paragraph: why a code-based hedge; why level 1 (the hedge's cost, measured); FIPS 207 is a draft.
* **labels.md** and `labels.rs`, as one change so the registry test passes: `zen/v1/device-kem-hqc` and `zen/v1/svc-inbox-hqc` replace the two `-frodo` labels.
* **TECH_DEBT:** a new `TD-HQC-RC`: `hqc-kem` is a pre-release, pinned. Move to a release and re-run the KATs when one exists, and follow FIPS 207's final text.

### 3. Code (`core:`, `server:`, `client:` commits)

* **The naming convention:** each `frodo` name becomes `hqc`, with the same shape: `HqcKeys`, `HqcPublic`, `HQC_EK_LEN`, `HQC_CT_LEN`, `hqc_fp`, `hqc()`, `hqc_public()`, `hqcPublic` in wasm and TS, and `hqckem.test.ts`. A plain rename, by `sed` over the listed names, then read over.
* **zen-core:**
  * Cargo: `hqc-kem = { version = "=0.1.0-rc.3", default-features = false, features = ["kgen", "ecap", "dcap", "alloc"] }`; `frodo-kem` and `rand_core10` removed.
  * `kem.rs`:
    * keygen from a 32-byte seed
    * encapsulation fills `m` (16 B) and `salt` (16 B) from our `Rng`, zeroizing `m` after
    * decapsulation
    * `xof88` and the `Adapter` removed
  * `sig.rs`: the device's seed by the KDF. Its key pair stays lazy; at 0.14 ms it could be eager, but lazy costs nothing.
  * `keyslot.rs`, `svc.rs`, `labels.rs`, `vectors.rs`, with the vectors regenerated.
* **zen-server:** the lengths through `zen_core::kem::HQC_*`, the error texts, and the 2 MiB limit.
* **zen-client, zen-wasm, zen-proto:** the rename and the docs.
* **TS:** the rename (`frodoPublic` → `hqcPublic`), `no_kem`'s and `no_extra`'s messages, and the comments.

### Tests and controls

* The existing tests carry over with the rename:
  * the combined KEM's unit tests, `combine_binds_every_input` among them
  * the device-slot tests: sizes, a wrong key, compact, tampered, swapped, `join_extra`, the header's extras
  * the vectors
  * `header_extras_follow_the_slots`, `device_kems`
  * zen-client's
  * `hqckem.test.ts` (4)
  * svcvectors' `InboxSecret`
* Size asserts change to HQC's.
* **New:** a unit test that HQC's implicit rejection gives a different secret for a flipped `ct_h`, rather than an error, as the open's fp check assumes.
* **Negative controls,** the same four as 10.7's, each run once and restored, each failing its test:
  1. the combiner without `ss_h`
  2. the server not checking the kem's fp
  3. the open not checking the extra's fp (and `join_extra`'s check)
  4. the inbox on X-Wing alone
* Also run the zen-blk and zen-ublk tests (the FUSE ones here), which 10.7's CI run caught.

### Docs (`docs:` commit)

* **STATS:**
  * §5.9 becomes "Keys at rest with HQC", re-measured in zen-core and zen-wasm as before: keyslot make and open, inbox encaps and decaps, keygen.
  * The sizes.
  * A new table: the comparison of the nine KEMs (every overhead), with the disk-share figures the user asked for.
  * §4 and §4.1: the server binary and `zen_wasm_bg.wasm`.
* **CLIENT.md:** the sizes and `hqcPublic`.
* **spec/OPS.md §10:** "Keys at rest: HQC pitfalls": the pre-release pin, level 1, and the body limit.
* **The log.**

### Verification

* fmt; clippy `-D warnings`: the workspace with all and default features, `--no-default-features`, and wasm32 for zen-wasm and zen-core.
* `cargo test --workspace --features zen-server/test-utils`, and zen-ublk's FUSE device tests.
* `scripts/build-wasm.sh`; `npm run check`; biome and the eleven `tsc -p` projects.
* `npx vitest run packages/client packages/svc packages/git packages/sw apps/echo` 3×, then the full suite once.
* Playwright once, through the temporary config.
* Push, update PR #91's title and description (FrodoKEM → HQC-128, the comparison table), and confirm CI green on both runs.

**Defaults chosen (overridable):**
* **Names say `hqc`,** as they said `frodo`.
* **header/put's body limit is 2 MiB.**
* **The device's HQC key stays lazy.**
* **`inbox_file` is kept.**

## Step 10.8 in detail: SLH-DSA on the trust roots

**Why scoped:** a signature is attacked when it is used, not by recording, so a broken signature can be replaced later by re-signing. What can't easily be re-signed is the **long-lived chains that clients pin**:
* the ACL (the membership log, every version kept)
* signed fs headers

So these, and only these, gain a third, hash-based half: **SLH-DSA**, in one of NIST SP 800-230's smaller parameter sets for limited signing, at level 1 with SHAKE. The user chose these over FIPS 205's SHAKE-128s, whose signatures are 7,856 B. The sets allow at most 2^24 signatures per key, which suits keys that sign only ACL and header versions. Its security rests only on hash functions.

**What stays as now:**
* **Device-level signatures:** commits, checkpoints, sessions, events and db roots stay Ed25519 + ML-DSA-65. They are frequent, and SLH-DSA's size and slow signing would cost on every one.
* **Device certificates** stay too. They are re-issuable, and inside the ACL they are covered by the ACL's own signature.

**Survey (this session):**
* **Who signs the trust roots:** only user identities (admins), never devices.
  * The ACL: `zen-client/src/acl.rs:105`, `packages/client/src/acl.ts:40`, and the test helper `zen-server/tests/common/mod.rs:103`.
  * Headers: `SignedHeader::sign` (`zen-core/src/header.rs:370`), called from `zen-client/src/fs.rs:122` and from wasm's `signHeader` (`zen-wasm/src/crypto.rs:1341`, used by `packages/client/src/fs.ts:266`).
* **Who verifies them:**
  * The ACL: the server (`zen-server/src/acl.rs:282`, version acceptance), `zen-client/src/acl.rs:98`, `packages/client/src/acl.ts:194` (through `zw.verifySignature`), and the vectors' test (`zen-core/tests/vectors.rs:416`).
  * Headers: the server, on `header/put` (`zen-server/src/acl.rs:509`, through `zen_core::header::validate_header_successor`), and clients (`zen-client/src/fs.rs:268`; wasm's `verifySignedHeader` and `validateHeaderSuccessor`, `zen-wasm/src/integrity.rs:380`, `:392`, used by `packages/client/src/fs.ts:196`). (Corrected during the spike: a first reading missed the server's check.)
* **The lengths:**
  * `SIGNATURE_LEN` is checked by `SignedHeader::decode` (`header.rs:420`), checkpoints (`zen-core/src/integrity.rs:431`), device certificates (`sig.rs:289`), and the overheads of `zen-client/src/integrity.rs:30` and `packages/client/src/integrity.ts:86` (checkpoints; unchanged).
  * `PUBLIC_IDENTITY_LEN` is used by `DevicePublic::decode` (`sig.rs:237`), so the device public's layout depends on it.
  * spec/formats.md §7's table (`:196`–`:198`) and the certificate body (`:217`).
* **Where identities come from:**
  * `SigningIdentity::from_seed`: user identities (`zen-client/src/device.rs:40`, `:48`; wasm `crypto.rs:1311`), password identities (`zen-core/src/pwkey.rs:54`, derived at each password sign-in), and devices' signing halves (`DeviceSecret`, `sig.rs:171`).
  * `public()` is called often: fingerprints at sign-in, certificates, the vault (`packages/client/src/local/vault.ts:160`), sessions.
* **The crate:** `slh-dsa` 0.2.0 is still the newest release (crates.io index), and upstream's master (RustCrypto/signatures c988c2c) has no SP 800-230 sets. Its parameter traits (`WotsParams`, `XmssParams`, `HypertreeParams`, `ForsParams`, `HashSuite`) are still `pub(crate)`, and WOTS+ fixes w = 16 (`wots.rs:10`). Master adds `SigningKey::from_seed` and Keccak batching since 0.2.0.

**What the survey changes in the design:**
1. **Only user identities carry the SLH key.** An SLH-DSA public key is the root of the top XMSS tree, so deriving it costs a tree of hashes (tens to hundreds of milliseconds, more in wasm; the spike measures it). Devices never sign trust roots, so their signing halves don't derive one, and the device public stays 3,234 B.
   * `PublicIdentity` gains `slh: Option<[u8; 32]>`. It encodes as 1,986 B without it (devices) and 2,018 B with it (users).
   * `SigningIdentity::from_seed` makes a user identity. `DeviceSecret` uses a new `SigningIdentity::device_from_seed`, without SLH.
   * A user's SLH key is made when first needed and kept (a `OnceLock`, as `DeviceSecret`'s Frodo key), so `public()` pays the keygen once per process. A password sign-in pays it once per sign-in, which the spike's numbers must make acceptable.
2. **The server verifies the third half of both,** since both go through `PublicIdentity::verify` there (ACL acceptance, and `validate_header_successor` on `header/put`).
3. **The signature budget is the signer's to keep.** The versions are inside the signed messages, so the signer refuses to sign past the caps, and verifiers refuse versions past them too. The server's limits are a second line.

### 1. Spike (scratchpad, logged here)

* **SP 800-230's status and its level-1 SHAKE sets:** final, or still the April 2026 draft? NIST's site is blocked here, so the parameters come from public sources reachable here (GitHub, crates, papers' artifacts), each source named in the log.
  * Each set's parameters (n, h, d, h′, a, k, lg_w, m), its signature size, and how security degrades past 2^24 signatures.
  * NIST's vectors, if any are published (ACVP's gen-val JSON on GitHub, for example).
* **The crate:** RustCrypto `slh-dsa` 0.2.0 (above). Its KATs pass for SHAKE-128s, and it builds for wasm32.
* **The choice, in this order:**
  1. **A release with the sets:** use it.
  2. **Otherwise, a patch of the sets' type parameters** (`Shake<N, M>` plus the four trait impls), if every chosen set keeps FIPS 205's w = 16. Use it through `[patch.crates-io]` pinned to a commit of a fork, checked against NIST's vectors, and offered upstream as a PR. TECH_DEBT `TD-SLH-DSA-PATCH` drops it once a release has the sets.
  3. **Otherwise** (another w, no vectors, or the sets withdrawn): use SHAKE-128s for now, and add a TECH_DEBT entry to switch. The log says why.
* **Of the allowed sets,** the smallest signature whose signing in Node's wasm takes at most about 5 s, and whose keygen (the public key) takes at most about 1 s there, since a password sign-in pays it.
* **Timings:** keygen, signing and verifying in Rust and in Node's wasm, for the chosen set and for SHAKE-128s. Also the wasm's growth.
* **The signature budget:** a key's trust-root signatures are at most the ACL versions plus the header versions it signs. The spike computes the bound from the server's limits, and the `spec:` commit caps the chains so that it stays under 2^24 (ACL versions at most 2^22, header versions per fs at most 2^16, and an admin's key signs headers of at most 2^6 fs before the budget is spent), or a per-signer count if the caps are too tight in practice.

### 2. `spec:` commit: done (199f1f1, CI green on both runs)

As the log says: SHAKE-128s, user identities only (`XOF48`), the trust-root signature (11,231 B), no caps.

### 3. Code (`core:`, `server:`, `client:` commits)

* **zen-core** (Cargo: `slh-dsa = "=0.2.0"` with its default features; it built for wasm32 in the spike):
  * `kem.rs`: `xof88` generalized to `xof::<N>` (or an `xof48` beside it), for the 48 seed bytes.
  * `sig.rs`:
    * `SigningIdentity` gains `slh_seed: Option<Zeroizing<[u8; 48]>>` and `slh: OnceLock<slh_dsa::SigningKey<Shake128s>>`. `from_seed` makes a user identity (with the seed); a new `device_from_seed` makes one without it. `DeviceSecret` uses `device_from_seed`. `pwkey.rs` keeps `from_seed` (a user identity).
    * `public()` caches the `PublicIdentity` in a `OnceLock`, so the SLH key's tree is built once per identity.
    * `PublicIdentity` gains `slh: Option<VerifyingKey<Shake128s>>`. `encode` gives 2,018 or 1,986 B. `decode` takes either length; a new `decode_user` takes only 2,018 B.
    * `sign(purpose, msg)`: for `labels::TRUST_ROOTS` (`SIG_ACL`, `SIG_FS_HEADER`), the third half (`try_sign_with_context(SM, b"", None)`); `Error::Param` from a device identity.
    * `verify`: for a trust root, the length must be `TRUST_ROOT_SIGNATURE_LEN` (11,231) and all three halves must verify; for any other purpose, `SIGNATURE_LEN` as now.
    * `verify_device_cert` and `issue_device_cert`: unchanged, but the signer's identity is a user's.
  * `header.rs`: `SignedHeader::decode` checks `TRUST_ROOT_SIGNATURE_LEN`; the tamper test's offset follows.
  * `labels.rs`: `TRUST_ROOTS`.
  * `vectors.rs`: the vectors regenerated (`cargo run -p zen-core --example gen_vectors --features test-utils`); every user fingerprint changes.
* **zen-server:** `decode_user` where a user identity is expected: ACL members (`acl.rs:122`, `:272`), password registration and sign-in (`password.rs:129`, `:165`) and the session's user (`auth.rs:399`). ACL acceptance and `validate_header_successor` (`acl.rs:509`) check the third half through `verify`, with no change of their own.
* **zen-client:** the ACL's member lookups (`acl.rs:53`, `:61`, `:97`) and `integrity.rs:972`, `:1004` use `decode_user`. Signing goes through zen-core.
* **zen-wasm:** `verifySignature` and the header bindings go through zen-core. `SigningIdentity.fromSeed` stays a user identity, and the device secret's binding uses `device_from_seed` through `DeviceSecret`.
* **packages/client:** no code change expected; the sizes in tests and comments follow.

### Tests and controls

* **Unit (zen-core):**
  * a trust-root signature verifies, and is 11,231 B
  * a broken SLH half, a missing one, and a two-half trust-root signature are refused
  * any other purpose refuses a three-half signature
  * a device identity can't sign a trust root (`Error::Param`)
  * a user's public form round-trips at 2,018 B and a device's at 1,986 B; `decode_user` refuses the short form
  * `public()` is computed once (the second call is fast)
* **zen-core's vectors** (Rust and TS), regenerated and checked.
* **The server:** an ACL version and a signed header without the SLH half are refused; a password registration with a device-form identity is refused.
* **End to end:** the existing ACL, header and integrity tests (zen-server, zen-client, packages/client), which now sign and verify three halves.
* **Negative controls,** each run once and restored, each failing its test:
  1. the SLH half not checked in `verify`: the broken-half test
  2. a two-half signature accepted for a trust root: the server's ACL test
  3. `SignedHeader::decode` accepting the old length: the header's tamper test
* **STATS §5.10:** the sizes (identity, signature, an ACL version, a signed header), the admin's signing time natively and in the wasm, a long ACL chain's verify time, the keygen a password sign-in pays, and the wasm's growth.

### 4. Docs (`docs:` commit)

* **STATS §5.10**, as above, with the spike's table and the SP 800-230 estimate.
* **CLIENT.md:** the identity sizes, and that an admin's ACL or header change takes about 1 s more in the browser.
* **spec/OPS.md:** the SLH pitfalls (devices can't sign trust roots; the ACL and header value limits shrink).
* **The log.**

### Verification

* fmt; clippy `-D warnings` (the workspace with all and default features, `--no-default-features`, wasm32 for zen-wasm and zen-core).
* `cargo test --workspace --features zen-server/test-utils`, and zen-ublk's FUSE device tests.
* `scripts/build-wasm.sh`; `npm run check`; then `cargo build -p zen-client` for `rustclient.test.ts`.
* `npx vitest run packages/client packages/svc packages/git packages/sw apps/echo` 3×, then the full suite once. Playwright once.
* CI green on both runs.

**Defaults chosen (overridable):**
* SLH-DSA-SHAKE-128s on `acl` and `fs-header` only.
* Only user identities carry the SLH key; devices don't.
* No version caps (2^64 signatures per key).
* The SLH key and the public identity are cached per identity, not stored.

## Step 10.9 in detail: benches, docs/GIT.md, the outcome

The last step of the milestone. It adds no feature. It measures the three ways in against plain git on a release server, finishes the guide, and closes the milestone. As in 9.5, a fault a bench finds is logged, and the user chooses whether to fix it here or record it as debt.

**Survey (read-only, this session):**
* **What is measured so far** (STATS §5.8). Every figure is from the **debug** server, each from a different test and repo:
  * the helper: `git.test.ts`'s `memory` test, with this repo's history through `ZEN_GIT_BENCH_REPO`
  * the local server: `serve.test.ts`'s `memory` test, the same repo
  * the relay: `relay.test.ts`'s `memory` test, a 6 MB synthetic repo
  * the worker: `repack.test.ts`, with `ZEN_GIT_BENCH_PUSHES`

  No fetch of an incremental push is measured. No repo larger than 6 MB is measured. Nothing runs on CI's runner.
* **The pieces to reuse:**
  * `GitWorld` (`packages/git/test/world.ts`)
  * the helper and hook RSS preload behind `rssLog` (git.test.ts)
  * `VmHWM` with `clear_refs` for long-running processes (serve.test.ts, relay.test.ts)
  * `benchkit.ts`'s `peakRss`, `resetPeak`, `du` and `quantile` (packages/client/test)
  * the release server through `ZEN_SERVE_BIN` (`packages/client/src/testing/server.ts:121`)
* **CI's `files-bench` job** runs by hand only, with the release server and `ZEN_BENCH=1`. Its checkout is shallow, so this repo's history needs `fetch-depth: 0` there.
* **Docs still pending:**
  * GIT.md has no overview comparing the three ways and what each trusts. Each way's own section has its trust note.
  * DESIGN-3 §6 item 10 and the README still say "in progress".
  * MILESTONE-10.md has no Outcome.
  * TD-GIT-SCOPE and TD-GIT-REF-POLICY (spec/TECH_DEBT.md:543, :550) need a final read.

### 1. `test(git):` the bench, `packages/git/test/bench.test.ts`

* **Opt-in:** skipped unless `ZEN_BENCH=1`, as the other benches. It runs with `ZEN_SERVE_BIN` (the release server). The debug server is allowed and stated in the output.
* **Two repos:**
  * **This repository's history:** `ZEN_GIT_BENCH_REPO`, by default the checkout itself when it isn't shallow. It is skipped with a message when it is shallow.
  * **A large synthetic repo, built deterministically from a seed:**
    * 2,000 commits over 2,000 files, with source-like text that deltas the way code does
    * plus 20 binary files of 4 MiB from `keystream`, which don't delta
    * about 100 MB packed; `ZEN_GIT_BENCH_MB` scales it
    * built once per run into the temp dir, with its disk checked by `checkDisk`
* **The paths, each against the same repo, each run 3× (median and range):**

  | Path | Push (a new repo) | Clone (an empty cache or directory) | Fetch (10 new commits) |
  |---|---|---|---|
  | **Baseline:** plain git to a local bare repo (`file://`) | ✓ | ✓ | ✓ |
  | **`git-remote-zen`** | ✓ | ✓ (another member, empty cache) | ✓ |
  | **`zen-git serve`** over SSH | ✓ | ✓ | ✓ |
  | **`zen-git serve`** over HTTP | ✓ | ✓ | ✓ |
  | **`zen-git relay`** (one handler, `window = 1048576`) | ✓ | ✓ | ✓ |

* **Memory** (peak RSS for each operation):
  * the helper and the hook, through the preload
  * the local server and the handler, through `VmHWM`
  * zen-serve itself, through `VmHWM`
* **Disk:** the bytes the server stores per repo (its store dir, through `du`, before and after), and the mirror's size, against the plain bare repo's.
* **What it asserts:** correctness only (`fsck --strict` and the refs of each clone), never a time.
* **Its output:** one JSON line per measurement, parsed into STATS's tables by hand.

### 2. CI: `files-bench` runs it

* The job's checkout gets `fetch-depth: 0`, and `openssh-client` is installed for the SSH and relay rows.
* The step runs `ZEN_BENCH=1 npx vitest run packages/git/test/bench.test.ts` after the other benches.
* One dispatch run, with its figures in STATS beside the local ones.

### 3. `docs:` the guide and the outcome

* **docs/GIT.md:**
  * **A new opening section: "Which way in".** A table of the three ways: who uses it, what they install, what it trusts (where plaintext exists: the member's machine, the laptop's mirror, the handler machine), what the server sees, and the protocols.
  * Then the post-quantum status of each way: TLS's `X25519MLKEM768` to the server, the SSH key exchanges by OpenSSH version, hybrid host and user keys, and the trust roots' SLH-DSA.
  * §8, costs: the release figures from the bench, replacing the debug ones, with a pointer to STATS.
  * §9 and §10: anything new the bench turns up.
* **STATS §5.8:**
  * a new opening table: the three ways against plain git, on both repos, release server, here and on CI's runner
  * the earlier debug-server tables stay, labelled as such
* **The other docs:**
  * spec/OPS.md §9: pitfalls the bench finds, if any
  * CLIENT.md: a link to GIT.md
  * TECH_DEBT: TD-GIT-SCOPE and TD-GIT-REF-POLICY read against the code and updated. TD-MEMORY gets the helper's and the servers' figures.
  * README: "Milestone 10: done", with links to the outcome, GIT.md and STATS §5.8
  * DESIGN-3 §6 item 10: "Done"
  * docs/MILESTONE-10.md: the **Outcome**, as milestone 9's:
    * what was built, step by step (10.1–10.9)
    * the differences from the plan: model (b), the repack stall and its fix, the HQC switch and its revert, SHAKE-128s over SP 800-230, the keccak bump
    * the tests and the negative controls
    * the measurements
    * what stays open: TD-GIT-*, TD-ACL-VALUE, TD-HEADER-VALUE, the kanban race and the port-race patch
  * and this log

### Verification

* `npm run check`.
* The bench twice here with the release server (`cargo build --release -p zen-server`), and once with `ZEN_BENCH` unset (skipped).
* **Negative control:** a clone that drops a ref (one `update-ref -d` on the clone before the check) must fail the bench's ref check.
* The new and changed docs' links resolve (a grep for each anchor named).
* CI green on both runs; the `files-bench` dispatch run green, its figures logged.

**Defaults chosen (overridable):**
* **One bench file, opt-in,** run by `files-bench` by hand. It isn't a gate.
* **About 100 MB for the synthetic repo,** here and on CI.
* **Plain `file://` git as the baseline,** not a stock sshd or `git daemon`.
* **A fault found by the bench** is the user's choice: fixed here, or recorded as debt.

## Step 10.9b in detail: a relayed SSH step reads on as its data is consumed

**Context:** the git bench found the relay pushes at about 3 MB/s (21–38 s for an 89 MB pack, against 3–8 s through the other ways in). The profile above places the limit in the SSH engine: one step reads at most 32 KiB of channel data, since what it leaves unread goes into the sealed state, and each step costs a commit (about 5 ms). The fix lets a step read on through the input it already has, as the application consumes data, so the state stays as small as now. It applies to every relayed SSH service (and to `listen()`), not only git. TLS has the same bound at 16 KiB (§7.1); it stays as it is and in TD-SVC-THROUGHPUT.

**The rule** (svc.md §7.2, "Unread channel data", a `spec:` commit): during a step, when the application consumes a channel's data, the engine reads on through the rest of the step's input. It reads only `CHANNEL_DATA` packets, within the same 32 KiB bound of unread data, and stops before any other message, or while a key exchange or a login question is pending. What it stops before is read by the next step, as now. The step's ack is everything read, so a step that runs again reads the same packets again, and the state is unchanged in form and bound.

### Code

* **zen-svc** (`crates/zen-svc/src/ssh/mod.rs`):
  * `read(buf, now)` gains a data-only mode. In it, each next packet is opened on a clone of `self.rx` (as `scan_ahead` does), and kept (the clone becomes `self.rx`, then `packet()`) only if it is `MSG_CHANNEL_DATA` (94) and fits the unread bound. Otherwise reading stops, without a second decryption of what it keeps.
  * `pub fn read_on(&mut self, buf: &[u8], now: u64) -> Progress`: nothing while `kex`, `auth.ask` or held replies are pending, or after the end; else the data-only read, the rekey check `input()` makes, and the output. Its events are only `Data`.
* **zen-svc-wasm** (`crates/zen-svc-wasm/src/ssh.rs`): `SshConn.readOn(buf, now)`, returning an `SshProgress`.
* **`@zen/svc`** (`packages/svc/src/ssh.ts`):
  * `SshPrepared` keeps the step's input.
  * `Step` tracks how far it has read (`p.consumed` plus what it reads on) and whether reading stopped with input left (`held`).
  * `Channel.ack(n)`: after the engine's `consume`, when that channel has nothing unread, the step reads on (`c.readOn(input.subarray(at), now)`). Its output joins the step's, and every channel view's unread count is refreshed (its cached data dropped).
  * `finish()`: `inAck` is everything read. `again()` uses the last read's `held`.
  * `SshChannel.ack`'s doc: after an ack, `data` may hold more.
* **`@zen/git`** (`packages/git/src/channel.ts`): `GitChannel.step` writes to git's stdin in a loop, while data is there and the stdin's `writableLength` is under 1 MiB, rather than stopping at the first `write()` that returns false (Node's pipe buffer is 16 KiB). Past that, it waits for `drain` and a wake, as now.

### Tests

* **Rust** (`crates/zen-svc/tests/ssh.rs`, the crate's test client):
  1. 1 MiB sent on one channel at once (a channel window to fit): one `input()`, then `consume` and `read_on` in turn, reads all of it in one engine. The bytes are the client's, and the consumed count is all the input.
  2. Data, then the channel's EOF, then a second channel's open: `read_on` stops before the EOF. The channel isn't at EOF until the next `input()`, which reads it and reports its event.
  3. A state taken between two `read_on`s restores, and continues the same.
  4. During a key exchange (the server's rekey), `read_on` reads nothing.
* **TypeScript:**
  * `packages/svc/test/local.test.ts`: OpenSSH `cat` of 8 MiB with a handler that acks all it is given. The steps' count is checked to be under a bound (the 32 KiB rule needs at least 256), and the SHA-256 matches.
  * `packages/git/test/channel.test.ts`: the fake channel reads on as it is acked, and a 2 MB transfer through `cat` takes a few steps, not one per 32 KiB.
* **Unchanged and run:** `apps/echo` (its SSH takeover tests, with two kills mid-`cat`), `packages/svc`, `packages/git` (the relay's takeover tests), `cargo test -p zen-svc` (OpenSSH 9.6), and `openssh_pq` against 10.6p1 here.
* **Negative controls,** each run once and restored, each failing its test:
  1. `read_on` taking any packet: Rust test 2
  2. `inAck` without what was read on: the 8 MiB `cat`'s SHA-256 (bytes read twice)
  3. `ack` not reading on: the steps' bound in `local.test.ts`
  4. `GitChannel` stopping at the first false `write()`: `channel.test.ts`'s steps

### Measured

* The relay alone on the synthetic repo at `window` 1, 4 and 16 MiB, then the whole bench once.
* `apps/echo`'s bench (STATS §5.5: the SSH `cat` at 2.7 MB/s), once.
* One `files-bench` dispatch.

### Docs

* STATS §5.8: the CI runner's figures (above), and the relay's new figures with the earlier ones; §5.5's SSH line.
* GIT.md §7.1 and §8: the relay's costs and its `window` advice. OPS §9: the relay's throughput line.
* TECH_DEBT TD-SVC-THROUGHPUT: what the fix did and what remains (the commit per step, TLS's bound).
* The Outcome and this log, then `cp` to `docs/MILESTONE-10.md`.

### Verification

* fmt; clippy `-D warnings` on zen-svc (default and `--all-features`) and zen-svc-wasm (host and wasm32); `cargo test -p zen-svc` 3×.
* `scripts/build-wasm.sh`; `npm run check`; `npx vitest run packages/svc packages/git apps/echo` 3×.
* CI green on both runs; PR #93's description updated.

**Defaults chosen (overridable):**
* **Data packets only,** and the 32 KiB bound kept, so the state's form and limit don't change.
* **No new limit per step:** a step reads at most the input it has, which the service's `window` bounds.
* **The channel window's formula stays** (svc.md §7.2); GIT.md suggests a larger `window` if the measurements show it helps.

## Verification (each sub-step)
* **Rust:** `cargo fmt --check`; clippy `--all-targets -D warnings` (default, `--no-default-features`, `--all-features`); the touched crates' tests.
* **JS:** `scripts/build-wasm.sh`; `npm run check`; the touched suites 3×, then the full `npx vitest run`; Playwright when the browser is touched.
* **Real tools:** OpenSSH 9.6 and 10.6p1 for SSH; git 2.43 (and CI's) for git.
* **Negative controls:** each new check run once disabled, and its test must fail. The log says so.
* **CI:** green on both runs of each PR.

## Risks
* **`ssh-mldsa44-ed25519` is new** (a working-group draft, enabled in OpenSSH 10.6). Its exact encoding is read from OpenSSH 10.6p1's source and checked by interop, not taken from secondary sources.
* **The remote-helper model** (packs as files) may not support every git feature (shallow and partial clones); the spike says which, and the docs list them.
* **The local server's mirror is plaintext on disk.**
* **A relayed handler sees the plaintext** of every repo it serves.

## Outcome

Done. Milestone 10 keeps git repositories in an encrypted fs and serves them to stock git three ways, with the server blind to names, refs, oids and contents:
* **`git-remote-zen`** (`zen://<host>/<fs>/<repo>`), for a member's own git
* **`zen-git serve`**, SSH and smart HTTP on loopback, for IDEs, containers and scripts on that machine
* **`zen-git relay`**, a relayed SSH service on zen-serve, for teammates' stock git with nothing installed

All three share one core: a bare mirror per repo, synced from zen, with real `upload-pack` and `receive-pack` on it, and a `pre-receive` hook that makes each push one zen transaction (the pack's files, a compare-and-set of the refs and an event). On the way, the relayed-services SSH engine became post-quantum for current OpenSSH, and two hedges went in after a 2026 result against structured lattices: FrodoKEM-976 beside X-Wing for keys at rest, and SLH-DSA on the trust roots.

What was built:
* **Post-quantum SSH** (10.1): `sntrup761x25519-sha512` (both names) and `ssh-mldsa44-ed25519` host and user keys in the engine, the wasm binding and `@zen/svc`, read from OpenSSH 10.6p1's sources and tested against OpenSSH 9.6 on every build and 10.6p1 by hand (the `openssh-pq` job). suites.md's "Post-quantum status".
* **The spec** (10.2, then each step's `spec:` commits): spec/git.md (§1–§13), from a spike with real git that chose the model.
* **`@zen/git`** (10.3–10.6), a new package with two bins, `git-remote-zen` (and `git-remote-zen+http`) and `zen-git`:
  * the helper (`connect`, protocol v2), the vault sign-in, the `git` database (`repos`, `refs`, `packs`, `ssh_keys`, `host_keys`), the mirror and its pid lock, the hook
  * `zen-git setup`, `login`, `head`, `token`, `key add|import|list|remove`
  * `zen-git worker` (geometric roll-ups on `("git", "repack")`, gc a day later), `repack`, and `publish` (a dumb-HTTP public copy)
  * `zen-git serve` (10.5): SSH through our engine and smart HTTP through `git http-backend`, `authorized_keys` and tokens, the `Host` check, one session per fs
  * `zen-git relay` (10.6): logins by keys their members signed, checked against the signed ACL at each login; rights checked before git runs; byte counts in the connection's state, so a step that runs twice is invisible to git; a command cut by a takeover fails cleanly
* **`@zen/svc`** (10.5, 10.6): `listen()` (a layer on a local socket), the SSH `env` request, `SshStep.wakeOn`, `onClose` and `onRelease`.
* **FrodoKEM-976** (10.7) beside X-Wing for device keys, device keyslots and service inboxes, its keys and ciphertexts stored beside the ACL and the header (`devices/kem/put|get`, the header's extras), since a value holds at most 100,000 B on FoundationDB.
* **SLH-DSA-SHAKE-128s** (10.8) as a third half on ACL versions and signed fs headers; only user identities carry the key.
* **The bench and the guides** (10.9): `packages/git/test/bench.test.ts`, run by `files-bench`; docs/GIT.md; STATS §5.8, §5.9, §5.10; OPS §9, §10, §11; CLIENT.md, SVC.md.
* **Reading on within an SSH step** (10.9b, the user's choice to fix the relay's slow pushes here): a step reads all the channel data its input holds as the handler consumes it, not 32 KiB, with the sealed state's bound unchanged (svc.md §7.2). With `window = 16777216` a large push through the relay runs 2–2.5× faster.

Differences from the plan above:
* **The helper is a hidden mirror behind `connect` (model (b)), not packs as files.** The spike showed packs as files lose shallow and partial clones silently; the mirror keeps every feature tested, and it became the local server's and the relay's core.
* **Packs keep git's names, and each repo is a tree of its own** (10.2): node names are sealed, and one tree per repo keeps pushes to different repos from serializing.
* **One repack topic per fs** (10.4), and **a repack is several short commits:** the bench found the first repack, one long commit, losing every conflict to a stream of pushes until the live packs reached 1,600–1,984.
* **Two hedges were added** (10.7, 10.8; the user's choice after the lattice result). The KEM was switched to HQC-128, the cheapest of nine measured, and then reverted to FrodoKEM-976 for its level and maturity (the user's choice). NIST's smaller SLH-DSA sets (SP 800-230) were measured first and set aside: their one level-1 set takes minutes to make a key or sign.
* **The relayed git service runs its steps in a database of its own** (`git-svc`), and **its host keys are in the fs**, readable by every member with fs `read` (git.md §11 says what that allows).
* **`keccak` 0.2.4** (10.8): the lock's 0.2.2 made SLH-DSA and FrodoKEM about twice as slow in wasm.
* **No ref rules** (10.9): the spec had said the local server and the handlers enforce them; there are none, and it says so now.
* **Step 10.9b was added** when the bench found the relay pushing at about 3 MB/s whatever its `window`. Its fix needed a second part found by echo's bench: a step steps again when data it read on is still unread, or a handler that looks once per step waits for input that never comes.
* **Fixed along the way:** a lease test that outran its 300 ms lease on FoundationDB (`sequential_gate_and_fencing`), `named_lease`'s fixed sleep, `s_client_tls12_every_suite_and_group` on newer OpenSSL, and CI pinned to Ubuntu 24.04 when `ubuntu-latest` moved to 26.04 (TD-CI-UBUNTU-2604).

Tests:
* **Rust:** zen-svc's key-exchange, host-key, `env` and reading-on tests against its client, OpenSSH 9.6 and 10.6p1; zen-core's combined KEM, keyslot and trust-root tests and the regenerated vectors; zen-server's `header_extras_follow_the_slots`, `device_kems` and `acl_versions_need_the_trust_root_signature`.
* **TypeScript:** `packages/git/test`: `git.test.ts` (14), `repack.test.ts` (10), `serve.test.ts` (9), `channel.test.ts` (5), `relay.test.ts` (11), and the opt-in bench (2); `packages/svc/test/local.test.ts` (5); `frodokem.test.ts` (4). All with real git (2.43 here, 2.56 on CI) and OpenSSH.
* **Negative controls,** each run once and logged per step: every new check failed with its mechanism off. Three first tries passed their tests and were redone until the test could tell: 10.6's stale ACL, 10.7's extra's fingerprint and 10.8's header length.

Measurements (docs/STATS.md §5.8–§5.10), a release server on 4 cores:
* **This repository's history** (651 commits, 4.6 MB): plain git pushes and clones it in 0.4 s. `git-remote-zen` pushes it in 1.9–2.1 s and clones it in 1.2–1.3 s; the local server clones it in 0.5–0.7 s; the relay in 0.9–1.0 s. A fetch of 10 commits takes 0.1–0.45 s against plain git's 0.03 s.
* **A synthetic 89 MB repo:** the local server's HTTP clone matches plain git (1.6–1.8 s); the helper clones in 4.0–4.5 s; pushes take 5.6–8.3 s locally, and through the relay 30–38 s at a 1 MiB `window` and about 15 s at 16 MiB after step 10.9b (23 s before).
* **Memory:** the helper 90–180 MB, the hook up to 194 MB, the local server up to 147 MB, a relay handler up to 186 MB.
* **Hedges:** a FrodoKEM keyslot takes 5 ms natively and 9–13 ms in wasm; an inbox encapsulation 5 ms per connection; a trust-root signature 0.6–0.9 s natively and 0.8–1.0 s in wasm; a user identity's SLH key about 0.1 s.

What stays open:
* git's scope: push options, signed pushes, LFS, sha256 repos through the servers, SSH certificates, a command that survives a takeover (TD-GIT-SCOPE), and ref rules (TD-GIT-REF-POLICY)
* the relayed services' throughput at the default `window`, the commit per step, and TLS's 16 KiB per step (TD-SVC-THROUGHPUT)
* the ACL's and the header's single values (TD-ACL-VALUE, TD-HEADER-VALUE)
* what grows in the hook and the helper with a large pack (TD-MEMORY)
* the kanban race test (a proposed `racing` patch, on PR #84) and the harness's port race (a proposed patch, on PR #88), each for its own PR
