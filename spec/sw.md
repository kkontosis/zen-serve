# Serving zen-fs over HTTP through a service worker

A service worker on a **content origin** maps URLs to nodes of the members' filesystems and answers each request with a decrypted, streamed `Response`. A static website, a set of documents or a media library kept in an encrypted fs is then viewable in a browser, by the members who unlocked it, and offline from the worker's replica. The HTML is served unchanged.

The server sees nothing it wouldn't see from any replica (§9). The pages served run **no scripts** (§4), so content can't reach the keys the worker holds, even though it keeps the worker's origin. Sites that need JavaScript are out of scope (TECH_DEBT TD-SW-SCRIPTS).

Built in milestone 9 (`@zen/sw`, docs/MILESTONE-9.md). The isolation model rests on browser behaviour measured there (step 9.1): a document in an opaque origin (`sandbox` without `allow-same-origin`) isn't controlled by the worker in Chromium, so its subresources would skip the worker. Content therefore keeps the origin and loses scripts instead.

## 1. The content origin

* **One per deployment,** next to the app origin(s). It is configured on the server: `[content] origins`, the content origins, and `[content] dir`, the directory the `/_zen/` files are served from (api.md §10; deploying, docs/SW.md) and routed by the request's `Host`. It needs `public_origins` set: they are the app origins enrollment trusts (§8).
* **The server answers on it** only:
  * `/_zen/*`: fixed, trusted files. They are the worker (`/_zen/sw.js`, served with `Service-Worker-Allowed: /` and registered with scope `/`), the bootstrap page, the enrollment page, the share viewer (§10), their scripts and wasm, and `/_zen/config.json` (§8).
  * `/v1/*`: the API, as on the app origin. The content origin is an accepted sign-in origin.
* **Every other path is the worker's.** The worker passes `/_zen/*` and `/v1/*` to the network and answers everything else itself: `/~share/*` from the share links its pages opened (§10), the rest from the mounts. Before the worker is installed, or after the site data was cleared, those requests reach the server:
  * a navigation (`Sec-Fetch-Mode: navigate`) gets the bootstrap page, which registers the worker and then reloads the same URL
  * anything else gets 503 with `Zen-Reason: starting`, under §4's headers
  * nothing from `/unencrypted` is served on the content origin
* **The worker's lifecycle:**
  * It takes over at once: `install` keeps the worker's wasm in Cache Storage (`zen-sw-<build>`, so a stopped worker starts offline) and calls `skipWaiting()`; `activate` drops the caches of other builds and calls `clients.claim()`. An updated `/_zen/sw.js` takes over the same way, at the browser's next update check (`registration.update()`, or a navigation more than a day after the last check).
  * The bootstrap page registers `/_zen/sw.js` (`{type: "module", scope: "/"}`) and reloads the URL once the page is controlled, so the worker answers it. If the page is already controlled, the worker answered it, so the bootstrap page only reloads.
  * A message `{type: "zen-restart"}` from a page of the content origin (the enrollment page, §8) makes the worker drop what it started, so the next request starts it again with the new device and mounts.
* **The bootstrap, enrollment and share viewer pages run scripts,** under a strict policy: `script-src 'self'`, Trusted Types, `frame-ancestors 'none'`. They reflect no input into the page. Content can navigate to them but can't run code in them.

## 2. Mounts

A mount names a directory of a tree:

```
{ name, fs: u32, tree: bytes(16), base: text, index: [text] = ["index.html"], listing: bool = false, root: bool = false }
```

* `name` is `[a-z0-9-]{1,63}`, unique on the content origin. `/<name>/<path>` maps to `<base>/<path>` in the tree. `base` is an absolute path in the tree (`/` for its root).
* At most one mount has `root`. It also answers `/` and the paths below it that don't start with another mount's name. Without a root mount, `/` is 404.
* Mounts are kept in the content origin's sealed store (`sw/mounts`, the device layer), written by enrollment (§8).

## 3. URL → node

* **Methods:** GET and HEAD. Anything else is 405 with `Allow: GET, HEAD`.
* **Segments:** the path is split on `/`, and each segment is percent-decoded and read as UTF-8. Refused with 400:
  * invalid percent-encoding or UTF-8
  * an empty segment other than a trailing one (`/a//b`)
  * a segment `.` or `..`
  * a decoded segment containing NUL or `/`
* **The query string** is ignored.
* **Mounts:** the first segment names a mount; the rest is the path below its `base`.
  * `/<name>` (no trailing `/`) is the mount's base directory, so it gets the 301 below, to `/<name>/`.
  * `/` goes to the root mount's base, or is 404 without a root mount.
  * A first segment that names no mount: the root mount gets the whole path, or it is 404 without one.
* **Lookup** is by display name, as the replica walks paths (fs.md §8 and §11), so a conflict copy is reachable under the name the replica shows for it.
* **Files** are served as below (§5–§6). A file's path with a trailing `/` names nothing: 404.
* **Directories:**
  * Without a trailing `/`: 301 to the same path with one, keeping the query, so relative links resolve.
  * With one: the first of the mount's `index` names that is a file is served.
  * Failing that: a generated listing if `listing` is set, otherwise 404.
* **A listing** is a short HTML page with no scripts and no ETag, under §4's headers:
  * the directories first, then the rest, each group sorted by name (UTF-16 code units)
  * each name HTML-escaped, its link percent-encoded segment by segment, with a trailing `/` for a directory
  * a `../` link first, except at the mount's base
  * no symlinks (they are 404)
* **Symlinks** are 404.

## 4. Headers

Every response the worker makes carries these, whatever its status (200, 206, 301, 304, 4xx, 5xx):

```
Content-Security-Policy: sandbox allow-same-origin allow-popups allow-popups-to-escape-sandbox allow-downloads;
  default-src 'self' data: blob:; script-src 'none'; object-src 'none'; style-src 'self' 'unsafe-inline';
  base-uri 'none'; form-action 'none'; frame-ancestors 'none'
X-Content-Type-Options: nosniff
Referrer-Policy: no-referrer
Cross-Origin-Resource-Policy: same-origin
Cache-Control: no-store
```

* **No script runs** in a page served this way: inline scripts, event handlers, `javascript:` URLs, and scripts in SVG documents are all refused, and with `script-src 'none'` scripts aren't even fetched (measured in step 9.1). So content can't read the origin's IndexedDB, where the worker's vault and replica live, though it keeps the origin. Keeping the origin is what keeps the page controlled by the worker.
* **Allowed:** styles (inline too), images, media, fonts and frames from the content origin; links opening new tabs, which escape the sandbox but land on responses that carry it again; downloads.
* **Refused:** forms, plugins, and any load from another origin. The last also keeps a page from telling a third party what is being read.
* **The text above is the reference.** The server's constant (`statics.rs` `SANDBOX_CSP`, sent on the content origin's 503 `starting`, §1) and `@zen/sw`'s are both tested against it, its whitespace folded to single spaces, so the two can't drift apart.
* **The policy is fixed.** A configurable policy would be one setting away from letting scripts run next to the vault (TD-SW-SCRIPTS).
* `Cache-Control: no-store` keeps plaintext out of the HTTP cache.

## 5. Media types

`Content-Type` is, in order:
1. The node's `zen.content_type` xattr (formats.md §11.2), when it is a media type as RFC 9110 §8.3.1 defines it (`type "/" subtype *( OWS ";" OWS parameter )`).
2. Otherwise by the name's extension, case-insensitive:

   | Extension | Type |
   |---|---|
   | `html`, `htm` | `text/html; charset=utf-8` |
   | `css` | `text/css; charset=utf-8` |
   | `js`, `mjs` | `text/javascript; charset=utf-8` |
   | `json` | `application/json` |
   | `txt` | `text/plain; charset=utf-8` |
   | `md` | `text/markdown; charset=utf-8` |
   | `xml` | `application/xml` |
   | `csv` | `text/csv; charset=utf-8` |
   | `svg` | `image/svg+xml` |
   | `png`, `gif`, `webp`, `avif`, `bmp` | `image/<ext>` |
   | `jpg`, `jpeg` | `image/jpeg` |
   | `ico` | `image/x-icon` |
   | `mp4`, `m4v` | `video/mp4` |
   | `webm` | `video/webm` |
   | `ogv` | `video/ogg` |
   | `mp3` | `audio/mpeg` |
   | `m4a` | `audio/mp4` |
   | `ogg`, `oga`, `opus` | `audio/ogg` |
   | `wav` | `audio/wav` |
   | `flac` | `audio/flac` |
   | `pdf` | `application/pdf` |
   | `woff`, `woff2`, `ttf`, `otf` | `font/<ext>` |
   | `wasm` | `application/wasm` |
   | `zip` | `application/zip` |
3. Otherwise `application/octet-stream`.

Serving `text/javascript` is harmless here: §4 refuses to run it.

## 6. Validators and ranges

* **The version served** is the node's current version, the newest by dot when there are siblings (fs.md §4).
* **`ETag`:** strong, `"<hex node>.<hex dot>"` (node id and version dot, lowercase hex). A version's bytes never change, so the validator is strong.
  * Only a version the server holds has one. A queued local version (fs.md §11), which a worker that doesn't write never shows, gets no `ETag`, so `If-None-Match` and `If-Range` never match it.
  * An empty file with no version at all (created, never written) has no `ETag` either.
* **The body** is that version's bytes, read by the version the `ETag` names, not by path again, so a version that replaces it during the request doesn't mix into the response.
* **`If-None-Match`** listing that ETag, or `*`, gives 304 with the ETag and §4's headers.
* **`Accept-Ranges: bytes`** on every file response.
* **`Range`** (RFC 9110 §14):
  * One range, `bytes=a-b`, `bytes=a-` or `bytes=-n`, satisfiable (`a < size`, or `n > 0` for a non-empty file): 206 with `Content-Range: bytes first-last/size` and that slice. `b` past the end is clamped. `-n` larger than the file means the whole file.
  * Unsatisfiable: 416 with `Content-Range: bytes */size`.
  * Malformed syntax, another unit, or several ranges: 200 with the whole file. RFC 9110 lets a server ignore `Range`.
  * With `If-Range`, the range applies only if it equals the ETag; otherwise 200 with the whole file. A date there never matches.
* **HEAD** gets the same status and headers as GET, with no body.
* **Bodies are streamed:** the worker reads the version window by window (`readStream`), so a response holds no more than the read-ahead in memory, whatever the file's size.

## 7. Errors

Each error is a short static HTML page under §4's headers.

| Status | When | `Zen-Reason` |
|---|---|---|
| 400 | §3's refusals | |
| 404 | no such node, a symlink, a directory without an index or listing, or no mount | |
| 405 | a method other than GET or HEAD | |
| 502 | a chunk or page of the version fails to verify (formats.md §11) | `integrity` |
| 503 | the vault holds no device, its sign-in is refused (401: not in the ACL yet, or removed), or no keyslot of a mounted fs opens with it; the page links to `/_zen/enroll.html` | `locked` |
| 503 | the content isn't kept and the server can't be reached | `offline` |
| 503 | the worker's start (§8) hasn't finished 15 s after the request came, or the request reached the server before the worker (§1) | `starting` |

An error after the response has started (a chunk that fails to verify, or the network lost mid-file) errors the body stream, so the browser sees a truncated body, never wrong bytes.

**The replica's errors** map to responses so:

| Error (`@zen/fs`, `@zen/client`) | Response |
|---|---|
| `not_found`, `not_dir` | 404 |
| `offline`, `network` | 503 `offline` |
| `integrity` (`IntegrityError`), `format`, a chunk or page that fails to open (`ZenCryptoError`) | 502 `integrity` |
| `closed` (the replica is restarting) | 503 `starting` |
| the worker's start-up failing with `locked` or `starting` | 503 with that reason |
| anything else | 500, with no reason |

An unexpected error is 500, never 404, so it can't pass for a missing file.

## 8. Credentials and enrollment

The worker signs in as a **device of the member**, registered in the signed ACL (auth.md §6), and unlocks each mounted fs with a device keyslot (formats.md §6). Both are set up once, from the app origin, which holds the member's identity; both need an admin, since only admins sign ACL changes and write fs headers (api.md §4.4).

**Enrollment** is a conversation between the enrollment page on the content origin and the app, by `postMessage`. Nothing changes on the server until the user confirms on the content origin.
1. The app opens `https://<content origin>/_zen/enroll.html` as a popup.
2. The enrollment page reads `/_zen/config.json` (`{app_origins: [text]}`), the app origins it trusts. The server writes it from `public_origins`, minus the content origins.
3. **The device key:** the page makes one (`newDevice`) and keeps it in memory only, so a page closed or refused leaves no device. It posts `{type: "zen-enroll-hello", devicePublic, fp}` to `window.opener`, once for each trusted app origin as `targetOrigin`, so only a trusted origin can receive it.
4. **The offer:** the app answers `{type: "zen-enroll-offer", mounts}` (§2's form; `tree` as bytes).
5. **The confirmation:** the page shows the offering origin (the message's `event.origin`), the mounts and the device's fingerprint, and asks the user to confirm. It answers `{type: "zen-enroll-accept"}`, or `{type: "zen-enroll-failed", reason: "declined"}` and closes.
6. **The app's session,** signed in and holding the member's signing identity:
   * certifies the key and registers it (`approveDevice`, api.md §15.2), and publishes its FrodoKEM key (`devices/kem/put`)
   * when the session's member is an admin in the verified ACL head, or an admin's identity is given: adds a device keyslot on each fs the mounts name (`fs.addDevice`)
   * with an admin's identity, adds the certificate to the member's ACL entry, an admin-signed ACL change (formats.md §9)
   * answers `{type: "zen-enroll-done", cert, identityPublic}`, or `{type: "zen-enroll-failed", reason}` if any of these failed
7. **Kept:** the page stores the device (`saveDevice`, in the vault `vault/default` of the content origin's sealed store, with the device layer: CLIENT.md §10), drops any stored session (it was the previous device's), and stores the mounts (store `sw`, key `mounts`: the mounts as JSON, `tree` in hex). It registers the worker, sends it `zen-restart` (§1), answers `{type: "zen-enroll-saved"}` and closes.
* **The checks on each message:** the page accepts messages only from `window.opener`, from a trusted app origin, and after the first offer only from that offer's origin. The app accepts them only from its popup and the content origin. A message of another type, from another source or origin, or out of order is ignored. The mounts are checked as §2 says (`parseMounts`) before they are shown.
* **The member's identity on the app origin.** A browser session signed in with a password or a passkey holds no identity. The app gets it once from the member's recovery code (`session.restoreIdentity`, auth.md §16.2) and keeps it in its own vault (`saveIdentity`: record `identity` of `vault/<name>` on the app origin's sealed store, with the device layer; zendb.md §9.3). Later enrollments take it from there, and check its fingerprint against the session's member.
* **A member who isn't an admin:** the app certifies, registers and publishes the device (step 6) and leaves its keyslots and the ACL alone. Until an admin approves it, the device's sign-in is refused (§7 `locked`), and the worker serves nothing. How the app tells an admin which viewers wait is its own choice: the server keeps no per-member list of registered devices (`devices/get` takes fingerprints). A handed-over session would remove this step (TD-SW-SESSION-HANDOVER).
* **Approving** (`approveViewer`, an admin's session and identity, the member's fingerprint, the device's fingerprint, the fs): the admin's client gets the device's registered certificate (`devices/get`), verifies it against the member's identity in the verified ACL head (so the server can't introduce a device), adds it to the member's ACL entry, and adds a device keyslot, wrapped to the device's two KEMs (formats.md §7.6), on each fs that has none for it. What is already there is left alone, so approving twice changes nothing. The worker's next start (below) signs in and unlocks.
* **The cost of keeping the identity** (TD-SW-IDENTITY's option 1): a script running on the app origin can use it, as it can the app's own session: it can certify devices of the member, and an admin's identity can sign ACL changes. It is at rest under the device layer's non-extractable key (G15), as the vault's device seed is. An app that doesn't want this restores the identity for each enrollment and keeps nothing.
* **Re-enrolling** replaces the device, the stored session and the mounts. A replica of a tree no mount names any more stays in the store until the site data is cleared.

**On every start** (the browser stops idle workers and starts them on the next request): the worker initialises the wasm, then `vault.signIn` (the device), `vault.unlock(fs, {local})` for each mounted fs, and, on the first request for a mount, `openReplica` for its tree (one replica per tree, shared by the mounts that name it), with `pendingBytes` of 8 MiB: a viewer mostly reads, and a replica's reads hold up to `pendingBytes` of fetched content waiting to be written (OPS.md §6). Requests wait for that start (up to 15 s, §7). A start that fails (`locked`, `offline`) is tried again on the next request. Offline, `signIn` and `unlock` succeed from what the vault and the kept header hold (CLIENT.md §10), and the replica serves what it keeps.

**Revoking:** an admin removes the device's certificate from the ACL, and a member removes its keyslots. A worker leaves with its member: removing the member (auth.md §14) drops its certificate and its slots. Clearing the content origin's site data removes the device and the replica from that browser.

**What the device can do:** it has its member's rights (rights belong to members, not devices). Nothing on the content origin can use it but the worker, since no other script runs there (§4).

## 9. Leakage

* **The server sees** what a replica of each mounted tree shows (fs.md §10): which tree, which pages and chunks are fetched, and when. It also learns that this device signs in from the content origin.
* **The page's own requests** never reach the server: the worker answers them all, from the replica. So which file is viewed, and which part, shows only as chunk fetches for what isn't kept yet.
* A pinned mount (the replica's `pin`, CLIENT.md §8) fetches everything ahead, which hides what is read at the cost of storage.
* **Share links** (§10) show the server what auth.md §15 says. The worker holds a link's secret only in memory, beside the page that gave it.

## 10. Share links

A share link (auth.md §15) opens in the **viewer page**: one page, `share.html`, with its script `share.js`, `pages.css` and the wasm, all referenced relatively. `scripts/build-sw.mjs` builds them into the content directory with the rest of `/_zen/`.

* **Two homes:**
  * **The content origin:** `/_zen/share.html`. Files are served through the worker (below), so images, audio and video show in the page, media seeks, and downloads stream to disk.
  * **The app origin:** the four files copied by the operator into `unencrypted_dir/share/`, giving `/unencrypted/share/share.html`. It has no worker there, and the server's default `csp` blocks `blob:` images and media, so it shows the list and a text preview, and saves files as downloads. The page says so, and points to the content origin for previews and media.
* **The link** is the page's URL with the fragment `#zs=<secret>` (formats.md §15). `shareUrl(viewer, link)` (CLIENT.md) joins the two.
* **Which home** the page is in: it fetches `/_zen/config.json`. A 200 with a JSON object holding `app_origins` as a list means the content origin. Anything else, the app origin.
* **The secret:** the page reads the fragment, then removes it from the address bar (`history.replaceState`, the same URL without the fragment), so it isn't left there for a shoulder or a screenshot. The secret is kept in memory only, in the page and, on the content origin, in the worker. It is never written to storage. A reload of the page has no secret and says so: open the link again.
* **The page builds its DOM** with `createElement` and `textContent` only. Names come from the share and are never parsed as HTML. It runs under the server's `csp` (Trusted Types), as the bootstrap and enrollment pages do (§1).

**On the content origin.**
* **The handoff:** the page makes sure the worker controls it: it registers `/_zen/sw.js` as the bootstrap page does (§1) and waits for `controllerchange`. A page the active worker doesn't control (after a hard reload) sends it `{type: "zen-claim"}`, and the worker claims its clients (`clients.claim()`). Then it sends the worker `{type: "zen-share", slot, link}` with a `MessagePort`:
  * `slot` is 16 random bytes in lowercase hex, new for each page load.
  * `link` is the fragment, `zs=<secret>`.
  * The worker answers on the port with `{ok: true, live, expiresUnix, entries: [{path, type, size?, contentType?}]}` or `{ok: false, code}`. `code` is the error code (`expired`, `unauthorized`, `forbidden`, `bad_link`, `network`, …).
* **The worker** accepts `zen-share` only from a window client of its own origin, as `zen-restart` (§1). It opens the share (`openShare`) and keeps it under the slot in memory. It keeps at most 16 slots, dropping the least recently used: a dropped slot comes back as after a restart (below).
* **A shared file** is served at `/~share/<slot>/<path>`, where `<path>` is the entry's path, each segment percent-encoded. `~` can't start a mount name (§2), so no mount is shadowed. The worker answers these before the mounts (§3).
  * The segments are decoded and refused as in §3 (400), then joined with `/`. A path the share doesn't hold, or a folder, is 404.
  * GET and HEAD only, else 405.
  * Every response carries §4's headers, so no shared script runs, in the viewer page or in a tab it opens.
  * `Content-Type` is §5's, from the entry's name and its `zen.content_type` xattr.
  * `?download=1` adds `Content-Disposition: attachment; filename*=UTF-8''<the name, percent-encoded>`.
* **A snapshot file** is served as §6 serves a version:
  * a strong `ETag` `"<slot>.<index of the entry>"`, with `If-None-Match` honoured (304)
  * `Accept-Ranges: bytes`, a single `Range` (206, or 416 with `Content-Range: bytes */size`), and `If-Range`
  * the body streamed window by window (the share's `stream`), each page checked against the manifest
* **A live file** gets 200 and the whole file streamed, with no `Content-Length` and `Accept-Ranges: none`; any `Range` is ignored. The worker can't know the size without reading the newest version's manifest, which the link can't open (auth.md §15). So a live video doesn't seek.
* **An unknown slot** (the browser stopped the worker and started it again, or the slot was dropped): the worker asks its window clients of the same origin, sending each `{type: "zen-share-ask", slot}` with a `MessagePort`. A viewer page holding that slot answers `{link}`, and the worker opens the share again under that slot. The first answer within 2 s wins. With none, the worker gives 404 with `Zen-Reason: share-gone`. A viewer page answers only for its own slot, and only to its own worker (`navigator.serviceWorker`'s messages).
* **The page shows** the entries, folders first and then files, each group sorted by path:
  * text (`text/*`, JSON, at most 1 MiB): a preview, fetched from the worker and shown as text
  * images: `<img>`
  * audio and video: `<audio>` and `<video>` with controls
  * HTML, SVG and PDF: a link opening a new tab
  * every file: a download link (`?download=1`)

  All of these point at the worker's `/~share/<slot>/…` URLs. A folder share's HTML can link its own files relatively.
* **Errors** from the worker, each under §4's headers, as a short page:

  | Status | When | `Zen-Reason` |
  |---|---|---|
  | 400, 404, 405, 416 | as §3 and §6 | |
  | 404 | an unknown slot that no page answers for | `share-gone` |
  | 410 | the link is revoked or has expired (401 `unauthorized` or `expired`), or a live file was re-keyed (`key_changed`) | `share-ended` |
  | 403 | the sharer lost `read` (403) | `forbidden` |
  | 502 | a page, a chunk or a part fails to verify (`format`, `integrity`) | `integrity` |
  | 503 | the server can't be reached (`network`, `offline`) | `offline` |
  | 500 | anything else | |

  An error after the body has started errors the stream, as in §7. The page shows "This link has ended" for `share-ended`, at the handoff or on a file, and reloads its list after `share-gone`.

**On the app origin.** The page opens the share itself (`openShare`, against its own origin's `/v1`), shows the entries as above, previews text (at most 1 MiB, read whole), and saves a file by reading it whole into a `Blob` and clicking a link with `download` set to its name. A whole file is in memory while it is saved, so large files belong on the content origin.

**What it shows to whom.**
* **The server** sees what auth.md §15 lists: the page's request (without the fragment, which browsers never send), the token, and the pages and chunks fetched. The worker's answers to the page reach the server only as those fetches.
* **A shared page** runs no script (§4), so it can't read the slot table, the secret, or the worker's vault. On a browser enrolled as a viewer (§8), a shared page can embed the viewer's own mounted files, since they share the origin, but it can't send them anywhere: §4 refuses every load from another origin, forms and scripts.
* **`/~share/` URLs** are in the browser's history once opened in a tab. The slot alone opens nothing once its page is closed: the worker asks the open pages (above), and none holds it.
