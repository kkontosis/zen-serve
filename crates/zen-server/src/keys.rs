//! Keyspace builders (spec/keyspace.md §3).

use zen_store::key_after;
use zen_store::tuple::{Key, strinc};

/// Start of the keys strictly after `prefix ‖ vs(offset)` within `prefix`'s
/// range, and the end of that range.
pub fn after_offset(prefix: Key, offset: &[u8; 12]) -> (Vec<u8>, Vec<u8>) {
    let p = prefix.clone().finish();
    let at = prefix.vs(offset).finish();
    (key_after(&at), end_of(&p))
}

/// End of the range of keys starting with `prefix`.
pub fn end_of(prefix: &[u8]) -> Vec<u8> {
    strinc(prefix).unwrap_or_else(|| vec![0xFF])
}

// ---- KV

/// Prefix of an fs's KV keys.
pub fn kv_prefix(fs: u32) -> Vec<u8> {
    Key::new().str("kv").int(fs.into()).finish()
}

/// Storage key of a stored key.
pub fn kv(fs: u32, stored_key: &[u8]) -> Vec<u8> {
    let mut k = kv_prefix(fs);
    k.extend_from_slice(stored_key);
    k
}

/// Storage range of `[begin, end)` stored keys (`end` absent = end of fs).
pub fn kv_range(fs: u32, begin: &[u8], end: Option<&[u8]>) -> (Vec<u8>, Vec<u8>) {
    let b = kv(fs, begin);
    let e = match end {
        Some(e) => kv(fs, e),
        None => end_of(&kv_prefix(fs)),
    };
    (b, e)
}

/// fs header.
pub fn header(fs: u32) -> Vec<u8> {
    Key::new().str("hdr").int(fs.into()).finish()
}

/// A device slot's extra, its FrodoKEM ciphertext (formats.md §12.2).
pub fn header_extra(fs: u32, fp: &[u8; 32]) -> Vec<u8> {
    Key::new().str("hdrx").int(fs.into()).bytes(fp).finish()
}

/// Quota counter (`"bytes"` or `"keys"`).
pub fn quota(fs: u32, what: &str) -> Vec<u8> {
    Key::new().str("q").int(fs.into()).str(what).finish()
}

// ---- log

/// `("log", fs, topic)`.
pub fn log_prefix(fs: u32, topic: &[u8]) -> Key {
    Key::new().str("log").int(fs.into()).bytes(topic)
}

/// `("lk", fs, topic)`: the per-key index of a topic, in key order.
pub fn lk_topic(fs: u32, topic: &[u8]) -> Key {
    Key::new().str("lk").int(fs.into()).bytes(topic)
}

/// `("lk", fs, topic, key)`.
pub fn lk_prefix(fs: u32, topic: &[u8], key: &[u8]) -> Key {
    lk_topic(fs, topic).bytes(key)
}

/// Topic head.
pub fn topic_head(fs: u32, topic: &[u8]) -> Vec<u8> {
    Key::new().str("lh").int(fs.into()).bytes(topic).finish()
}

/// `("gl", fs)`.
pub fn gl_prefix(fs: u32) -> Key {
    Key::new().str("gl").int(fs.into())
}

/// `("tb", fs)`: the topics' byte counters.
pub fn topic_bytes_prefix(fs: u32) -> Key {
    Key::new().str("tb").int(fs.into())
}

/// A topic's bytes (retention, api.md §7.3).
pub fn topic_bytes(fs: u32, topic: &[u8]) -> Vec<u8> {
    topic_bytes_prefix(fs).bytes(topic).finish()
}

/// A member's retention rule for a topic.
pub fn retention_member(fs: u32, topic: &[u8]) -> Vec<u8> {
    Key::new().str("rt").int(fs.into()).bytes(topic).finish()
}

/// An admin's retention rule for a topic.
pub fn retention_admin(fs: u32, topic: &[u8]) -> Vec<u8> {
    Key::new().str("ra").int(fs.into()).bytes(topic).finish()
}

/// An admin's retention rule for an fs.
pub fn retention_admin_fs(fs: u32) -> Vec<u8> {
    Key::new().str("raf").int(fs.into()).finish()
}

/// A topic's retention holds (api.md §7.3).
pub fn hold_prefix(fs: u32, topic: &[u8]) -> Key {
    Key::new().str("rh").int(fs.into()).bytes(topic)
}

/// One retention hold.
pub fn hold(fs: u32, topic: &[u8], name: &[u8]) -> Vec<u8> {
    hold_prefix(fs, topic).bytes(name).finish()
}

/// A topic's `trimmed_to`: the newest event retention removed.
pub fn trimmed_to(fs: u32, topic: &[u8]) -> Vec<u8> {
    Key::new().str("rf").int(fs.into()).bytes(topic).finish()
}

/// fs-wide log head.
pub fn fs_head(fs: u32) -> Vec<u8> {
    Key::new().str("gh").int(fs.into()).finish()
}

// ---- consumer groups

/// Group definition.
pub fn group(fs: u32, group: &[u8]) -> Vec<u8> {
    Key::new().str("cg").int(fs.into()).bytes(group).finish()
}

/// `("ct", fs, topic)`: groups on a topic.
pub fn topic_groups(fs: u32, topic: &[u8]) -> Key {
    Key::new().str("ct").int(fs.into()).bytes(topic)
}

/// `("lp", fs, group, part)`: a partitioned group's index of its topic's
/// events by partition, `… vs → ∅`, written on append (keyspace.md §3.3).
pub fn partition_index(fs: u32, group: &[u8], part: u32) -> Key {
    Key::new()
        .str("lp")
        .int(fs.into())
        .bytes(group)
        .int(part.into())
}

/// Committed cursor of a partition.
pub fn cursor(fs: u32, group: &[u8], part: u32) -> Vec<u8> {
    Key::new()
        .str("cc")
        .int(fs.into())
        .bytes(group)
        .int(part.into())
        .finish()
}

/// Lease of a partition.
pub fn lease(fs: u32, group: &[u8], part: u32) -> Vec<u8> {
    Key::new()
        .str("cl")
        .int(fs.into())
        .bytes(group)
        .int(part.into())
        .finish()
}

/// Per-key committed cursor.
pub fn key_cursor(fs: u32, group: &[u8], key: &[u8]) -> Vec<u8> {
    Key::new()
        .str("kc")
        .int(fs.into())
        .bytes(group)
        .bytes(key)
        .finish()
}

/// `("kr", fs, group)`: the ready list.
pub fn ready_prefix(fs: u32, group: &[u8]) -> Key {
    Key::new().str("kr").int(fs.into()).bytes(group)
}

/// Pointer to a key's ready entry.
pub fn ready_ptr(fs: u32, group: &[u8], key: &[u8]) -> Vec<u8> {
    Key::new()
        .str("kp")
        .int(fs.into())
        .bytes(group)
        .bytes(key)
        .finish()
}

/// A key's claim.
pub fn claim(fs: u32, group: &[u8], key: &[u8]) -> Vec<u8> {
    Key::new()
        .str("km")
        .int(fs.into())
        .bytes(group)
        .bytes(key)
        .finish()
}

/// Attempt counter of a partition or key.
pub fn attempts(fs: u32, group: &[u8], sub: &Sub) -> Vec<u8> {
    let k = Key::new().str("ca").int(fs.into()).bytes(group);
    match sub {
        Sub::Part(p) => k.int((*p).into()),
        Sub::Key(key) => k.bytes(key),
    }
    .finish()
}

/// `("dlq", fs, group)`.
pub fn dlq_prefix(fs: u32, group: &[u8]) -> Key {
    Key::new().str("dlq").int(fs.into()).bytes(group)
}

/// A partition or a key of a group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sub {
    /// Partition (lease modes).
    Part(u32),
    /// Key token (`per_key`).
    Key(Vec<u8>),
}

// ---- commits, ACL

/// Idempotency record.
pub fn commit_record(commit_id: &[u8]) -> Vec<u8> {
    Key::new().str("cid").bytes(commit_id).finish()
}

/// `("cix")`: idempotency expiry index.
pub fn commit_index() -> Key {
    Key::new().str("cix")
}

/// ACL version.
pub fn acl(version: u64) -> Vec<u8> {
    Key::new().str("acl").int(version as i64).finish()
}

/// ACL head pointer.
pub fn acl_head() -> Vec<u8> {
    Key::new().str("acl_head").finish()
}

// ---- sessions, challenges, ephemeral ring, metadata

/// A session, by the hash of its bearer token.
pub fn session(token_hash: &[u8; 32]) -> Vec<u8> {
    Key::new().str("sess").bytes(token_hash).finish()
}

/// All sessions.
pub fn session_prefix() -> Vec<u8> {
    Key::new().str("sess").finish()
}

/// A consumed challenge.
pub fn challenge(c: &[u8]) -> Vec<u8> {
    Key::new().str("chal").bytes(c).finish()
}

/// All consumed challenges.
pub fn challenge_prefix() -> Vec<u8> {
    Key::new().str("chal").finish()
}

/// `("eph", fs)`: the ephemeral ring.
pub fn eph_prefix(fs: u32) -> Key {
    Key::new().str("eph").int(fs.into())
}

/// Ephemeral ring head, watched by tailers.
pub fn eph_head(fs: u32) -> Vec<u8> {
    Key::new().str("eh").int(fs.into()).finish()
}

/// The pinned sign-in origins (auth.md §5.2): exported with the data, not
/// server metadata, so a restored or migrated cluster keeps its pin.
pub fn origin_pins() -> Vec<u8> {
    Key::new().str("origins").finish()
}

/// `("cred", user)`: a user's stored credentials (auth.md §4).
pub fn creds_of(user: &[u8; 32]) -> Vec<u8> {
    Key::new().str("cred").bytes(user).finish()
}

/// `("cred")`: every stored credential.
pub fn creds_prefix() -> Vec<u8> {
    Key::new().str("cred").finish()
}

/// A stored credential: `("cred", user, id)` → CBOR record.
pub fn cred(user: &[u8; 32], id: &[u8; 32]) -> Vec<u8> {
    Key::new().str("cred").bytes(user).bytes(id).finish()
}

/// A credential's owner by id: `("credx", id)` → `user_fp(32)`.
pub fn cred_owner(id: &[u8; 32]) -> Vec<u8> {
    Key::new().str("credx").bytes(id).finish()
}

/// The login-name index of a method with a login name (auth.md §4.2):
/// `("login", H(name))` for method 6, which predates the method element,
/// and `("login", H(name), method)` for the others (method 3)
/// → `user_fp(32) ‖ cred_id(32)`.
pub fn login(method: u8, name_hash: &[u8; 32]) -> Vec<u8> {
    let k = Key::new().str("login").bytes(name_hash);
    if method == 6 {
        k.finish()
    } else {
        k.int(method.into()).finish()
    }
}

/// The key the fake sign-in parameters for unknown login names are
/// derived with (auth.md §4.2): 32 random bytes, exported with the data.
pub fn params_key() -> Vec<u8> {
    Key::new().str("auth_key").str("params").finish()
}

/// The OPAQUE server setup (auth.md §8.1): the OPRF seed and the AKE key
/// pair, exported with the data. Losing it invalidates every OPAQUE record.
pub fn opaque_setup() -> Vec<u8> {
    Key::new().str("auth_key").str("opaque").finish()
}

/// Server metadata.
pub fn meta(name: &str) -> Vec<u8> {
    Key::new().str("meta").str(name).finish()
}

/// `("meta")`: all server metadata, private to one store or cluster.
pub fn meta_prefix() -> Vec<u8> {
    Key::new().str("meta").finish()
}

// ---- filesystem trees (keyspace.md §3.6)

/// `("tr", fs)`: tree headers of an fs.
pub fn trees(fs: u32) -> Key {
    Key::new().str("tr").int(fs.into())
}

/// Tree header.
pub fn tree_header(fs: u32, tree: &[u8]) -> Vec<u8> {
    trees(fs).bytes(tree).finish()
}

/// Tree head versionstamp, watched by change long-polls.
pub fn tree_head(fs: u32, tree: &[u8]) -> Vec<u8> {
    Key::new().str("th").int(fs.into()).bytes(tree).finish()
}

/// Node record.
pub fn node(fs: u32, tree: &[u8], node: &[u8]) -> Vec<u8> {
    Key::new()
        .str("tn")
        .int(fs.into())
        .bytes(tree)
        .bytes(node)
        .finish()
}

/// `("tc", fs, tree, parent)`: children of a node.
pub fn children(fs: u32, tree: &[u8], parent: &[u8]) -> Key {
    Key::new()
        .str("tc")
        .int(fs.into())
        .bytes(tree)
        .bytes(parent)
}

/// `("tm", fs, tree)`: the move log.
pub fn move_log(fs: u32, tree: &[u8]) -> Key {
    Key::new().str("tm").int(fs.into()).bytes(tree)
}

/// `("tv", fs, tree)`: the change index.
pub fn changes(fs: u32, tree: &[u8]) -> Key {
    Key::new().str("tv").int(fs.into()).bytes(tree)
}

/// `("ts", fs)`: the trees of an fs that the sweeper visits.
pub fn sweep_index(fs: u32) -> Key {
    Key::new().str("ts").int(fs.into())
}

/// A tree that may have work for the sweeper: `("ts", fs, tree)` → ∅,
/// written with every move, cleared by the sweeper once there is none.
pub fn sweep_needed(fs: u32, tree: &[u8]) -> Vec<u8> {
    sweep_index(fs).bytes(tree).finish()
}

/// `("tsi", fs)` → ∅: the sweep index lists every tree with work, including
/// trees from before it existed (backfilled once from the tree headers).
pub fn sweep_index_ready(fs: u32) -> Vec<u8> {
    Key::new().str("tsi").int(fs.into()).finish()
}

/// The tree's trash-purge cursor: `("tq", fs, tree)` → the `TRASH` child
/// the next purge round starts at.
pub fn trash_cursor(fs: u32, tree: &[u8]) -> Vec<u8> {
    Key::new().str("tq").int(fs.into()).bytes(tree).finish()
}

/// `("tx", fs, tree)`: tombstones.
pub fn tombstones(fs: u32, tree: &[u8]) -> Key {
    Key::new().str("tx").int(fs.into()).bytes(tree)
}

/// A purged node's tombstone by id: `("tp", fs, tree, node)` → `cvs(12)`.
pub fn purged(fs: u32, tree: &[u8], node: &[u8]) -> Vec<u8> {
    Key::new()
        .str("tp")
        .int(fs.into())
        .bytes(tree)
        .bytes(node)
        .finish()
}

/// `("tf", fs, tree, node)`: content versions of a node.
pub fn versions(fs: u32, tree: &[u8], node: &[u8]) -> Key {
    Key::new().str("tf").int(fs.into()).bytes(tree).bytes(node)
}

/// Sealed chunk.
pub fn chunk(fs: u32, id: &[u8]) -> Vec<u8> {
    Key::new().str("ck").int(fs.into()).bytes(id).finish()
}

/// Chunk reference count.
pub fn chunk_refs(fs: u32, id: &[u8]) -> Vec<u8> {
    Key::new().str("cr").int(fs.into()).bytes(id).finish()
}

/// `("cz", fs)`: chunk GC candidates.
pub fn chunk_gc(fs: u32) -> Key {
    Key::new().str("cz").int(fs.into())
}

/// A chunk's newest GC candidate: `("cp", fs, chunk)` → `cvs(12)`.
pub fn chunk_gc_ptr(fs: u32, id: &[u8]) -> Vec<u8> {
    Key::new().str("cp").int(fs.into()).bytes(id).finish()
}

/// A chunk-list page (formats.md §11.6).
pub fn page(fs: u32, id: &[u8]) -> Vec<u8> {
    Key::new().str("pg").int(fs.into()).bytes(id).finish()
}

/// Page reference count.
pub fn page_refs(fs: u32, id: &[u8]) -> Vec<u8> {
    Key::new().str("pr").int(fs.into()).bytes(id).finish()
}

/// `("pz", fs)`: page GC candidates.
pub fn page_gc(fs: u32) -> Key {
    Key::new().str("pz").int(fs.into())
}

/// A page's newest GC candidate: `("pc", fs, page)` → `cvs(12)`.
pub fn page_gc_ptr(fs: u32, id: &[u8]) -> Vec<u8> {
    Key::new().str("pc").int(fs.into()).bytes(id).finish()
}

/// An upload session (api.md §12.1): `("us", fs, session)` →
/// `user_fp(32) ‖ u64 expires_version`.
pub fn upload_session(fs: u32, session: &[u8]) -> Vec<u8> {
    Key::new().str("us").int(fs.into()).bytes(session).finish()
}

/// `("ur", fs, session)`: the references a session holds.
pub fn upload_refs(fs: u32, session: &[u8]) -> Key {
    Key::new().str("ur").int(fs.into()).bytes(session)
}

/// One reference of a session: `("ur", fs, session, kind, id)`, kind 1
/// for a chunk and 2 for a page.
pub fn upload_ref(fs: u32, session: &[u8], kind: u8, id: &[u8]) -> Vec<u8> {
    upload_refs(fs, session).int(kind.into()).bytes(id).finish()
}

/// `("sp", fs, session)`: a share link's parts (api.md §17), held by its
/// session.
pub fn share_parts(fs: u32, session: &[u8]) -> Key {
    Key::new().str("sp").int(fs.into()).bytes(session)
}

/// `("sp", fs)`: every share link's parts on `fs`.
pub fn all_share_parts(fs: u32) -> Key {
    Key::new().str("sp").int(fs.into())
}

/// A share link's part `i`: `("sp", fs, session, i)` → the sealed part.
pub fn share_part(fs: u32, session: &[u8], i: u32) -> Vec<u8> {
    share_parts(fs, session).int(i.into()).finish()
}

/// `("ux", fs)`: the sessions by expiry (0 once closed).
pub fn upload_expiry(fs: u32) -> Key {
    Key::new().str("ux").int(fs.into())
}

/// A session's expiry entry: `("ux", fs, expires_version, session)`.
pub fn upload_expiry_entry(fs: u32, expires: u64, session: &[u8]) -> Vec<u8> {
    upload_expiry(fs)
        .int(expires as i64)
        .bytes(session)
        .finish()
}

/// `("uu", fs, user)`: a user's sessions.
pub fn upload_user(fs: u32, user: &[u8]) -> Key {
    Key::new().str("uu").int(fs.into()).bytes(user)
}

/// A user's session: `("uu", fs, user, session)` → `u64 expires_version`.
pub fn upload_user_entry(fs: u32, user: &[u8], session: &[u8]) -> Vec<u8> {
    upload_user(fs, user).bytes(session).finish()
}

// ---- CRDT rows (keyspace.md §3.8)

/// `("co", fs, object)`: row register.
pub fn crdt_row(fs: u32, object: &[u8]) -> Vec<u8> {
    Key::new().str("co").int(fs.into()).bytes(object).finish()
}

/// `("cw", fs, object)`: the object's `lww` registers.
pub fn crdt_lww(fs: u32, object: &[u8]) -> Key {
    Key::new().str("cw").int(fs.into()).bytes(object)
}

/// `("cn", fs, object)`: the object's counter entries.
pub fn crdt_ctr(fs: u32, object: &[u8]) -> Key {
    Key::new().str("cn").int(fs.into()).bytes(object)
}

/// `("cs", fs, object)`: the object's set dots.
pub fn crdt_set(fs: u32, object: &[u8]) -> Key {
    Key::new().str("cs").int(fs.into()).bytes(object)
}

/// `("cv", fs)`: the object index; `("cv", fs, object)` → last change.
pub fn crdt_objects(fs: u32) -> Key {
    Key::new().str("cv").int(fs.into())
}

/// `("cd", fs)`: GC candidates by last change.
pub fn crdt_gc(fs: u32) -> Key {
    Key::new().str("cd").int(fs.into())
}

// ---- relayed services (keyspace.md §3.9)

/// Every relay key's first element: transient, never exported.
pub const RELAY_TAGS: [&str; 20] = [
    "rc", "rh", "rw", "ra", "rm", "rz", "ri", "ro", "rv", "rs", "rq", "rqh", "rl", "rx", "rld",
    "rli", "rk", "rn", "rnq", "rnc",
];

/// The packed first element of every relay key. A packed text element ends
/// in its terminator, so `"rc"` doesn't match `"rcx"`.
pub fn relay_prefixes() -> Vec<Vec<u8>> {
    RELAY_TAGS
        .iter()
        .map(|t| Key::new().str(t).finish())
        .collect()
}

/// `(tag, fs, svc)`.
pub fn svc_key(tag: &str, fs: u32, svc: &[u8]) -> Key {
    Key::new().str(tag).int(fs.into()).bytes(svc)
}

/// `(tag, fs, svc, conn)`: a connection's `rc rh rw ra rm rz rs` key, or
/// the prefix of its `ri ro rv` entries (then `.int(off)`).
pub fn conn_key(tag: &str, fs: u32, svc: &[u8], conn: &[u8]) -> Key {
    svc_key(tag, fs, svc).bytes(conn)
}

/// A connection's single key (`rc rh rw ra rm rz rs`).
pub fn conn(tag: &str, fs: u32, svc: &[u8], conn: &[u8]) -> Vec<u8> {
    conn_key(tag, fs, svc, conn).finish()
}

/// `("rq", fs, svc)`: the ready queue.
pub fn svc_queue(fs: u32, svc: &[u8]) -> Key {
    svc_key("rq", fs, svc)
}

/// The queue doorbell.
pub fn svc_queue_bell(fs: u32, svc: &[u8]) -> Vec<u8> {
    svc_key("rqh", fs, svc).finish()
}

/// A handler lease: `("rl", fs, svc, lease)`.
pub fn svc_lease(fs: u32, svc: &[u8], lease: &[u8]) -> Vec<u8> {
    svc_key("rl", fs, svc).bytes(lease).finish()
}

/// `("rx", fs, svc, lease)`: the connections claimed under a lease.
pub fn svc_claims(fs: u32, svc: &[u8], lease: &[u8]) -> Key {
    svc_key("rx", fs, svc).bytes(lease)
}

/// A lease's doorbell.
pub fn svc_lease_bell(fs: u32, svc: &[u8], lease: &[u8]) -> Vec<u8> {
    svc_key("rld", fs, svc).bytes(lease).finish()
}

/// `("rli", fs, svc, lease)`: a lease's input log.
pub fn svc_lease_input(fs: u32, svc: &[u8], lease: &[u8]) -> Key {
    svc_key("rli", fs, svc).bytes(lease)
}

/// `("rk")`, then `.bytes(node)`: node leases.
pub fn node_leases() -> Key {
    Key::new().str("rk")
}

/// A node lease.
pub fn node_lease(node: &[u8]) -> Vec<u8> {
    node_leases().bytes(node).finish()
}

/// A node's doorbell.
pub fn node_bell(node: &[u8]) -> Vec<u8> {
    Key::new().str("rn").bytes(node).finish()
}

/// `("rnq", node)`: work for a node's writer.
pub fn node_work(node: &[u8]) -> Key {
    Key::new().str("rnq").bytes(node)
}

/// `("rnc", node)`: a node's connections, then `(fs, svc, conn)`.
pub fn node_conns(node: &[u8]) -> Key {
    Key::new().str("rnc").bytes(node)
}

// ---- integrity: checkpoints, devices, leases (keyspace.md §3.10)

/// `("dk", fs, dev)`: a device's checkpoints, then `.int(seq)`.
pub fn ckpts(fs: u32, dev: &[u8]) -> Key {
    Key::new().str("dk").int(fs.into()).bytes(dev)
}

/// A device checkpoint.
pub fn ckpt(fs: u32, dev: &[u8], seq: u64) -> Vec<u8> {
    ckpts(fs, dev).int(seq as i64).finish()
}

/// `("dkh", fs)`: the devices' heads, then `.bytes(dev)`.
pub fn ckpt_heads(fs: u32) -> Key {
    Key::new().str("dkh").int(fs.into())
}

/// A device's newest checkpoint seq.
pub fn ckpt_head(fs: u32, dev: &[u8]) -> Vec<u8> {
    ckpt_heads(fs).bytes(dev).finish()
}

/// `("dkd", fs)`: the checkpoint doorbell.
pub fn ckpt_bell(fs: u32) -> Vec<u8> {
    Key::new().str("dkd").int(fs.into()).finish()
}

/// Prefix of every checkpoint doorbell (not exported).
pub fn ckpt_bells() -> Vec<u8> {
    Key::new().str("dkd").finish()
}

/// A registered device: `user ‖ cert`.
pub fn device(dev: &[u8]) -> Vec<u8> {
    Key::new().str("dv").bytes(dev).finish()
}

/// A device's FrodoKEM public key (api.md §15.2).
pub fn device_kem(dev: &[u8]) -> Vec<u8> {
    Key::new().str("dkem").bytes(dev).finish()
}

/// `("dvu", user)`: the devices a user registered, then `.bytes(dev)`.
pub fn user_devices(user: &[u8]) -> Key {
    Key::new().str("dvu").bytes(user)
}

/// A fenced lease (api.md §16).
pub fn named_lease(fs: u32, name: &[u8]) -> Vec<u8> {
    Key::new().str("ls").int(fs.into()).bytes(name).finish()
}

// ---- static files, fs 0 (keyspace.md §3.11)

/// `("sg")`: the current generation of the replicated static files.
pub fn static_gen() -> Vec<u8> {
    Key::new().str("sg").finish()
}

/// `("sf")` or `("sc")`, the files or the chunks of every generation; then
/// `.int(gen)`.
pub fn static_tag(tag: &str) -> Key {
    Key::new().str(tag)
}

/// `("sf", gen, path)`: a file of a generation.
pub fn static_file(generation: u64, path: &str) -> Vec<u8> {
    Key::new()
        .str("sf")
        .int(generation as i64)
        .str(path)
        .finish()
}

/// `("sc", gen, path)`: a file's chunks, then `.int(i)`.
pub fn static_chunks(generation: u64, path: &str) -> Key {
    Key::new().str("sc").int(generation as i64).str(path)
}
