# Milestone 11.0 plan: an encrypted web-app platform (sharing, lifecycle, code-delivery trust)

## Context

Milestones 10 and 13's placeholder are merged, and 11.1 is filed. Main is at d3ceeec. The user chose to do milestone 11 before 11.1, and to name it **11.0**, so its steps are 11.0.1, 11.0.2 and so on. (Asked as "10.0.1", taken as 11.0.1.)

The placeholder, `docs/MILESTONE-11.md`, lists what zen-serve still lacks to be an encrypted web-app server:
* **code-delivery trust**
* **sharing**
* **lifecycle:** member removal, account recovery, Web Push, log retention and server timers
* **metadata padding**
* **assurance**

The TDs it covers are TOKEN-SCOPES, LOG-RETENTION, BROKER-SERVER-TIMERS, CLIENT-WASM-OPT and SW-IDENTITY.

**The user's answers:**
* **Step 0 goes straight to main** with `[skip ci]`.
* **The trust anchor is a pinned publisher key.** The bootstrap worker pins the release key on first install. A public log of bundle hashes is filed as a TD.
* **Recovery is self-service.** The recovery key also restores the signing identity and gives a new sign-in, with no admin.

**What exists to build on:**
* per-file content keys (7f), so sharing one file needs no format change
* `rotate` and the epoch chain (formats.md §2), with `rekey_after_rotate` `eager`
* credential deletion when a member leaves the ACL (auth.md §4)
* recovery-key keyslots (formats.md §7, type 2)
* the vault (7h)
* signed roots (milestone 6)
* `@zen/sw` and its bootstrap page (spec/sw.md §1)
* the label `zen/v1/sig/app-bundle`, reserved

## The placeholder (docs/MILESTONE-11.md as it was)

A placeholder added during milestone 5 (after step 7e). Milestones 8–11 come at the end of the roadmap ([DESIGN-3 §6](DESIGN-3.md)); their order follows their dependencies: 8 → 9 → 10 → 11, with milestone 6 (signed roots) before 11. The parts that are central, or that the work of milestone 5 would otherwise have to redo, moved earlier: see "Moved earlier" below and [`MILESTONE-5.md`](MILESTONE-5.md) steps 7f–7h and 8.

* **Feature:** what zen-serve still lacks to qualify as an encrypted-storage web-app server:
  * **Code-delivery trust:** signed app bundles, verified by a pinned bootstrap service worker (this reopens DESIGN-3 §0), plus SRI and reproducible builds, with a trust anchor the server doesn't control.
  * **Sharing:** share links that carry a file key in the URL fragment plus a scoped read capability (TD-AUTH-TOKEN-SCOPES); folder shares; sharing with outsiders.
  * **Lifecycle:**
    * member removal: revoke, `rotate`, and fresh file keys on the next write
    * account recovery
    * Web Push with encrypted payloads
    * log retention (TD-LOG-RETENTION)
    * server timers (TD-BROKER-SERVER-TIMERS)
  * **Metadata:** padding options for sizes and page counts.
  * **Assurance:** a threat model of web delivery, audit readiness, and the wasm size (TD-CLIENT-WASM-OPT).
* **Moved earlier:**
  * **7f:** per-file content keys. Sharing one file then needs no format change. The `zen/v1/sig/app-bundle` label is reserved.
  * **7h:** the vault.
  * **Milestone 6:** signed roots, the rollback half of integrity. Its signing keys are reused for bundle signatures.
  * **M9:** the worker that carries the bootstrap.
* **Plan for the rest:** the five areas above, probably split into sub-milestones when planned.

**The rest is planned when the milestone starts.**

## Progress and resuming

**Rhythm (as milestones 8–10):** one sub-step per PR, each planned in detail before it starts. On the user's "go": a `spec:` commit, then the code with its tests and negative controls, then a `docs:` commit. Log the step in the plan file and in this file. Push, confirm CI is green on both runs, and pursue every red to its root cause. Text-only commits carry `[skip ci]`. Stop for compaction, and confirm with the user before implementation begins after one. Approval of a plan isn't a "go" unless the plan says so.

**Branch:** `claude/brave-knuth-gk03mm`. Push with retries (2, 4, 8, 16 s).

**Constraints:** as milestone 10's (no model names in the repo; `CARGO_INCREMENTAL=0`; never `pkill -f`; agents never push; `ZEN_APPS_BUILT=1` for vitest; no data backward compatibility; RAM is a first-class cost).

**Log:**
* **Step 0** (plan): the user's answers: the plan straight to main with `[skip ci]`; a pinned publisher key, with a public log filed as TD-WEB-BUNDLE-LOG; self-service recovery with the key. Approved. `docs/MILESTONE-11.md` renamed to this file; 11.1's order corrected (after 11.0); DESIGN-3 §6, MILESTONE-13 and the README updated; TD-WEB-BUNDLE-LOG filed. Committed and pushed to the branch and to main, with no PR and no CI. Next, on the user's "go": plan step 11.0.1 in detail.
* **Step 11.0.1** (member removal as one flow):
  * **Go** (the user, "Go 11.0.1"). Planned from the code (detail below): no server or format change is needed. Keyslots don't name their member, so the flow sorts them by what they do name: devices through the ACL and the registry, credential slots through the member's credentials.
  * **`spec:`** auth.md §14 "Removing a member" (the flow, the kept, dropped and lost slots, what a removed member keeps), with pointers from auth.md §4 and sw.md §8.
  * **`client:`** `removeMember` (`packages/client/src/members.ts`, `Session.removeMember`) and `Session::remove_member` (`crates/zen-client/src/members.rs`). `rotate`'s callback also gets the old slots (TS), and the Rust client gains `rotate_with`, so a slot is sorted from the header it replaces.
  * **Tests:** `packages/client/test/members.test.ts` (2) and `remove_member_cuts_off_and_rotates` in `crates/zen-client/tests/client.rs`. The negative controls: fs 2, not rotated, still opens to bob's old keys; under `keep`, his old file key still opens the new chunks.
  * **Mutations,** each caught: grants left in the ACL; old slots kept as they were; slots sorted against the old head (bob's device kept, TS and Rust); credential slots not attributed. One mutation survived, a check that the member's own ACL devices were never kept: it was redundant (the new head no longer holds them), so it was removed.
  * **Changed from the plan:** no test of removing the last admin. The `self` refusal already stops a caller from removing themselves, and the server's refusal of an ACL without an admin is its own, tested rule (formats.md §9.3).
  * **Checks:** `npm run check`, clippy, fmt, and the client suites that rotate (keyslots, large, auth, members) all pass locally.
  * **CI green on both runs of d88b97f** (push 52808941079, pull_request 52808970104): 10 success, 6 skipped. **Merged** as PR #95 (2fbb43a).
* **Step 11.0.2** (token scopes, TD-AUTH-TOKEN-SCOPES):
  * **Go** (the user approved the plan, which said its approval is the go). Planned from the code: no ACL or format change. The scope lives in the token's server-side credential record and only intersects the ACL.
  * **`spec:`** auth.md §9.1 "Scopes" (the shape, the intersection, admin only with `admin: true`, identity routes refused, the cost); api.md §3.8 `scope` and its 400s, §3.9 `scope` in listings; TD-AUTH-TOKEN-SCOPES resolved.
  * **`server:`** `TokenScope` and `ScopeGrant` (zen-proto), on `ApiTokenCreate` and `Credential`; `crates/zen-server/src/scope.rs` validates a scope at issue and parses it into bitmasks, cached with the token's `SessionInfo`. `Caller`'s `fs_rights`, `topic_rights`, `has_topic_grants` and `is_admin` are the ACL's AND the scope's; `require_fs` and `require_topic` use them. The three routes that read `caller.acl` directly (`fs/list`, `fs/header/get`, `require_any_right` for checkpoints and the stream) now use them, and `devices/register` and `devices/kem/put` refuse scoped tokens (`require_unscoped`).
  * **`client:`** `createApiToken({…, scope})`.
  * **Tests:** `api_token_scopes` in `crates/zen-server/tests/auth.rs`: validation (400s); reads in scope, writes out of it, fs 2 not widened beyond the ACL's read; topic reads under P only, no append or consume; the stream's subscriptions; checkpoints' "any right" both ways; `fs/list`; identity routes; admin only with `admin: true`, and not for a non-admin; the scope in listings; removal ends the token. The control: an unscoped token of the same member keeps every right. The client's auth test: a scoped token's `fsList`, its listing, a 400, revocation.
  * **Mutations,** each caught by `api_token_scopes`: the scope ignored in `require_fs`, `require_topic`, `is_admin`, `has_topic_grants`, `require_any_right`, `fs/list`, `header/get`; `require_unscoped` a no-op.
  * **Changed from the plan:** no `TokenScope` re-export from `@zen/client`. Wire types come from `@zen/wasm`, as for every other request.
  * **Checks:** `npm run check`, clippy, fmt, the server auth suite (19) and the client auth test (9) pass locally.
  * **CI green on both runs of 9cccd97** (push 52832481040, pull_request 52832516218): client, devices, fdb, pure-rust and rust succeeded; the bench and openssh jobs were skipped. **Merged** as PR #96 (e73b8af).
* **Step 11.0.3a** (share links: the server capability and the client API; 11.0.3b is the viewer page and Playwright):
  * **The user's answers:** two PRs, 11.0.3a and 11.0.3b; both snapshot and live links, snapshot the default, live an opt-in documented as weaker; TD-SHARE-LIVE-MANIFEST filed for an authenticated live link (a format change, for 11.1). **Go** (the user, after the discussion).
  * **`spec:`** auth.md §15, method 7 `share_link` (off by default): the link secret S in the fragment, its token T and share key K; snapshot and live links; what a link may read; expiry, pins, revocation; threats. api.md §17 (`share/create`, `share/get`, reading the content) and `page` on `fs/chunks/get`; formats.md §15 (share parts, sealed kind 12); keyspace.md (`sp`, the share's own upload session); labels.md (`zen/v1/share-token`, `zen/v1/share-key`, `zen/v1/aad/share`); TD-SHARE-LIVE-MANIFEST.
  * **Changed from the plan:** a part's plaintext is a binary record (length-prefixed, as the other formats), not CBOR, since zen-core has no CBOR; it carries the node's meta plaintext rather than separate fields. Pins are capped at `max_commit_ops` (10,000 by default), not 50,000: they are checked in one transaction. A share link is refused on every other route, the public reads included, so an outsider sees no membership.
  * **`core:`** `zen_core::share`: S → T and K, a part's binary encoding and checks, seal and open (kind 12); `spec/test-vectors/share.json`. zen-wasm exports `shareToken`, `sealSharePart`, `openSharePart` and the share wire types.
  * **`server:`** `crates/zen-server/src/share.rs`: `share/create` (limits, pins checked to exist, quota, the 100-credential cap), `share/get`, the share caller (an empty scope plus a `ShareCap`, allowed on four routes only), and the gates in `fs/file/get`, `fs/chunks/get` (with `page`) and `fs/pages/get`, each re-checking the sharer's read in the head ACL. The share's upload session holds its pins and its parts (`sp`). `cred::delete` (revocation, the token sweep of expired links, a member leaving) closes it, and the sweeper's last release round deletes the parts and their quota. `[auth] share_links` is off by default.
  * **`client:`** `shareLink(tree, nodes, {mode, ttlSecs, label})` and `openShare(url, link)` in `packages/client/src/share.ts`. `tree.ts`'s page layout and page checks become plain functions (`layoutOf`, `pageEntriesOf`) that both use.
  * **Tests:** `crates/zen-server/tests/share.rs` (2): create's 400s and 403; `share/get` with `from`; pinned chunks and pages and a pinned page's chunks; the sibling, unpinned ids, a page's chunks without the page, a foreign id under a pinned page, and every other route refused; a member can't call `share/get`; live links follow an edit and refuse the sibling node; the snapshot's pins outlive an edit and the grace period; listing; revocation gives 401 and the sweeper releases the pins and the parts; expiry; the sweeper deleting an expired link; the sharer losing read (403) and leaving (401); the method off. `packages/client/test/share.test.ts` (5): a snapshot of a folder and files (CDC and fixed, inline and paged) round-trips and survives an edit, then revocation; a link reads nothing beyond its share; a live link follows an edit; reordered, dropped and moved parts and a swapped page are detected; a wrong secret, a bad link, expiry, `no_file_key`.
  * **Mutations** (each must fail a test): the chunk pin check, the page pin check, page membership, the live node check, the live chunk list, the route allowlist, the sharer's read, pins kept on revoke, expiry ignored, parts kept by the sweeper, the token sweep skipping share links, `i` or `n` dropped from the AAD, the client's page digest check. All caught but one: giving share callers the sharer's full rights (no empty scope) survives alone, because the route allowlist already stops every route that would use them; with the allowlist also off, it is caught. Both stay, as defence in depth.
  * **Changed from the plan:** the client API is `shareLink(tree, …)` rather than `Session.shareFiles(fs, tree, …)`: a tree already knows its fs. `openShare` reads whole files (`read`); the viewer's streaming comes with 11.0.3b. A link's `share/create` takes the server's ordinary body limit, not the 16 KB limit of the auth routes.
  * **Checks:** `npm run check`, clippy with `-D warnings`, fmt, the server's share, auth, api and fs suites and its unit tests, and the client's share, tree, large, auth and readahead suites pass locally.
  * **CI:** the first run on 101d433 failed in `rust` and `pure-rust`, in a zen-proto unit test that still expected method id 7 to be unknown; it was missed locally because only the server's and zen-core's tests had been run. Fixed in dc1406b, after `cargo test --all` and workspace clippy passed locally. **CI green on both runs of dc1406b** (push 52843763193, pull_request 52843771559): 10 success, 6 skipped. **Merged** as PR #97 (cc4fe50).
* **Step 11.0.3b** (the share viewer page, media through the worker, Playwright):
  * **The user's answers:** the page works on both origins (the content origin's `/_zen/share.html`, and a copy under the app origin's `unencrypted_dir`); media streams through the content origin's worker. **Go** (the user).
  * **`spec:`** sw.md §10: the viewer page, its two homes, the secret taken from the fragment and removed from the address bar, the handoff to the worker (`zen-share`, a slot per page load), `/~share/<slot>/<path>` under §4's headers with ranges for snapshot files and none for live ones, `?download=1`, recovery after a worker restart (`zen-share-ask`), errors (`share-ended`, `share-gone`), and what shared pages can and can't reach. auth.md §15 "Viewing"; api.md §10's content-origin files.
  * **Changed from the plan:** a live file re-keyed (`key_changed`) is 410 `share-ended`, not the integrity page: auth.md §15 already counts it as the end of a live link. The worker answers the handoff with the entries, so the page on the content origin needs no wasm of its own for the list.
  * **`client:`** `openShare` gains `stream(path, {offset, length, readAhead})` and `size(path)`: windows of whole chunks as `Tree.readStream` (64 KiB doubling to 4 MiB, 3 ahead), only the pages a window touches, each checked against the part's manifest, a memo of 256 checked pages per share. `read` is the stream collected. A live file is read whole (a range is `bad_request`). `shareUrl(viewer, link)`.
  * **`sw:`** `packages/sw/src/share.ts`: the worker's slots (at most 16, least recently used dropped), `shareMessage` (a window of the content origin only), `askWindows` (`zen-share-ask`, the first link wins, 2 s), `/~share/<slot>/<path>` with §4's headers, ranges, ETag and `If-None-Match` for snapshot files, live files whole with `Accept-Ranges: none`, `?download=1`, the expiry checked by the clock before any fetch, and sw.md §10's errors. `web/share.html` and `share.ts`: the viewer on both origins, the DOM built from `createElement` and `textContent`. `build-sw.mjs` builds it.
  * **Tests:** `packages/client/test/share.test.ts` (6): ranges at page edges, across pages and at the ends for fixed (inline and paged) and content-defined (inline and paged) files, a range in the last page fetching that page only and once, a live range refused, a swapped page refused inside a window, `shareUrl`. `packages/sw/test/share.test.ts` (8), over a fake share: the handoff's checks, the answer, asking the windows, headers, ranges, validators, downloads, live files, refused paths and methods, recovery and `share-gone`, the slot limit, and the error mapping. `packages/sw/e2e/share.spec.ts` (6, Chromium, fresh contexts, no account): on the content origin a folder snapshot's list, text, image, audio seeking through 206s from the worker, streamed downloads, a shared page whose script doesn't run; a one-file link can't reach its sibling (404 from the worker, 403 from the server); expired and revoked links end (410 `share-ended`); a live link follows an edit; a stopped worker asks the open page again, and gives `share-gone` when no page holds the slot; on the app origin, the list, a preview and a download with no worker.
  * **Mutations** (each must fail a test), all caught: the page digest check skipped, no page memo, the offset ignored in a window, a live range allowed (client); `zen-share` from another origin, live files with ranges, `Content-Disposition` dropped (sw unit); the share responses without the sandbox headers, ranges ignored, `Content-Disposition` dropped, `zen-share-ask` not tried, the fragment left in the address bar (Playwright). A download of an `application/octet-stream` file doesn't tell whether `Content-Disposition` was sent (Chromium saves it anyway), so the e2e test also downloads a text file.
  * **Changed from the plan:** no client check that a manifest's chunks add up to its size: zen-core already refuses such a part when it opens (`AnyManifest::decode`), so the mutation that dropped the check couldn't fail any test. A page the active worker doesn't control (a hard reload) asks it to claim it (`zen-claim`, added to sw.md §10). A dot segment can't reach the worker: URL parsing resolves `..` and `%2e%2e` first.
  * **Checks:** `npm run check`; the client's share suite and the sw unit suites (45) pass; Playwright's `sw.spec.ts` and `share.spec.ts` (14) pass locally. No Rust changed.
  * **CI green on both runs of 6e062e8** (push 53049818912, pull_request 53049847219): client, devices, fdb, pure-rust and rust succeeded; the bench and openssh jobs were skipped. **Merged** as PR #98 (feba8dd).
* **Step 11.0.4a** (account recovery: zen-core, the server and `@zen/client`; 11.0.4b is the identity in the vault and an app's "Enable viewing" button):
  * **The user's answers:** the code is grouped base32; the fs opens again through a recovery device; TD-SW-IDENTITY is closed by option 1 with an app button (11.0.4b). **Go** (the user, after a compaction).
  * **`spec:`** formats.md §7.7 (the recovery key R, the recovery device and the sealed identity it derives, the code: Crockford base32 of R and a 3-byte check, 14 groups of 4) and §10's recovery-session purpose, with §6's note pointing to it; auth.md §16, method 8 `recovery_key` (on by default, never the default): setting up, recovering, restoring the identity in another session, a limiter per client address, leaving and removal, threats; auth.md §1–§4.1, §12 and §14 updated; api.md §3.17–3.19 (`recovery/set`, `recovery/session`, `recovery/identity`), `sealed_identity` in the Session and a §15.2 note; labels.md (`recovery-device`, `recovery-seal`, `recovery-code`, `aad/recovery-identity`, `sig/recovery-session`).
  * **`core:`** `zen_core::recovery`: R derives the recovery device and the seal key; the identity seed sealed under `user_fp` and `device_fp`, and checked against `user_fp` once opened; the code and its lenient reader; the recovery-session signature. A user identity now keeps its seed, so a key seals the identity itself. Labels; `spec/test-vectors/recovery.json`. zen-proto: `AuthMethod::RecoveryKey` (8), the recovery wire types, `sealed_identity` in `Session`.
  * **`server:`** `crates/zen-server/src/recovery.rs`: `recovery/set` (an interactive session; the certificate checked against the caller's identity; the device registered and the credential stored, the previous one deleted with its sessions, in one transaction), `recovery/session` (challenge, origin, credential, member, a recovery-session signature; one 401; method 6's limiter keyed by a hash of the client's address), `recovery/identity`. `[auth] recovery_keys` (on); method 8 in `IMPLEMENTED`. The registry's writes are now `integrity::register_in`, shared with `devices/register`.
  * **`client:`** the wasm `RecoveryKey` handle; `session.setupRecovery({identity, fs})`, `client.signInRecovery(code)` (the session holds the identity and the recovery device, so `fs.unlock()` opens its slot), `session.restoreIdentity(code)`; `bad_code` for a mistyped code.
  * **Tests:** zen-core's unit tests (the code round-trips and reads leniently; every single substitution refused; bad lengths and characters; a sealed identity opens only for its member and key, with every byte flipped and a forged seed under the right fingerprint; the purpose) and the vectors. `crates/zen-server/tests/recovery.rs` (4): the whole flow (info, set, the registry, the listing, sign-in with the sealed seed, `identity`, device-session and password-session signatures refused, an unknown key and a malformed id, replacement ending the old key's sessions, re-setting the same device, removal, leaving the ACL); `set`'s 400s, 409 and 403s; the address lock; the method off. `packages/client/test/recovery.test.ts` (6): an admin loses every device and recovers with the code alone (reads and writes the fs, enrolls a device whose certificate verifies against her ACL identity); a member recovers once an admin adds the slot; `restoreIdentity`; a rotation keeps a remaining member's recovery device and drops the removed member's; a removed member's key gets 401; a typo is `bad_code`, and repeated wrong codes get 429.
  * **Mutations,** each caught: the code's check skipped, `openIdentity` not comparing the fingerprint (zen-core); the limiter not counting, `set` accepting another member's certificate, the session accepting a device-session signature (server); `removeMember` ignoring registered devices, `unlock()` ignoring the recovery device, `setupRecovery` adding no slot (client). The AAD without `user_fp` survives zen-core's unit tests, because the fingerprint check after opening refuses the swapped seed anyway; the vectors catch it.
  * **Changed from the plan:** `sealIdentity` takes the identity rather than its seed (a user identity keeps its seed). `recovery/set` also returns `replaced`, and `recovery/identity` the device's fingerprint. A member's slot is added by an admin from `setupRecovery`'s `devicePublic`, with the device's FrodoKEM key already on the server, rather than a prepared slot. The limiter's 429 message no longer names a login name.
  * **Checks:** `cargo test --all`, workspace clippy with `-D warnings` and fmt; `npm run build:wasm` and `npm run check`; the client's recovery, auth, members, keyslots, unlock and vault suites (42) pass locally.
  * **CI green on both runs of 6c22f1e** (push 53174726219, pull_request 53174756571). The push run's `client` job failed once in the kanban race ("two concurrent moves of one card", runs `[1, 4]`, its fourth failure; not this PR's code) and passed on its one re-run; the cause and a test-only fix are noted on the PR, and the fix goes in its own PR. **Merged** as PR #99 (cad1622). Next: the kanban race fix, then plan step 11.0.4b in detail.
* **The kanban race fix** (test-only, its own PR, between 11.0.4a and 11.0.4b):
  * **The cause:** `racing` in `apps/kanban/test/kanban.test.ts` patched `Db.transaction` on each instance and counted every call. A transaction `@zen/db` starts by itself during the race (its catalog, events, schedules and `Table` methods all go through `this.transaction`) counted as one of the move's runs, with no retry recorded, and could open the gate early. The four failures: `[2, 3]` (milestone 8), `[1, 3]` (milestone 10, PR #84), `[1, 4]` (PR #99's push run).
  * **The fix:** `racing` runs its moves in an `AsyncLocalStorage` context; only transactions started inside it count and wait at the gate. Others pass through, each noted in the assertion's message with its call site, and a retry outside the race is marked so.
  * **Controls:** a stray `a.transaction` from a timer scheduled outside the race passes with the fix and fails with the old count-everything helper (`[2, 2]`, the CI failure's shape); `moveCard` reading the card outside its transaction fails the `[1, 2]` assertion (`[2, 4]`).
  * **Checks:** the kanban suite passed 10 of 10 runs locally, 4 of them under CPU load; `npm run check`.
  * **CI green on both runs of 0a8637d** (push 53244062259, pull_request 53244080275), first attempt each. **Merged** as PR #100 (1d38f60). Next: step 11.0.4b.
* **Step 11.0.4b** (the identity in the app's vault, and kanban's "Enable viewing"; TD-SW-IDENTITY option 1 with an app button):
  * **The user's answer** on members who aren't admins: **an admin approves**. Their viewer can't finish alone: a device sign-in needs its certificate in the signed ACL, and a keyslot a header write, both admins' only.
  * **`spec:`** zendb.md §9.3 (the vault's `identity` record, `1 ‖ seed(32)`, read as absent unless it is the session's member; the `signer` record listed too) and sw.md §8 (the identity restored once from the recovery code and kept; a member's enrollment leaves the keyslots and the ACL entry; `approveViewer`; the cost of keeping the identity).
  * **`core:`/`wasm:`** zen-core's `user_seed` is public, and the wasm `SigningIdentity` has a `seed` getter (secret, for the vault).
  * **`client:`** `vault.saveIdentity(identity)` and `vault.identity(userFp)` (the caller frees it; another member's reads as absent).
  * **`sw:`** `enrollViewer` adds keyslots only when the member is an admin or `admin` is given (`Enrolled.slots`). `approveViewer({session, admin, user, fp, fs})`: the registered certificate (`devices/get`) checked against the member's identity in the verified ACL head and against the device, added to their entry, and a slot on each fs without one; idempotent.
  * **`apps:`** kanban's `src/viewing.ts` and migration 3 (`viewers`, the waiting viewers); the page's "Enable viewing" (a code field only while the vault holds no identity; the content origin and the admin check looked up at load, so the click opens the popup within its user activation) and an admin's list with Approve buttons. `boot` puts the vault (`vault/<app>`) on the context. The harness: `startWorld({content, recovery})`, a content origin on `view.localhost` with a copy of packages/sw/content; the admin signs in as `admin`; recovery codes for the members named.
  * **Tests:**
    * vitest, the vault (4 new: the identity on each of the 3 backends, round-tripping and signing as the member, per name, forgotten; another member's and malformed records read as absent)
    * vitest, enroll (2 new, 1 renamed): a member's enrollment writes no header and changes no ACL, registers the device, is locked until `approveViewer`, then serves; approving again changes nothing; an unregistered device, a certificate claimed for another member, a forged one and one naming another device are refused; an admin's session without `admin` gets its slots
    * Playwright `apps/kanban/e2e/viewing.spec.ts`: alice attaches a file, a mistyped code is refused with no popup, the code enrolls the viewer (pending), a reload asks for no code, her worker answers 503 `locked`, the admin approves in their own browser, and the worker serves the attachment. Passed 4 of 4 repeats.
  * **Mutations,** each caught: the vault not keeping the identity; its fingerprint check skipped; `enrollViewer` adding slots for a member; `approveViewer` skipping the slot, accepting any member's certificate, or skipping the device check (vitest); kanban not writing the waiting row, or ignoring the kept identity (Playwright).
  * **Changed from the plan:** `identity(userFp)` takes the member's fingerprint, so the check is the vault's and no caller can skip it (kanban's `storedIdentity` became that call). The admin check in `enrollViewer` reads the verified ACL head. The apps' tsconfig gained the `@zen/sw` path (the bundler already had it).
  * **Checks:** `cargo test --all`, workspace clippy with `-D warnings` and fmt; `npm run build:wasm` and `npm run check`; the apps', vault, recovery and sw vitest suites (194); Playwright's apps and sw projects (31, the bench skipped).
  * **PR:** [kkontosis/zen-serve#101](https://github.com/kkontosis/zen-serve/pull/101). CI green on both runs of 0217d65 at the first attempt (push 53293678677, pull_request 53293709684). Merged as 35be409.
* **Step 11.0.5a** (log retention, TD-LOG-RETENTION and TD-DB-RETAINED; 11.0.5b is the server timers):
  * **The user's answers:** two PRs. Retention comes in layers: the server config's forced caps, an admin's rule (for the fs or one topic), a member's rule (one topic, with `append`), and the server's default. The stricter rule wins, limit by limit. The default is a cap that ships enabled, **1 GiB per topic**; admins may raise it, never past the forced caps. Ages work in every layer, `30d` included.
  * **zen-db too** (the user's "go on the TD now", before the push): the TD folded into this PR. `on` stops by default, with `onRetained: 'resume'` as an option. Loro is protected by a retention hold, the user's choice over a consumer group, which would have needed a lease and a consume step per covered event.
  * **`spec:`**
    * keyspace.md §3.2: `tb`, `rt`, `ra`, `raf`, `rf` and what a trim removes.
    * api.md: §7.3 (the layers, the floor, the sweeper, `retention/set`, `retention/get`, `trim`), 410 `retained`, `trimmed_to` in `log/read`, `consume/cursor` and the stream's `err`.
    * operations.md §10: `[retention]`, sizes and ages, `"none"`.
    * formats.md §14.4: `trimmed_to` counts as reached for a topic's pins.
    * Holds: keyspace.md `rh`; api.md §6 (`holds`) and §7.3 (in the floor, at most 16, `passed_holds`, listed by `get`).
    * zendb.md §9.2 (exact-topic subscriptions through the owner, `end` with `trimmed_to`), §11.2 (`onRetained`), §20.2 and §20.5 (the Loro hold, the lost-range warning).
  * **`proto:`** `RetentionPolicy`, `RetentionSet`, `RetentionGet`, `Retention`, `Trim`, `Trimmed`, `Hold`, `HoldInfo`, `Commit.holds`; `trimmed_to` in `ErrorBody`, `LogEvents`, `Cursor` and `Frame::Err`.
  * **`server:`**
    * `config.rs`: `[retention]` with its parsers.
    * Each append adds to `tb`.
    * `retention.rs`: the rule, the floor, the batches, `relocate`, the sweep and the three endpoints.
    * `log/read` and topic subscriptions answer 410 below `rf`; the cursor reports `trimmed_to`.
    * `retention` is listed in `/v1/info` features.
    * Holds: applied in the commit (topic `append`, raised never lowered, released with no offset, at most 16 a topic), read conflict-tracked by the trim's floor.
  * **`client:`**
    * `topic.setRetention/retention/trim`, `fs.setRetention` and `days()`.
    * `ZenError.trimmedTo`, from HTTP and stream errors.
    * The chain check and `verifyHead` count `trimmedTo` as reached.
    * `topic.holdIn(tx, name, offset)`; the stream target `{fs, id}`, one topic by raw id.
  * **`db:`**
    * `OnOptions.onRetained`: `resume` handles what was received, moves a durable cursor to `trimmedTo` in its own transaction, and subscribes after it.
    * The proxy's owner subscribes to an exact topic by id, not by prefix. Before, a follower tab skipped a trimmed range with no error. `end` carries `status` and `trimmedTo`.
  * **`loro:`** `LORO_HOLD`. Outbox sends carry the hold at zero until a snapshot is known, and both compaction paths move it to the row's offset. A tail read told `retained` warns and goes on.
  * **Tests:**
    * Rust `tests/retention.rs` (9; the `fdb` job runs it on FoundationDB, with a second node):
      * the layers and who may set them
      * a size cap, with every index and counter
      * 410 on reads and subscriptions
      * an age cap on the version clock
      * the floor of a `sequential`, a `single_key`, a `per_key` and a `partitioned` group (an idle partition, before and after its index) and a `broadcast` one
      * a forced trim passing three groups that then continue
      * three sweeps at once removing each event once
      * a hold keeping what follows it, only moving forward, released, at most 16, needing `append`
      * a forced trim passing a hold and naming it
    * The config parser: 1 new unit test.
    * vitest `packages/client/test/retention.test.ts` (4): the layers through the client; a trim, a read and a subscription told `retained`; a forced trim and a group continuing; a pinned head removed by retention, not a rollback.
    * vitest `packages/db/test/retained.test.ts` (6): stop by default; resume with a durable cursor, then a restart with nothing twice; resume with nothing after the gap saving the cursor; a plain handler; through a follower tab (told, then resumed); `table.on`. The fake locks and bus moved to `test/tabs.ts`, shared with `proxy.test.ts`.
    * vitest `packages/loro/test/loro.test.ts` (2 new): the hold keeping every update before a snapshot, then what it covers going, and fresh loads with every edit; a forced trim past the hold giving a warning and a load.
  * **Mutations,** each caught:
    * Rust (13): the floor ignored; `per_key` left out of it; an idle partition holding it; a member's rule above the default; an admin unable to raise it; the forced cap not binding admins; `gl`, `lp`, `tb` or the quota counter not trimmed; `tb` not counted on append; no 410; no relocation of `per_key` keys.
    * Rust, holds (5): ignored by the floor; moving back; a forced trim not naming them; no limit; no `append` needed.
    * TS (4): the chain check or `verifyHead` ignoring `trimmedTo`; the HTTP or the stream error dropping it.
    * TS, zen-db and Loro (8): the `{fs, id}` target read as a prefix; `resume` saving no cursor; `resume` acting as `stop`; the proxy back on prefixes; `end` dropping `trimmedTo`; Loro's first hold skipped; compaction not moving it; a lost range failing the load.
    * One missed, on code that could never run: resuming after the newest event received, when a stream behind `trimmedTo` has received none past it. The code was removed.
  * **Changed from the plan:**
    * `retained_from` became `trimmed_to`: the newest removed event. A reader resumes after it, and it doubles as the server's statement that the topic got that far, which integrity pins need.
    * `log/read` returns `trimmed_to` too.
    * The floor is each group's next undelivered event, not its cursor: an idle partition's cursor never moves, and would have stopped every trim.
    * `"none"` turns a `[retention]` limit off, since `default_max_bytes` is 1 GiB even when absent.
    * `verifyHead` needed the 410 handled (the vitest caught it).
    * TD-DB-RETAINED was filed, then closed in the same PR (see "zen-db too").
    * TD-DB-PARTS-RETAINED filed: trimming an event leaves its body parts in KV, and Loro's large updates have no `ttl`.
    * A forced trim names the holds it passed in their own field, `passed_holds`, not as prefixed names in `passed`.
    * The second node runs inside `tests/retention.rs` (on FoundationDB) rather than in `multinode.rs`.
  * **Checks:** `cargo test --all`, workspace clippy with `-D warnings` and fmt; `npm run build:wasm` and `npm run check`; `npm run build`; the whole vitest suite (795 passed, 25 skipped); Playwright's smoke, apps and sw projects (32, the bench skipped).
  * **PR:** [kkontosis/zen-serve#102](https://github.com/kkontosis/zen-serve/pull/102). CI green on both runs of 477bd7d at the first attempt (push 53322733263, pull_request 53322769479). Merged as 71ff74e.

## Steps (one PR each, each planned in detail when it starts; the order is a proposal)

**11.0.1, member removal as one flow** (lifecycle):
* `removeMember` in `@zen/client` and the Rust client:
  * an ACL version without the member, which already deletes their credentials and sessions
  * their keyslots and device slots dropped from each fs header they held
  * `rotate` on each of those fs
  * `rekey_after_rotate` honoured, with `eager` recommended in the docs
  * their worker viewers (sw.md §8) removed with them
* **Tests:**
  * the removed member's every credential and session gets 401
  * a write after removal is unreadable with their old keys, under both fs keys and file keys
  * a negative control: without `rotate`, they can still read it
* **Docs:** what a removed member keeps (NK, old content, the counts G2 describes)

**11.0.2, token scopes** (TD-AUTH-TOKEN-SCOPES):
* **Decided in the spec step, proposed:** an optional `scope` in the token record that only narrows the member's rights:
  * fs ids, each with `read` or `write`
  * topic prefixes
  * a rights mask

  It is enforced in `Caller::require_*`. The ACL stays the only source of rights, since a scope can't widen them.
* **Tests:** every route refuses outside the scope; the member's own removal still ends the token.

**11.0.3, share links and folder shares** (sharing; builds on 11.0.2), in two PRs (the user's choice): **11.0.3a**, the spec, the server and the client API, with Rust and vitest tests; **11.0.3b**, the viewer page (`/_zen/share.html`) and Playwright in a fresh browser. As planned at the start (the design changed in 11.0.3a, below):
* **A file share:** `https://<app>/#s=<capability>&k=<file key>`
  * The key lives in the fragment, which never reaches the server.
  * The capability is a scoped, expiring read token for one file's node and its chunks. Server-side scopes are per fs, so a scope narrower than an fs (a node, or a subtree) is this step's spike.
* **A folder share:** a sealed share manifest that lists the folder's nodes and their file keys, under a share key carried in the link. It is taken at the time of sharing. A live folder share is a separate fs.
* **Sharing with outsiders:** the link works with no account; revoking the link revokes the token.
* **Tests:** Playwright opening a link in a fresh browser; an expired link and a revoked link refused; a link to one file can't read its sibling.

**11.0.4, account recovery** (self-service, the user's choice):
* The recovery-key slot also seals the member's identity seed (the hybrid signing identity).
* A recovery sign-in method: proving the recovery key's derived key to the server, as a credential of its own (auth.md §4.2), gives a session that can register new credentials and devices.
* The recovery key is shown once in a human-readable encoding (formats.md §7 left this to a later milestone: words or grouped base32).
* Pairs with TD-SW-IDENTITY's option 2 or 1, decided in the spec step.
* **Tests:** lose every device, then recover with the key alone: sign in, open the fs, sign as the member. A wrong key is refused, at the server's rate limit.

**11.0.5, log retention and server timers** (TD-LOG-RETENTION, TD-BROKER-SERVER-TIMERS), in three PRs (the user's choice): **11.0.5a** retention, **11.0.5b** timers, **11.0.5c** the parts retention leaves behind (TD-DB-PARTS-RETAINED, added after 11.0.5a). As planned at the start (11.0.5a's design is below):
* **Retention:** per-topic retention by age or size. It trims only below the slowest group's cursor unless forced. A `retained_from` offset gives readers below it a clear error. The sweeper trims `log`, `lk`, `gl` and `lp` together with the quota counters. An admin can trim on demand.
* **Timers:** `deliver_at` on appends, visible once due by the commit-version clock (DESIGN-3 §3.1). zen-db's scheduler becomes a thin wrapper over it.
* **Tests:** lagging consumers; across nodes and a failover on FoundationDB.
* **Parts (11.0.5c):** a trimmed event's body parts go with it, for Loro's large updates and for other zen-db messages with no `ttl`. Designed in its own step, with the user's answers first.

**11.0.6, Web Push with encrypted payloads:**
* A subscription (RFC 8030 endpoint and RFC 8291 keys) stored per member and device, watching topics.
* The server's VAPID key (RFC 8292) is created once per cluster.
* On an append, the server sends a push whose payload is a sealed notice (the topic and offset, or the app's own sealed bytes), encrypted again with RFC 8291 `aes128gcm`. The push service sees only ciphertext.
* **Tests:** a local mock push service in CI, and Playwright receiving a push in Chromium if the runner allows. Delivery stays at-most-once, as the docs say.

**11.0.7, signed app bundles and the pinned bootstrap worker** (code-delivery trust; this reopens DESIGN-3 §0):
* **A bundle manifest:** each file's path and hash, the version and the previous version's hash. It is signed with `zen/v1/sig/app-bundle` by a release key, hybrid like the trust roots.
* **The bootstrap worker:**
  * on first install, it pins the release key (trust on first use)
  * after that, it serves only files whose hashes are in a bundle signed by that key, with versions only moving forward
  * a key change needs a bundle signed by both the old key and the new one
* **Also:** SRI on the bootstrap page, and reproducible builds (CI builds twice and compares the hashes).
* **Tests (Playwright):** a server that swaps one file is refused; a rollback is refused; a key rotation is accepted; an unsigned bundle is refused.
* **The threat model of web delivery,** in a new doc:
  * what first use trusts
  * what a compromised server can still do
  * that a public log is TD-WEB-BUNDLE-LOG

**11.0.8, metadata padding:**
* Optional fs policies:
  * chunk and manifest lengths padded to buckets (Padmé or powers of two)
  * page counts padded
  * padding nodes
* Each policy's cost in bytes is measured.
* **Tests:** the server's view of sizes matches the bucket; the content round-trips.

**11.0.9, the wasm size, assurance, the outcome** (TD-CLIENT-WASM-OPT):
* `wasm-opt -Oz` (or `opt-level = "z"`) for `@zen/client`'s and `@zen/svc-wasm`'s modules, with sizes and the Argon2id, ML-DSA and TLS/SSH timings measured before and after
* an audit-readiness checklist
* the docs: STATS, CLIENT.md, OPS pitfalls, TECH_DEBT (with TD-SW-IDENTITY closed or narrowed by 11.0.4), README, DESIGN-3 §6, and the Outcome

**Defaults chosen (overridable):**
* Token scopes narrow the member's rights; nothing goes into the ACL.
* A folder share is a snapshot; a live one is a separate fs.
* Web Push is at most once.
* Milestone 11.1 comes after 11.0.


## Step 11.0.5a in detail: log retention

* **Found in the code:** a lagging group's committed cursor isn't what it still needs. A `partitioned` group's idle partition keeps its start cursor forever, and a `per_key` group's committed keys leave no trace below the ready list. So the floor is, per group, the oldest event it hasn't delivered and committed. Integrity pins (formats.md §14.4) treated a removed head as a rollback.
* **The design** (api.md §7.3):
  * **The rule**, per limit: `min(forced, admin-topic else admin-fs else default, member)`.
  * **Trims** run oldest first, in transactions of at most 1,000 events, with a conflict-tracked read of the log range and of the topic's groups. Nodes sweeping at once remove each event once, and a group created meanwhile makes the trim retry. Cursors are read without conflict: they only move forward, so a stale one holds more back.
  * **A forced trim** moves each `per_key` key past the removed events and drops its claim; lease groups read on from their old cursor to the oldest kept event.
  * **Reads** after an offset below `trimmed_to` get 410 `retained`; from the start, none.
* **zen-db under retention** (zendb.md §9.2, §11.2, §20.5):
  * `on` isn't a group, so retention doesn't wait for it. It is told, and stops or resumes.
  * A follower tab's topic subscription used to become a prefix subscription on the owner, which skips trimmed events silently. It is now made on the exact topic.
  * A Loro document's updates newer than its snapshot are its only copy, so a **retention hold**, a server primitive the floor respects, keeps them. It only moves forward, so compacting clients need no coordination.
* **Cost** (docs/STATS.md §3): one atomic add per append; about 100 bytes per topic; a sweep pass reads up to 1,024 topic counters per fs; a hold is one key, read by each trim batch.

## Step 11.0.4b in detail: the identity in the app's vault, and "Enable viewing"

* **Found in the code:** `enrollViewer` always wrote keyslots, so a member's enrollment failed with 403 (only admins write fs headers, api.md §4.4); sw.md §8 had assumed only the ACL needed an admin. `devices/get` looks devices up by fingerprint, so which viewers wait is the app's to record. The wasm identity couldn't give its seed back.
* **The design** (sw.md §8, zendb.md §9.3): the app restores the member's identity once from the recovery code and keeps its seed in the vault, under the device layer; a member's viewer is certified, registered and published, and an admin's `approveViewer` adds the ACL entry and the keyslots after checking the registered certificate.
* **Cost:** 33 bytes sealed per kept identity. An identity in memory is about 4 KB (its SLH-DSA key only made for ACL signatures), held only while enrolling or approving. One small row per waiting viewer.
* **Milestone 11.0.4 is done:** a member who lost every device gets back in with the recovery key alone (11.0.4a), and a member signed in with a password enables viewing, with an admin's approval (11.0.4b). TD-SW-IDENTITY is closed.

## Step 11.0.4a in detail: account recovery keys

* **Found in the code:** a type-2 recovery slot is an admin's, for one fs, and every rotation loses it. Registered devices of remaining members keep their slots through `removeMember`. Nobody keeps a password or passkey member's identity seed.
* **The design** (formats.md §7.7, auth.md §16): R derives a recovery device, registered under the member, whose device slots rotations keep, and a key sealing the member's identity seed, which the server keeps. The code is Crockford base32 of R and a 3-byte check.
* **Method 8** (`recovery_key`, on by default, never the default): `recovery/set`, `recovery/session` (a limiter per client address, since a sign-in names no account), `recovery/identity`.
* **The client:** `setupRecovery`, `signInRecovery`, `restoreIdentity`. The Rust client and the CLI don't have it.

## Step 11.0.3b in detail: the share viewer

* **Found in the code:** the content origin serves any file of `[content] dir` at `/_zen/`, under the server's `csp`, and its worker passes `/_zen/*` and `/v1/*` to the network; `~` can't start a mount name. The app origin's `csp` blocks `blob:` images and media, and it has no worker, so ranges can't be served from data the page holds.
* **The design** (sw.md §10): one page for both homes, told apart by `/_zen/config.json`. On the content origin it hands the link to the worker under a slot new for each page load, and the files are plain URLs of the worker, so `<img>`, `<audio>` and `<video>` work, media seeks with ranges, and downloads stream to disk under `Content-Disposition`. Shared pages open in a tab of their own under §4's sandbox. The link stays in memory, in the page and the worker; a worker the browser stopped asks the page for it again. On the app origin the page reads the files itself.
* **Cost:** per slot the worker holds the opened share (its parts' metas and manifests, up to 1,000 entries) and up to 256 checked pages; 16 slots at most. A stream holds its windows (up to 4 MiB each, 3 ahead), as `Tree.readStream`. The page bundle is about the size of the enrollment page's.
* **Milestone 11.0.3 is done:** a link opens with no account, an expired or revoked link is refused, and a link to one file can't read its sibling, in a fresh browser.

## Step 11.0.3a in detail: share links

* **Found in the code:** a manifest is sealed under the fs keys, so an outsider can't open it; the server sees chunk and page ids. Upload sessions already hold references until they close, and the sweeper releases them in bounded rounds. Credentials are hashed, cached 10 s, and deleted with their member.
* **The design** (auth.md §15, api.md §17, formats.md §15): one secret S in the fragment; the server sees `T = KDF(share-token, S)`, never `K = KDF(share-key, S)`. K seals one part per entry, its index and the count in the AAD. A snapshot part carries the version's manifest (file key, size, chunks or page digests), so every byte the reader gets is checked by the link; a live part carries the node and its file key. The server pins a snapshot's ids under the share's own upload session and lets a share caller read only those ids, a pinned page's ids (with `page`), or its live nodes' current ids, while the sharer can read the fs.
* **Cost:** a share's cache entry is its `ShareCap` (fs, session id, part count, up to 64 live nodes); parts are read on `share/get` only. Each pin is one key, each part its bytes and one key, all counted in the fs quota.
* **Left for 11.0.3b:** the viewer page and its streaming reads; Playwright in a fresh browser. For 11.1: an authenticated live link (TD-SHARE-LIVE-MANIFEST).

## Step 11.0.2 in detail: token scopes

* **Found in the code:** rights are checked in `Caller::require_*`. Only three routes read `caller.acl` directly, and only `is_admin()` (not `require_admin`, which refuses every token) let an admin's token through to `header/put`, `admin/status` and the adversary.
* **The design** (auth.md §9.1): a scope `{grants: [{fs, topic?, rights}], admin}`, in the ACL's grant shape without a subject, fixed at issue. The effective right is the ACL's AND the scope's, every request. Unscoped tokens are unchanged.
* **Cost:** a scope is parsed once per cache fill into a few bitmask entries; sessions carry `None`.

## Step 11.0.1 in detail: member removal

* **Found in the code:**
  * `rotate` drops every slot, and only device slots can be made again by an admin.
  * Slots name a device (`recipient_fp`) or a credential, never a member.
  * The server already deletes a leaving member's credentials and ends their sessions (auth.md §4), and refuses their devices (no member's identity verifies their certificates).
* **The flow** (auth.md §14):
  1. Checks: `not_found`, and `self`.
  2. Read the member's credentials while they are still a member.
  3. The ACL change: the member's entry, their grants, and their admin right.
  4. One rotation per given fs. Slots are kept (the devices of remaining members, by an ACL or registry certificate), dropped (the member's own slots, and unknown devices) or lost (passphrase, recovery, and others' credential slots).
  5. The report, with `unrotated` (fs the member had grants on that weren't given).
* **Tests:**
  * the ACL; every session and a new sign-in get 401
  * each slot sorted
  * carol's ACL device and her registry device open the new epoch
  * bob's old keys open the old values but not the new ones
  * `eager` gives a fresh file key
  * the controls: `keep`, and an fs left unrotated
