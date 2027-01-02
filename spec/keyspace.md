# Server keyspace (storage layout)

The layout zen-serve uses in its ordered key-value store. Both backends use exactly these bytes: the embedded backend (`zen-store`, milestone 2) and FoundationDB (milestone 3). So a dump from one can be loaded into the other.

## 1. Encoding

* **Tuple encoding.** Keys are packed with the [FoundationDB tuple layer](https://github.com/apple/foundationdb/blob/main/design/tuple.md) encoding. Only this subset is used:

  | Type | Code | Encoding |
  |---|---|---|
  | byte string | `0x01` | bytes, every `0x00` escaped as `0x00 0xFF`, then a `0x00` terminator |
  | text string | `0x02` | UTF-8, escaped and terminated like a byte string |
  | integer | `0x0c`–`0x1c` | `0x14` for zero; `0x14 + n` then n big-endian bytes for positive values; `0x14 − n` then the ones' complement for negative values (n ≤ 8) |
  | versionstamp | `0x33` | 12 bytes: the 10-byte commit versionstamp, then a 2-byte big-endian user version |

  The encoding preserves order: tuples sort the same way as their packed bytes.
* **`pack(a, b, …)`** is the packed tuple. **`pack(…) ‖ raw`** appends raw bytes after a packed prefix. Raw suffixes are used for client-chosen keys, so range bounds map one-to-one.
* **Prefix ranges.** `range(p) = [p, strinc(p))`, where `strinc` drops trailing `0xFF` bytes and increments the last byte.

## 2. Versions, versionstamps, offsets

* **Version** (`u64`). A commit version from a clock running at about 1,000,000 versions per second. Every commit gets one, and versions strictly increase. The embedded backend computes `max(last + 1, unix_micros)`. FoundationDB's versions also advance at about 1,000,000 per second, but from the cluster's creation rather than the unix epoch; `zen-serve migrate` advances a new cluster past the embedded versions (operations.md). Leases and claims expire at a version (DESIGN-3 §3.1).
* **Versionstamp** (10 bytes). `u64(version) ‖ u16(batch_order)`. The embedded backend always uses batch order 0.
* **Offset** (12 bytes). An event's position: `versionstamp ‖ u16(index)`, where `index` is the append's position in the commit's `append` list. Offsets are unique, totally ordered across an fs and strictly increasing in commit order.
  * The zero offset (12 × `0x00`) means "before the first event".
* **Value version.** Every KV value and fs header is stored as `versionstamp(10) ‖ payload`. The versionstamp is written by the backend at commit time (FDB: `SET_VERSIONSTAMPED_VALUE`). It is the `version` clients `expect` (API §5).

## 3. Layout

`fs` is the `fs_id` integer. `topic` is a topic id (16·n bytes), `key` an event key token (16 bytes), `group` a consumer-group name (1–64 bytes, client-chosen and preferably a token), `vs` a 12-byte versionstamp element and `part` a partition integer.

### 3.1 KV and fs headers

| Key | Value |
|---|---|
| `pack("kv", fs) ‖ stored_key` | `versionstamp ‖ sealed value` (formats.md §4) |
| `pack("hdr", fs)` | `versionstamp ‖ header blob` (volume header + keyslots; the server reads only its signed form and its device slots' `frodo_ct_fp`) |
| `pack("hdrx", fs, fp)` | a device slot's extra, its FrodoKEM ciphertext (formats.md §12.2); `fp` = `FP(extra)`, a 32-byte element. Kept exactly while the header's slots name it |
| `pack("q", fs, "bytes")` | `i64` little-endian, atomic add: bytes used by KV values and events |
| `pack("q", fs, "keys")` | `i64` little-endian, atomic add: number of KV keys |

Quota counters are read with snapshot reads, so concurrent commits don't conflict on them. That makes them approximate under heavy concurrency, which is fine for quotas.

### 3.2 Event log

| Key | Value |
|---|---|
| `pack("log", fs, topic, vs)` | event entry (below) |
| `pack("lk", fs, topic, key, vs)` | empty: per-key index (DESIGN-4 §1.1) |
| `pack("lh", fs, topic)` | `versionstamp` of the last append; watched to wake topic subscribers |
| `pack("gl", fs, vs)` | `topic`: fs-wide index in offset order, used by prefix subscriptions |
| `pack("gh", fs)` | `versionstamp` of the last append in the fs; watched to wake prefix subscribers |
| `pack("tb", fs, topic)` | `i64` little-endian, atomic add: the topic's bytes, counted as the fs quota counts them (`envelope` + `topic` per event). Moved by every append and trim |
| `pack("rt", fs, topic)` | a member's retention policy for the topic (api.md §7.3) |
| `pack("ra", fs, topic)` | an admin's retention policy for the topic |
| `pack("raf", fs)` | an admin's retention policy for the fs |
| `pack("rf", fs, topic)` | `trimmed_to`: the offset of the newest event retention removed |
| `pack("rh", fs, topic, name)` | a retention hold (api.md §7.3): the offset up to which its events may go; `name` is 16 bytes |

**Event entry:** `u8 flags ‖ [key_token(16) if flags & 1] ‖ envelope`. The envelope is the sealed event (formats.md §4, kind 2), stored verbatim.

**Retention policy:** CBOR `{max_age_secs?: u64, max_bytes?: u64}`. A trim (api.md §7.3) removes, for each event below its cut: the `log` entry, its `lk` entry, its `gl` entry and, for every `partitioned` group on the topic that indexed it, its `lp` entry. It subtracts the event's bytes from `tb` and from `q(fs, "bytes")`, and raises `rf`.

### 3.3 Consumer groups

| Key | Value |
|---|---|
| `pack("cg", fs, group)` | `{def, start, indexed_from?}` CBOR: the normalized definition (api.md §8.1), the start offset (the cursor of any partition or key that has not committed yet), and for `partitioned` the newest offset at creation: events after it are in the group's partition index, older ones are scanned |
| `pack("ct", fs, topic, group)` | `u8 mode ‖ [u32 partitions]`: index of the groups on a topic, read on append; the partition count is present for `partitioned` groups |
| `pack("lp", fs, group, part, vs)` | empty: a `partitioned` group's index of its topic's events by partition, written on append for every event after `indexed_from` |
| `pack("cc", fs, group, part)` | `offset`: committed cursor (`sequential` uses part 0; `single_key` uses part 0) |
| `pack("cl", fs, group, part)` | lease: `holder_fp(32) ‖ u64 token ‖ u64 expires_version` |
| `pack("kc", fs, group, key)` | `offset ‖ u64 last_claim_token`: last committed offset for one key (`per_key`) |
| `pack("kr", fs, group, vs, key)` | empty: the ready list, oldest pending event first (`per_key`) |
| `pack("kp", fs, group, key)` | `offset` of the key's entry in the ready list |
| `pack("km", fs, group, key)` | claim: `holder_fp(32) ‖ u64 token ‖ u64 expires_version ‖ offset` |
| `pack("ca", fs, group, sub)` | attempts: `offset ‖ u32 count`, where `sub` is the partition integer or the key token bytes |
| `pack("dlq", fs, group, vs)` | dead-letter entry: `offset(12) ‖ lp(topic) ‖ event entry` |

Mode bytes: 1 `broadcast`, 2 `sequential`, 3 `partitioned`, 4 `per_key`, 5 `single_key`.

### 3.4 Commits, ACL, server metadata

| Key | Value |
|---|---|
| `pack("cid", commit_id)` | idempotency record: `versionstamp ‖ u16 appended_count ‖ device_fp(32) ‖ u16 write_count ‖ u16 add_count` (§3.6, §3.8) |
| `pack("cix", vs, commit_id)` | empty: expiry index for idempotency records, oldest first |
| `pack("acl", version)` | signed ACL (formats.md §9), every version kept (the membership log) |
| `pack("acl_head")` | `u64 version` of the current ACL |
| `pack("meta", name)` | metadata: `"version"` (embedded backend's version clock), `"challenge_key"` (32 random bytes, the cluster-wide challenge MAC key, api.md §3.1) |

Metadata belongs to one store (or one cluster), and so do the relay keys of §3.9: `export` skips every `meta` key and every relay key, `import` ignores them in a file, and they don't count as data when `import` checks that the target is empty (operations.md §6). Each target keeps or creates its own.

### 3.5 Sessions, challenges, ephemeral ring

Every node of a cluster shares these, so a request can go to any node.

| Key | Value |
|---|---|
| `pack("sess", H(token))` | `user_fp(32) ‖ cred(32) ‖ u64 expires_unix ‖ u8 method` |
| `pack("chal", challenge)` | `u64 expires_unix`: a consumed challenge, kept until it would have expired |
| `pack("eph", fs, vs)` | ephemeral message: `u16 len ‖ topic ‖ sender_fp(32) ‖ data` |
| `pack("eh", fs)` | `versionstamp` of the last ephemeral message; watched by each node's tailer |

* `H(token)` is `BLAKE3.derive_key("zen-serve 2025 session token", token)`, so a dump or backup holds no usable bearer tokens.
* `cred` is the device fingerprint for a device session and the credential id for the other sign-in methods; `method` is the method id (auth.md §1, §3). A record written before sign-in methods existed is 72 bytes, without `method`, and is a device session.
* The sweeper deletes expired sessions and consumed challenges, and ephemeral entries older than `limits.ephemeral_ttl_secs` (api.md §9.1).

Leases are never deleted: the stored token is what keeps fencing tokens increasing.

### 3.6 Filesystem trees (spec/fs.md)

`tree`, `node`, `parent` and `chunk` are 16-byte ids, stored as byte-string elements. `hlc` is an integer element. `dev` is the 32-byte device fingerprint. `cvs` is a 12-byte versionstamp element.

| Key | Value |
|---|---|
| `pack("tr", fs, tree)` | tree header: `u64 ops ‖ chain(32) ‖ resync_before(12)` |
| `pack("th", fs, tree)` | `versionstamp` of the tree's last change; watched by `changes` long-polls |
| `pack("tn", fs, tree, node)` | node record (below) |
| `pack("tc", fs, tree, parent, node)` | empty: children index of the node's current parent |
| `pack("tm", fs, tree, hlc, dev)` | move log: `node ‖ parent ‖ u8 has_old ‖ [old_parent ‖ u64 old_hlc ‖ old_dev(32)]`: the parent and move timestamp the move replaced, restored on undo |
| `pack("tv", fs, tree, cvs, node)` | change index: empty, or `0x01` for a purged node's tombstone |
| `pack("tx", fs, tree, cvs, node)` | empty: tombstones only, so the sweeper can drop old ones without scanning the change index |
| `pack("ts", fs, tree)` | empty: the sweep index, a tree that may have work for the sweeper (fs.md §6). Every commit with a `move` on the tree sets it (a blind write); the sweeper clears it once the tree has no move log, no `TRASH` children and no tombstones |
| `pack("tsi", fs)` | empty: the sweep index of the fs is complete. Absent on data from before the index: the sweeper then lists every tree with a header (`tr`) in `ts` once, and sets it |
| `pack("tq", fs, tree)` | `node(16)`: the trash-purge cursor, the `TRASH` child the sweeper's next purge round starts at (fs.md §6); absent means the first. Cleared with the tree's `ts` entry |
| `pack("tp", fs, tree, node)` | `cvs(12)` of the node's tombstone: a purged node by id, so operations naming it are refused (fs.md §3.4); dropped with the tombstone |
| `pack("tf", fs, tree, node, dot)` | content version: `dev(32) ‖ u32 n ‖ n × chunk ‖ manifest` (inline), or `dev(32) ‖ u32 0xFFFFFFFF ‖ u32 m ‖ m × page ‖ manifest` (paged, fs.md §4) |
| `pack("ck", fs, chunk)` | sealed chunk |
| `pack("cr", fs, chunk)` | `i64` little-endian, atomic add: number of inline versions, pages and upload sessions referencing the chunk |
| `pack("cz", fs, cvs, chunk)` | empty: chunk GC candidate, from upload or the release of a reference |
| `pack("cp", fs, chunk)` | `cvs(12)` of the chunk's newest GC candidate: only that candidate can delete the chunk, so each upload or release restarts the grace period |
| `pack("pg", fs, page)` | a page (formats.md §11.6), as uploaded |
| `pack("pr", fs, page)` | `i64` little-endian, atomic add: number of paged versions and upload sessions referencing the page |
| `pack("pz", fs, cvs, page)` | empty: page GC candidate, from upload or the release of a reference |
| `pack("pc", fs, page)` | `cvs(12)` of the page's newest GC candidate, as `cp` for chunks |
| `pack("us", fs, session)` | upload session (api.md §12.1): `user_fp(32) ‖ u64 expires_version`; `expires_version` 0 once closed. Commits under the session only read it, so several can be in flight without conflicting |
| `pack("ur", fs, session, kind, id)` | empty: a reference the session holds; `kind` is the integer 1 (chunk) or 2 (page), and adds one to that `cr` or `pr` |
| `pack("ux", fs, expires_version, session)` | empty: the expiry index, moved on renew, and to `expires_version` 0 on close; the sweeper releases the sessions whose entry is at or before its read version (closed and expired ones) in bounded rounds, and clears `us`, `ux` and `uu` in the round that finds no `ur` left |
| `pack("uu", fs, user_fp, session)` | `u64 expires_version`: the user's sessions, for the cap of 64 open per user and fs; cleared on close and on release |
| `pack("sp", fs, session, i)` | a share link's part `i` (formats.md §15), as sent; `session` is the share's own upload-session record (api.md §17.1), cleared with it in its last release round |

**Node record:**

```
changed(12) ‖ u8 flags ‖ parent(16) ‖ u64 move_hlc ‖ move_dev(32)
            ‖ u64 meta_hlc ‖ meta_dev(32) ‖ u32 versions ‖ meta
```

* `changed` is written as a versionstamp at commit time, the same offset as the node's `tv` entry. The `u16` index numbers the changed nodes of the commit.
* `flags`: bit 0 = has a parent, bit 1 = has meta. When a bit is clear, the matching fields are zero.
* `meta` runs to the end of the record.

**Notes:**
* The move log is in timestamp order. Undo and redo read the range after a move's key.
* A node's old `tv` entry is cleared when it changes again, so the change index holds one entry per live node, plus tombstones.
* `resync_before` in the tree header is the newest tombstone the sweeper has dropped. A `changes` cursor before it gets 409 `resync`.
* A paged version's `u32 0xFFFFFFFF` can't be an inline chunk count, since an inline list must fit one value, so versions stored before pages existed read unchanged.
* Upload-session keys (`us`, `ur`, `ux`, `uu`) are data: `export` copies them, so a restored cluster keeps open sessions and their references.
* **A share link's session** (auth.md §15) has `us`, `ur` (its pins) and `ux`, but no `uu` entry, so it is outside the sharer's cap; its id is random and kept only in the share's credential record, so no upload route can name it. Its parts are under `sp`, so they and the pins end together. Revoking the link closes the session as `/v1/fs/upload/close` does.
* The sweeper visits only the trees in `ts`. A move is the only operation that adds a move-log entry or a `TRASH` child, and tombstones only come from purging a tree that is listed, so a tree outside the index has nothing to sweep (chunk and page GC is per fs, through `cz` and `pz`).
* The idempotency record (§3.4) is `versionstamp ‖ u16 appended_count ‖ device_fp(32) ‖ u16 write_count ‖ u16 add_count`. Records written before milestone 3.5 have no `write_count`, and records written before milestone 5 no `add_count` (§3.8); a missing count reads as 0.

### 3.7 Sign-in: credentials and origins (auth.md)

| Key | Value |
|---|---|
| `pack("cred", user_fp, id)` | credential record, CBOR (auth.md §4) |
| `pack("credx", id)` | `user_fp(32)`: a credential's owner, by id. For a passkey, `id` is a hash of the WebAuthn credential id (auth.md §4.1), so this also finds the user from the id an authenticator returns |
| `pack("login", H(name))` | `user_fp(32) ‖ cred_id(32)`: the login-name index of method 6, by the hash of the normalized name (auth.md §4.2) |
| `pack("login", H(name), method)` | the same, for the other methods with a login name: `method` is the integer 3 (OPAQUE). Method 6's entry has no method element, as it predates the others |
| `pack("auth_key", "params")` | 32 random bytes: the key of the fake parameters for unknown login names (auth.md §4.2), created on first use once the cluster is claimed |
| `pack("auth_key", "opaque")` | the OPAQUE server setup (auth.md §8.1): OPRF seed(64) ‖ AKE private key(32) ‖ fake-record public key(32), created on first use once the cluster is claimed. Losing it invalidates every OPAQUE credential |
| `pack("origins")` | CBOR `[text]`: the pinned sign-in origins (auth.md §5.2); absent when nothing is pinned |

* `user_fp` and `id` are 32-byte byte-string elements.
* These keys are data, not server metadata: `export` copies them and `import` restores them. So a restored or migrated cluster keeps its credentials, its pin and its fake parameters.
* All of them are new: a store from before them simply has none.
* Passkeys (auth.md §7) add no keys: a passkey is a credential record with the method's optional fields, which older readers ignore. Registering a passkey spends its challenge in `pack("chal", challenge)` (§3.5), like a sign-in.
* OPAQUE (auth.md §8) adds the setup key and a login-index entry per name; a credential is a record with `opaque_record` and `opaque_ksf`. The login state between the two sign-in rounds is not stored: the client carries it, sealed (auth.md §8.3). The single use of its challenge is recorded in `pack("chal", challenge)` (§3.5).
* A name used by both password methods has two index entries, each pointing to its own credential. A name belongs to one user across methods (auth.md §4.2).
* Share links (auth.md §15) are credential records with a `share` field; their parts and pins are under the fs (§3.6, `sp` and `ur`).
* TLS client certificates (auth.md §10) add no keys either: a registration is a credential record whose `id` is the SHA-256 of the certificate's public key (auth.md §4.1), so `credx` finds the member from the certificate a connection presents.

### 3.8 CRDT rows (zendb.md §19)

`object` is the stored key of a row (zendb.md §19.2), a byte-string element of at most `max_key_bytes`. `field` and `elem` are 16-byte tokens, `dev` the 32-byte device fingerprint, `hlc` an integer element and `dot` a 12-byte versionstamp element.

| Key | Value |
|---|---|
| `pack("co", fs, object)` | row register: `u64 hlc ‖ dev(32) ‖ u8 alive ‖ value` |
| `pack("cw", fs, object, field)` | `lww` register: `u64 hlc ‖ dev(32) ‖ u8 has_value ‖ [value]` |
| `pack("cn", fs, object, field, dev, actor)` | counter entry: `u64 seq ‖ value`; `actor` is a 16-byte byte-string element |
| `pack("cs", fs, object, field, elem, dot)` | set element: `dev(32) ‖ value` |
| `pack("cv", fs, object)` | `versionstamp(10)` of the object's last change. One per object: also the object index that `/v1/crdt/range` reads |
| `pack("cd", fs, vs, object)` | empty: GC candidate (zendb.md §19.5). Present while the object's row register is `alive: false`, or while it has no row register; `vs` is the object's last change |

* `value` is a sealed kind-7 object (formats.md §4), stored verbatim.
* `cs` keys are written with a versionstamped key, like `tf`. The dot is `versionstamp ‖ u16(i)`, `i` the `add`'s index among the commit's `add`s (api.md §6).
* **Every change** of an object rewrites `cv`, deletes the `cd` entry of the previous `cv` (if any) and writes a new one when the object is now a candidate.
* **The sweeper** reads `cd` entries whose versionstamp is older than `crdt_horizon_secs` (in versions: `secs × 1,000,000`), re-checks the object, and clears `co`, `cw`, `cn`, `cs` and `cv` of the object with the `cd` entry, in pages like the rest of the sweeper.
* The prefix `"cr"` of an earlier draft is the chunk reference count (§3.6).
* `add_count` in the idempotency record (§3.4) is the number of `add` operations of the commit, so a replay returns the same `set_dots`.

### 3.9 Relayed services (svc.md)

`svc` is a service id (a topic id, as a byte-string element). `conn`, `lease` and `node` are 16-byte ids. `off` is an integer element, a byte offset in a connection's input or output stream. `vs` is a 12-byte versionstamp element. `holder` is a 32-byte device fingerprint.

| Key | Value | Written by |
|---|---|---|
| `pack("rc", fs, svc, conn)` | connection record, CBOR: `{node: bytes(16), peer: {addr} \| {user, device}, accepted_ms, mode, window, out_window, resume, inbox?: {v: 2, ct: bytes}}` (svc.md §2, formats.md §13.3: `ct` is X-Wing's ciphertext ‖ FrodoKEM's, 16,912 B) | accept, once |
| `pack("rh", fs, svc, conn)` | `u64 in_head ‖ u8 flags` (1 EOF) | the node's reader |
| `pack("rw", fs, svc, conn)` | `u64 written_to` | the node's writer |
| `pack("ra", fs, svc, conn)` | `u64 in_acked ‖ u64 in_cleared ‖ u64 out_head ‖ u32 state_len ‖ u8 flags` (1 FIN, 2 close, 4 abort, 8 resumable, 16 unseal) | steps |
| `pack("rm", fs, svc, conn)` | claim: `lease(16) ‖ holder(32) ‖ u64 token`, then `queued(12)` while queued, when lease and holder are zeros | accept, claims, requeues |
| `pack("rz", fs, svc, conn)` | abort request: `u8 reason` (1 bad record, 2 not resumable on requeue, 3 released with `close`) | any node |
| `pack("ri", fs, svc, conn, off)` | input chunk: `u8 sealed ‖ data` (formats.md §13.3) | the node's reader |
| `pack("ro", fs, svc, conn, off)` | output record (formats.md §13.1) | steps |
| `pack("rv", fs, svc, conn, off)` | a revealed record key `k_r(32)` | reveals |
| `pack("rs", fs, svc, conn)` | the state, sealed kind 9 (formats.md §4) | steps |
| `pack("rq", fs, svc, vs)` | `conn(16)`: the ready queue, oldest first | accept, requeues |
| `pack("rqh", fs, svc)` | `versionstamp`: the queue doorbell | accept, requeues |
| `pack("rl", fs, svc, lease)` | handler lease: `holder(32) ‖ u64 expires_version` | leases |
| `pack("rx", fs, svc, lease, conn)` | empty: the connections claimed under a lease | claims |
| `pack("rld", fs, svc, lease)` | `versionstamp`: the lease doorbell | input, claims, writers, reaps |
| `pack("rli", fs, svc, lease, vs)` | `conn(16)`: the lease's input log, for stream pushes | the node's reader, claims |
| `pack("rk", node)` | node lease: `u64 expires_version` | the node |
| `pack("rn", node)` | `versionstamp`: the node doorbell | steps, reveals, abort requests |
| `pack("rnq", node, vs)` | `u32 fs ‖ lp(svc) ‖ conn(16)`: work for the node's writer | steps, reveals, abort requests |
| `pack("rnc", node, fs, svc, conn)` | empty: a node's connections, for reaping | accept |

* **Split by writer.** The node's reader, the node's writer and the steps each own their counter key (`rh`, `rw`, `ra`). Each reads the others by snapshot. Every counter only grows, so a stale read only stalls or refuses early, and the socket side never conflicts with the handler side.
* **Conflicts that matter.** Steps, claims, requeues and reaps read `rm` normally, and claims read `ra` normally, so a late step of a previous holder and a claim can't both commit. The node's reader reads `rm` normally to ring the right lease doorbell.
* **The ready queue.** A queued connection's `rm` holds its `rq` versionstamp, so a reap can delete the entry. A claim deletes the entry and writes `rx`.
* **Claim tokens only grow.** `rm` lives as long as the connection, through requeues.
* **Output.** `ro` and `rv` entries live from their step, or their reveal, until written; the writer clears both for `[written_to, new written_to)`.
* **Quota.** The byte counter (§3.1) is kept without reading values. It grows by input appended (`in_head`), output appended (raw bytes) and the state's growth. It shrinks by input cleared (`in_cleared`), output written (`written_to`), and the state's shrinking. A reap subtracts `in_head − in_cleared + out_head − written_to + state_len`.
* **The sweeper:**
  * reaps the connections (`rnc`) of every node whose `rk` has expired, then deletes that `rk`
  * reaps expired handler leases (svc.md §10)
  * deletes `rli` entries older than `limits.ephemeral_ttl_secs`
* **Ending a lease** deletes its `rl`, `rld` and every `rli` entry, after requeueing its connections.
* **Relay keys are transient:** `export` skips the prefixes above and `import` ignores them (operations.md §6); a socket can't move with the data.

### 3.10 Integrity: checkpoints, devices, leases (formats.md §14, api.md §15, §16)

`dev` is a 32-byte device fingerprint and `seq` an integer element. `name` is a lease name (1–64 bytes, client-chosen and preferably a token), a byte-string element.

| Key | Value |
|---|---|
| `pack("dk", fs, dev, seq)` | `versionstamp ‖ checkpoint`: a sealed device checkpoint (formats.md §14.2), as put |
| `pack("dkh", fs, dev)` | `u64 seq`: the device's newest checkpoint |
| `pack("dkd", fs)` | `versionstamp` of the last checkpoint put in the fs; watched to wake `cksub` streams |
| `pack("dv", dev)` | `user_fp(32) ‖ cert`: a device registered by its user (api.md §15.2) |
| `pack("dvu", user_fp, dev)` | empty: the devices a user has registered |
| `pack("dkem", dev)` | a device's FrodoKEM public key (15,632 B, formats.md §7.2): stored when `FP` of it is the `frodo_fp` of the device's certificate (api.md §15.2) |
| `pack("ls", fs, name)` | fenced lease: `holder(32) ‖ u64 token ‖ u64 expires_version` (api.md §16) |

* **Checkpoints.** A put reads `dkh` normally, so two puts of one `seq` can't both commit. It writes `dk` and `dkh`, rings `dkd`, and deletes `pack("dk", fs, dev, seq − checkpoint_keep)`, so a device keeps its newest `checkpoint_keep`. The checkpoint's bytes and key count toward the fs quota (`pack("q", …)`, §3.1), like KV values.
* **Devices.** `dv` is keyed by device, so a verifier finds a certificate by fingerprint. `dvu` lists a user's registered devices, for the per-user cap (api.md §15.2).
* **Leases** follow the consume leases (§3.3, §3.5): never deleted, so tokens only grow. A release sets `expires_version` to 0.
* `dk`, `dkh`, `dv`, `dvu`, `dkem` and `ls` are data (`export` copies them); `dkd` is a doorbell, never exported (like `meta`, §3.4).
* The fs header key `pack("hdr", fs)` (§3.1) holds either form of the header (formats.md §12, §12.1), and `pack("hdrx", fs, …)` its slots' extras (formats.md §12.2), changed only in the header's transaction.

### 3.11 Static files (fs 0, api.md §10)

The replicated source of `/unencrypted` (`unencrypted_source = "replicated"`), written by `zen-serve static push` (operations.md §9). It is plaintext: the "fs 0" of DESIGN-3 §4.2, which no `[[fs]]` may use. `gen` is an integer element; `path` is a file's path below `/unencrypted`, as served (UTF-8, `/`-separated, no empty, `.` or `..` segment), a string element; `i` is an integer element.

| Key | Value |
|---|---|
| `pack("sg")` | `u64` big-endian: the current generation |
| `pack("sf", gen, path)` | `u8 1 ‖ u64 size ‖ sha256(32)`: a file of generation `gen` (sizes big-endian) |
| `pack("sc", gen, path, i)` | chunk `i` of that file: 65,536 bytes, the last one shorter; an empty file has none |

* **A push** writes a whole new generation, one past the highest present in `sf` or `sc` (a push that was interrupted leaves its generation behind, and the next one skips it). It writes each file's chunks in transactions of at most 32, then the file's `sf`. Then one transaction sets `sg`: every node serves the new set from its next read on.
* **Clean-up,** in the transaction after the switch, clears every generation but the new one and the one `sg` held before. Responses already streaming from the previous generation finish; a response still reading a generation that a later push clears ends early (an errored body, never other bytes).
* **A read** gets `sg`, then the file's `sf`, then its chunks in batches, each batch a transaction of its own.
* `sg`, `sf` and `sc` are data: `export` copies them.

