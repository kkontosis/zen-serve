//! The server-merged CRDT filesystem (spec/fs.md):
//! * [`Engine`] applies chunk uploads and filesystem operations inside the
//!   `/v1/commit` transaction: the Kleppmann move-tree with undo/redo over
//!   the move log, LWW meta, multi-value content, chunk reference counts.
//! * Read endpoints (api.md §12).
//! * [`sweep`]: move-log trimming, trash purge, tombstones, chunk GC.

use crate::acl::R_READ;
use crate::auth::Caller;
use crate::cbor::Cbor;
use crate::error::*;
use crate::ids::offset;
use crate::keys;
use crate::state::Shared;
use crate::txn::txn_loop;
use axum::extract::State;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::{Duration, Instant};
use zen_core::fs::{self as zfs, Id, ROOT, TRASH, hlc_ms};
use zen_proto::{
    ByteBuf, Change, Changes, ChunkData, ChunkPut, Chunks, ChunksGet, CrdtOp, FileGet, NodeState,
    Nodes, PageData, PagePut, Pages, PagesGet, TreeChain, TreeChanges, TreeChildren, TreeEntry,
    TreeGet, TreeList, TreeRef, Trees, Version as FileVersion, Versions,
};
use zen_store::tuple::{Elem, strinc, unpack_prefix};
use zen_store::{Storage, Txn, VERSIONS_PER_SEC, Version, key_after, stamp_of};

const MAX_WAIT_MS: u32 = 30_000;
/// Fixed part of a node record after `changed`.
const REC_FIXED: usize = 1 + 16 + 8 + 32 + 8 + 32 + 4;

/// An operation timestamp `(hlc, device)`, ordered by hlc then device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ts {
    /// Hybrid logical clock.
    pub hlc: u64,
    /// Device fingerprint.
    pub dev: [u8; 32],
}

/// A node record (keyspace.md §3.6).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NodeRec {
    /// Change offset as stored.
    pub changed: [u8; 12],
    /// Current parent.
    pub parent: Option<Id>,
    /// Timestamp of the move that set `parent`.
    pub move_ts: Ts,
    /// LWW meta.
    pub meta: Option<(Ts, Vec<u8>)>,
    /// Number of content versions.
    pub versions: u32,
}

impl NodeRec {
    /// Everything after `changed(12)`.
    fn body(&self) -> Vec<u8> {
        let meta_len = self.meta.as_ref().map_or(0, |m| m.1.len());
        let mut b = Vec::with_capacity(REC_FIXED + meta_len);
        b.push(u8::from(self.parent.is_some()) | u8::from(self.meta.is_some()) << 1);
        b.extend_from_slice(&self.parent.unwrap_or_default());
        b.extend_from_slice(&self.move_ts.hlc.to_be_bytes());
        b.extend_from_slice(&self.move_ts.dev);
        let (mts, meta) = match &self.meta {
            Some((ts, m)) => (*ts, &m[..]),
            None => (Ts::default(), &[][..]),
        };
        b.extend_from_slice(&mts.hlc.to_be_bytes());
        b.extend_from_slice(&mts.dev);
        b.extend_from_slice(&self.versions.to_be_bytes());
        b.extend_from_slice(meta);
        b
    }

    fn decode(v: &[u8]) -> ApiResult<Self> {
        if v.len() < 12 + REC_FIXED {
            return Err(internal("bad node record"));
        }
        let changed = v[..12].try_into().expect("12");
        let b = &v[12..];
        let flags = b[0];
        let id = |r: std::ops::Range<usize>| -> [u8; 16] { b[r].try_into().expect("16") };
        let dev = |r: std::ops::Range<usize>| -> [u8; 32] { b[r].try_into().expect("32") };
        let u64_at = |at: usize| u64::from_be_bytes(b[at..at + 8].try_into().expect("8"));
        let move_ts = Ts {
            hlc: u64_at(17),
            dev: dev(25..57),
        };
        let meta_ts = Ts {
            hlc: u64_at(57),
            dev: dev(65..97),
        };
        let versions = u32::from_be_bytes(b[97..101].try_into().expect("4"));
        Ok(NodeRec {
            changed,
            parent: (flags & 1 != 0).then(|| id(1..17)),
            move_ts,
            meta: (flags & 2 != 0).then(|| (meta_ts, b[REC_FIXED..].to_vec())),
            versions,
        })
    }

    /// The API view of the node.
    pub fn state(&self, node: &Id) -> NodeState {
        NodeState {
            node: node.to_vec(),
            parent: self.parent.map(|p| p.to_vec()),
            move_hlc: self.move_ts.hlc,
            move_device: self.move_ts.dev.to_vec(),
            meta: self.meta.as_ref().map(|m| m.1.clone()),
            meta_hlc: self.meta.as_ref().map(|m| m.0.hlc),
            meta_device: self.meta.as_ref().map(|m| m.0.dev.to_vec()),
            versions: self.versions,
            changed: self.changed.to_vec(),
        }
    }
}

/// A move-log entry: the move and the parent/timestamp it replaced.
#[derive(Clone, Debug)]
struct LogEntry {
    node: Id,
    parent: Id,
    old: Option<(Id, Ts)>,
}

impl LogEntry {
    fn encode(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(32 + 1 + 56);
        b.extend_from_slice(&self.node);
        b.extend_from_slice(&self.parent);
        match &self.old {
            Some((p, ts)) => {
                b.push(1);
                b.extend_from_slice(p);
                b.extend_from_slice(&ts.hlc.to_be_bytes());
                b.extend_from_slice(&ts.dev);
            }
            None => b.push(0),
        }
        b
    }

    fn decode(v: &[u8]) -> ApiResult<Self> {
        let bad = || internal("bad move-log entry");
        if v.len() < 33 {
            return Err(bad());
        }
        let old = match v[32] {
            0 => None,
            1 if v.len() == 33 + 56 => Some((
                v[33..49].try_into().expect("16"),
                Ts {
                    hlc: u64::from_be_bytes(v[49..57].try_into().expect("8")),
                    dev: v[57..89].try_into().expect("32"),
                },
            )),
            _ => return Err(bad()),
        };
        Ok(LogEntry {
            node: v[..16].try_into().expect("16"),
            parent: v[16..32].try_into().expect("16"),
            old,
        })
    }
}

/// Tree header: `u64 ops ‖ chain(32) ‖ resync_before(12)`.
#[derive(Clone, Debug, Default)]
pub struct Header {
    /// Operations applied.
    pub ops: u64,
    /// Op chain head.
    pub chain: [u8; 32],
    /// Change cursors before this need a full resync.
    pub resync_before: [u8; 12],
}

impl Header {
    fn encode(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(52);
        b.extend_from_slice(&self.ops.to_be_bytes());
        b.extend_from_slice(&self.chain);
        b.extend_from_slice(&self.resync_before);
        b
    }

    fn decode(v: &[u8]) -> ApiResult<Self> {
        if v.len() != 52 {
            return Err(internal("bad tree header"));
        }
        Ok(Header {
            ops: u64::from_be_bytes(v[..8].try_into().expect("8")),
            chain: v[8..40].try_into().expect("32"),
            resync_before: v[40..52].try_into().expect("12"),
        })
    }
}

/// A version's chunk list: inline, or the pages that hold it (fs.md §4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Content {
    Chunks(Vec<Id>),
    Pages(Vec<Id>),
}

impl Content {
    fn ids(&self) -> &[Id] {
        match self {
            Content::Chunks(c) | Content::Pages(c) => c,
        }
    }
}

/// The `u32` in place of an inline chunk count that marks a paged version.
const PAGED: u32 = u32::MAX;

/// A content version: `dev(32) ‖ u32 n ‖ n × chunk ‖ manifest`, or for a
/// paged one `dev(32) ‖ u32 0xFFFFFFFF ‖ u32 m ‖ m × page ‖ manifest`.
fn encode_version(dev: &[u8; 32], content: &Content, manifest: &[u8]) -> Vec<u8> {
    let ids = content.ids();
    let mut b = Vec::with_capacity(40 + 16 * ids.len() + manifest.len());
    b.extend_from_slice(dev);
    if let Content::Pages(_) = content {
        b.extend_from_slice(&PAGED.to_be_bytes());
    }
    b.extend_from_slice(&(ids.len() as u32).to_be_bytes());
    for c in ids {
        b.extend_from_slice(c);
    }
    b.extend_from_slice(manifest);
    b
}

pub(crate) fn decode_version(v: &[u8]) -> ApiResult<([u8; 32], Content, Vec<u8>)> {
    let bad = || internal("bad content version");
    if v.len() < 36 {
        return Err(bad());
    }
    let mut at = 32;
    let mut n = u32::from_be_bytes(v[at..at + 4].try_into().expect("4"));
    at += 4;
    let paged = n == PAGED;
    if paged {
        if v.len() < at + 4 {
            return Err(bad());
        }
        n = u32::from_be_bytes(v[at..at + 4].try_into().expect("4"));
        at += 4;
    }
    let end = at + 16 * n as usize;
    if v.len() < end {
        return Err(bad());
    }
    let ids = v[at..end]
        .chunks(16)
        .map(|c| c.try_into().expect("16"))
        .collect();
    let content = if paged {
        Content::Pages(ids)
    } else {
        Content::Chunks(ids)
    };
    Ok((v[..32].try_into().expect("32"), content, v[end..].to_vec()))
}

/// The single 16-byte id element after `pfx_len` bytes of a key.
fn tail_id(k: &[u8], pfx_len: usize) -> ApiResult<Id> {
    match unpack_prefix(&k[pfx_len..], 1)
        .map_err(|_| internal("bad key"))?
        .0
        .as_slice()
    {
        [Elem::Bytes(b)] => b[..].try_into().map_err(|_| internal("bad id in key")),
        _ => Err(internal("bad key")),
    }
}

/// A 16-byte id from the wire.
pub fn id16(b: &[u8], what: &str) -> ApiResult<Id> {
    b.try_into()
        .map_err(|_| bad_request(format!("{what} must be 16 bytes")))
}

/// Refuse an `hlc` too far ahead of `now_ms` (`clock_skew`) or older than
/// the horizon (`stale_op`), fs.md §3.4.
pub(crate) fn check_clock(st: &Shared, now_ms: u64, hlc: u64) -> ApiResult<()> {
    let l = &st.cfg.limits;
    if hlc > i64::MAX as u64 {
        return Err(bad_request("hlc out of range"));
    }
    if hlc_ms(hlc) > now_ms + l.crdt_max_skew_ms {
        return Err(clock_skew(format!(
            "hlc is ahead of the server clock ({now_ms} ms)"
        )));
    }
    if hlc_ms(hlc).saturating_add(l.crdt_horizon_secs * 1000) < now_ms {
        return Err(stale_op("hlc is older than the horizon; rebase"));
    }
    Ok(())
}

pub(crate) fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Make a chunk a GC candidate as of this commit, and point the chunk's
/// `cp` entry at that candidate: an earlier candidate of the same chunk no
/// longer counts, so the grace period restarts.
fn gc_candidate(t: &mut Box<dyn Txn>, fs: u32, chunk: &Id) {
    let (p, s) = keys::chunk_gc(fs)
        .vs_incomplete(0)
        .bytes(chunk)
        .finish_incomplete();
    t.set_versionstamped_key(&p, &s, &[]);
    // `cvs = stamp ‖ u16(0)`, the same element the candidate key carries.
    t.set_versionstamped_value(&keys::chunk_gc_ptr(fs, chunk), &[], &[0, 0]);
}

/// Release one reference to a chunk and make it a GC candidate.
pub(crate) fn release_chunk(t: &mut Box<dyn Txn>, fs: u32, chunk: &Id) {
    t.atomic_add(&keys::chunk_refs(fs, chunk), -1);
    gc_candidate(t, fs, chunk);
}

/// Make a page a GC candidate as of this commit (as [`gc_candidate`]).
fn page_gc_candidate(t: &mut Box<dyn Txn>, fs: u32, page: &Id) {
    let (p, s) = keys::page_gc(fs)
        .vs_incomplete(0)
        .bytes(page)
        .finish_incomplete();
    t.set_versionstamped_key(&p, &s, &[]);
    t.set_versionstamped_value(&keys::page_gc_ptr(fs, page), &[], &[0, 0]);
}

/// Release one reference to a page and make it a GC candidate.
pub(crate) fn release_page(t: &mut Box<dyn Txn>, fs: u32, page: &Id) {
    t.atomic_add(&keys::page_refs(fs, page), -1);
    page_gc_candidate(t, fs, page);
}

/// Release a version's references: to its chunks, or to its pages.
fn release_content(t: &mut Box<dyn Txn>, fs: u32, content: &Content) {
    match content {
        Content::Chunks(chunks) => {
            for c in chunks {
                release_chunk(t, fs, c);
            }
        }
        Content::Pages(pages) => {
            for p in pages {
                release_page(t, fs, p);
            }
        }
    }
}

type NodeKey = (u32, Id, Id);

/// Applies one commit's chunks and filesystem operations.
pub struct Engine<'a> {
    st: &'a Shared,
    device: [u8; 32],
    now_ms: u64,
    nodes: HashMap<NodeKey, Option<NodeRec>>,
    orig: HashMap<NodeKey, Option<NodeRec>>,
    dirty: BTreeSet<NodeKey>,
    /// Nodes whose content changed: re-stamped even if the record is not.
    touched: HashSet<NodeKey>,
    trees: BTreeMap<(u32, Id), Header>,
    /// Trees with new moves: listed in the sweep index on flush.
    moved: BTreeSet<(u32, Id)>,
    new_chunks: HashSet<(u32, Id)>,
    new_pages: HashSet<(u32, Id)>,
    /// The commit's upload session (api.md §12.1), and what it referenced
    /// in this commit.
    session: Option<(u32, crate::upload::Session)>,
    referenced: HashSet<(u8, Id)>,
    /// Writes so far (the next write's dot index).
    pub writes: u16,
    /// Quota deltas per fs: (bytes, keys).
    pub delta: HashMap<u32, (i64, i64)>,
}

impl<'a> Engine<'a> {
    /// A fresh engine for one transaction attempt.
    pub fn new(st: &'a Shared, device: [u8; 32]) -> Self {
        Engine {
            st,
            device,
            now_ms: unix_ms(),
            nodes: HashMap::new(),
            orig: HashMap::new(),
            dirty: BTreeSet::new(),
            touched: HashSet::new(),
            trees: BTreeMap::new(),
            moved: BTreeSet::new(),
            new_chunks: HashSet::new(),
            new_pages: HashSet::new(),
            session: None,
            referenced: HashSet::new(),
            writes: 0,
            delta: HashMap::new(),
        }
    }

    async fn get_node(&mut self, t: &mut Box<dyn Txn>, k: NodeKey) -> ApiResult<Option<NodeRec>> {
        if let Some(r) = self.nodes.get(&k) {
            return Ok(r.clone());
        }
        let r = match t.get(&keys::node(k.0, &k.1, &k.2)).await? {
            Some(v) => Some(NodeRec::decode(&v)?),
            None => None,
        };
        self.orig.insert(k, r.clone());
        self.nodes.insert(k, r.clone());
        Ok(r)
    }

    fn put_node(&mut self, k: NodeKey, r: NodeRec) {
        self.nodes.insert(k, Some(r));
        self.dirty.insert(k);
    }

    /// ROOT, TRASH, or a node with a record.
    async fn exists(&mut self, t: &mut Box<dyn Txn>, fs: u32, tree: Id, n: Id) -> ApiResult<bool> {
        Ok(n == ROOT || n == TRASH || self.get_node(t, (fs, tree, n)).await?.is_some())
    }

    /// 409 `stale_op` if `n` (which has no record) was purged and its
    /// tombstone is still kept (fs.md §3.4): the operation refers to state
    /// the server no longer has, and applying it would resurrect an empty
    /// node. Otherwise `missing` (a 400).
    async fn missing_node(
        &mut self,
        t: &mut Box<dyn Txn>,
        fs: u32,
        tree: Id,
        n: Id,
        missing: &'static str,
    ) -> ApiError {
        match t.get(&keys::purged(fs, &tree, &n)).await {
            Ok(Some(_)) => stale_op("the node was purged; rebase"),
            Ok(None) => bad_request(missing),
            Err(e) => e.into(),
        }
    }

    /// Whether `anc` is `n` or one of its ancestors.
    async fn is_ancestor(
        &mut self,
        t: &mut Box<dyn Txn>,
        fs: u32,
        tree: Id,
        anc: Id,
        mut n: Id,
    ) -> ApiResult<bool> {
        // One read per ancestor of `n`: bounded by `crdt_max_depth`, which
        // also bounds how deep a move may place a node (fs.md §3.4).
        for _ in 0..=self.st.cfg.limits.crdt_max_depth {
            if n == anc {
                return Ok(true);
            }
            if n == ROOT || n == TRASH {
                return Ok(false);
            }
            match self
                .get_node(t, (fs, tree, n))
                .await?
                .and_then(|r| r.parent)
            {
                Some(p) => n = p,
                None => return Ok(false),
            }
        }
        Err(bad_request("the parent is deeper than crdt_max_depth"))
    }

    async fn header(&mut self, t: &mut Box<dyn Txn>, fs: u32, tree: Id) -> ApiResult<&mut Header> {
        use std::collections::btree_map::Entry;
        Ok(match self.trees.entry((fs, tree)) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => {
                let h = match t.get(&keys::tree_header(fs, &tree)).await? {
                    Some(v) => Header::decode(&v)?,
                    None => Header::default(),
                };
                e.insert(h)
            }
        })
    }

    async fn chain(
        &mut self,
        t: &mut Box<dyn Txn>,
        fs: u32,
        tree: Id,
        op_bytes: &[u8],
    ) -> ApiResult<()> {
        let device = self.device;
        let h = self.header(t, fs, tree).await?;
        h.ops += 1;
        h.chain = zfs::chain_next(&h.chain, op_bytes, &device);
        Ok(())
    }

    /// Kleppmann's do_op: returns the parent and timestamp the move replaced.
    async fn do_move(
        &mut self,
        t: &mut Box<dyn Txn>,
        fs: u32,
        tree: Id,
        ts: Ts,
        node: Id,
        parent: Id,
    ) -> ApiResult<Option<(Id, Ts)>> {
        let k = (fs, tree, node);
        let existing = self.get_node(t, k).await?;
        let old = existing
            .as_ref()
            .and_then(|r| r.parent.map(|p| (p, r.move_ts)));
        if node == parent || self.is_ancestor(t, fs, tree, node, parent).await? {
            return Ok(old);
        }
        let mut rec = match existing {
            Some(r) => r,
            None => {
                self.delta.entry(fs).or_default().1 += 1;
                NodeRec::default()
            }
        };
        rec.parent = Some(parent);
        rec.move_ts = ts;
        self.put_node(k, rec);
        Ok(old)
    }

    async fn undo(
        &mut self,
        t: &mut Box<dyn Txn>,
        fs: u32,
        tree: Id,
        e: &LogEntry,
    ) -> ApiResult<()> {
        let k = (fs, tree, e.node);
        // Undo never removes a record, so a missing one was purged (a
        // skipped move can name a node purged since): nothing to undo.
        let Some(mut rec) = self.get_node(t, k).await? else {
            return Ok(());
        };
        match e.old {
            Some((p, ts)) => {
                rec.parent = Some(p);
                rec.move_ts = ts;
            }
            None => {
                rec.parent = None;
                rec.move_ts = Ts::default();
            }
        }
        self.put_node(k, rec);
        Ok(())
    }

    fn check_clock(&self, hlc: u64) -> ApiResult<()> {
        check_clock(self.st, self.now_ms, hlc)
    }

    async fn apply_move(
        &mut self,
        t: &mut Box<dyn Txn>,
        fs: u32,
        tree: Id,
        node: Id,
        parent: Id,
        hlc: u64,
    ) -> ApiResult<()> {
        if node == ROOT || node == TRASH {
            return Err(bad_request("ROOT and TRASH cannot be moved"));
        }
        if node == parent {
            return Err(bad_request("a node cannot be its own parent"));
        }
        self.check_clock(hlc)?;
        if !self.exists(t, fs, tree, parent).await? {
            return Err(self
                .missing_node(t, fs, tree, parent, "unknown parent")
                .await);
        }
        if self.get_node(t, (fs, tree, node)).await?.is_none()
            && t.get(&keys::purged(fs, &tree, &node)).await?.is_some()
        {
            return Err(stale_op("the node was purged; rebase"));
        }
        let ts = Ts {
            hlc,
            dev: self.device,
        };
        let prefix = keys::move_log(fs, &tree);
        let pfx = prefix.clone().finish();
        let key = prefix.int(hlc as i64).bytes(&ts.dev).finish();
        if t.get(&key).await?.is_some() {
            return Err(bad_request("operation timestamp reused"));
        }
        let max = self.st.cfg.limits.crdt_max_redo as usize;
        let later = t
            .get_range(&key_after(&key), &keys::end_of(&pfx), max + 1, false)
            .await?;
        if later.len() > max {
            return Err(stale_op("too many later moves to undo; rebase"));
        }
        let mut redo = Vec::with_capacity(later.len());
        for (k, v) in later {
            let (elems, _) =
                unpack_prefix(&k[pfx.len()..], 2).map_err(|_| internal("bad move-log key"))?;
            let ts = match elems.as_slice() {
                [Elem::Int(h), Elem::Bytes(d)] if d.len() == 32 => Ts {
                    hlc: *h as u64,
                    dev: d[..].try_into().expect("32"),
                },
                _ => return Err(internal("bad move-log key")),
            };
            redo.push((k, ts, LogEntry::decode(&v)?));
        }
        for (_, _, e) in redo.iter().rev() {
            self.undo(t, fs, tree, e).await?;
        }
        let old = self.do_move(t, fs, tree, ts, node, parent).await?;
        t.set(&key, &LogEntry { node, parent, old }.encode());
        self.moved.insert((fs, tree));
        for (k, ts, e) in &redo {
            // A move of a purged node (not a creation) stays as logged.
            if e.old.is_some() && self.get_node(t, (fs, tree, e.node)).await?.is_none() {
                continue;
            }
            let old = self.do_move(t, fs, tree, *ts, e.node, e.parent).await?;
            let entry = LogEntry {
                node: e.node,
                parent: e.parent,
                old,
            };
            t.set(k, &entry.encode());
        }
        Ok(())
    }

    async fn apply_meta(
        &mut self,
        t: &mut Box<dyn Txn>,
        fs: u32,
        tree: Id,
        node: Id,
        hlc: u64,
        meta: &[u8],
    ) -> ApiResult<()> {
        let k = (fs, tree, node);
        let mut rec = match self.get_node(t, k).await? {
            Some(r) => r,
            None => return Err(self.missing_node(t, fs, tree, node, "unknown node").await),
        };
        let ts = Ts {
            hlc,
            dev: self.device,
        };
        if rec.meta.as_ref().is_none_or(|(mts, _)| ts > *mts) {
            let old = rec.meta.as_ref().map_or(0, |m| m.1.len()) as i64;
            self.delta.entry(fs).or_default().0 += meta.len() as i64 - old;
            rec.meta = Some((ts, meta.to_vec()));
            self.put_node(k, rec);
        }
        Ok(())
    }

    async fn apply_write(
        &mut self,
        t: &mut Box<dyn Txn>,
        k: NodeKey,
        replaces: &[ByteBuf],
        content: &Content,
        manifest: &[u8],
    ) -> ApiResult<()> {
        let (fs, tree, node) = k;
        let mut rec = match self.get_node(t, k).await? {
            Some(r) => r,
            None => return Err(self.missing_node(t, fs, tree, node, "unknown node").await),
        };
        let mut bytes = 0i64;
        for d in replaces {
            if d.len() != 12 {
                return Err(bad_request("dots are 12 bytes"));
            }
            let key = keys::versions(fs, &tree, &node)
                .vs(d[..].try_into().expect("12"))
                .finish();
            if let Some(v) = t.get(&key).await? {
                t.clear(&key);
                let (_, old, old_manifest) = decode_version(&v)?;
                release_content(t, fs, &old);
                bytes -= (old_manifest.len() + 16 * old.ids().len()) as i64;
                rec.versions = rec.versions.saturating_sub(1);
            }
        }
        match content {
            Content::Chunks(chunks) => {
                for c in chunks {
                    if !self.new_chunks.contains(&(fs, *c))
                        && t.get(&keys::chunk(fs, c)).await?.is_none()
                    {
                        return Err(bad_request("unknown chunk"));
                    }
                }
            }
            Content::Pages(pages) => {
                for p in pages {
                    if !self.new_pages.contains(&(fs, *p))
                        && t.get(&keys::page(fs, p)).await?.is_none()
                    {
                        return Err(bad_request("unknown page"));
                    }
                }
            }
        }
        let i = self.writes;
        self.writes = self
            .writes
            .checked_add(1)
            .ok_or_else(|| too_large("too many writes"))?;
        let (p, s) = keys::versions(fs, &tree, &node)
            .vs_incomplete(i)
            .finish_incomplete();
        t.set_versionstamped_key(&p, &s, &encode_version(&self.device, content, manifest));
        match content {
            Content::Chunks(chunks) => {
                for c in chunks {
                    t.atomic_add(&keys::chunk_refs(fs, c), 1);
                }
            }
            Content::Pages(pages) => {
                for p in pages {
                    t.atomic_add(&keys::page_refs(fs, p), 1);
                }
            }
        }
        bytes += (manifest.len() + 16 * content.ids().len()) as i64;
        self.delta.entry(fs).or_default().0 += bytes;
        rec.versions += 1;
        self.put_node(k, rec);
        self.touched.insert(k);
        Ok(())
    }

    /// Put the commit's chunks and pages under an upload session.
    pub fn set_session(&mut self, fs: u32, session: crate::upload::Session) {
        self.session = Some((fs, session));
    }

    /// Reference `id` from the commit's upload session, once.
    async fn reference(
        &mut self,
        t: &mut Box<dyn Txn>,
        fs: u32,
        kind: u8,
        id: &Id,
    ) -> ApiResult<()> {
        let Some((sfs, s)) = self.session else {
            return Ok(());
        };
        if sfs != fs || !self.referenced.insert((kind, *id)) {
            return Ok(());
        }
        if crate::upload::reference(t, fs, &s, kind, id).await? {
            self.delta.entry(fs).or_default().1 += 1;
        }
        Ok(())
    }

    /// Store an uploaded chunk (idempotent for identical bytes).
    pub async fn put_chunk(&mut self, t: &mut Box<dyn Txn>, c: &ChunkPut) -> ApiResult<()> {
        let id = id16(&c.id, "chunk id")?;
        let key = keys::chunk(c.fs, &id);
        match t.get(&key).await? {
            Some(v) if v == c.data => {}
            Some(_) => return Err(bad_request("chunk id already holds other data")),
            None => {
                t.set(&key, &c.data);
                self.delta.entry(c.fs).or_default().0 += c.data.len() as i64;
            }
        }
        // A (re-)upload starts the grace period (again).
        gc_candidate(t, c.fs, &id);
        self.new_chunks.insert((c.fs, id));
        self.reference(t, c.fs, crate::upload::KIND_CHUNK, &id)
            .await
    }

    /// Store an uploaded page (idempotent for identical bytes). Its first
    /// upload counts one reference to each chunk it lists (fs.md §4.1).
    pub async fn put_page(&mut self, t: &mut Box<dyn Txn>, p: &PagePut) -> ApiResult<()> {
        let id = id16(&p.id, "page id")?;
        // Form 1 or form 2 (formats.md §11.6, feature `fs_cdc`): either
        // way one reference per entry.
        let chunks = zfs::decode_any_page(&p.data)
            .map_err(|_| bad_request("malformed page"))?
            .ids;
        let key = keys::page(p.fs, &id);
        match t.get(&key).await? {
            Some(v) if v == p.data => {}
            Some(_) => return Err(bad_request("page id already holds another page")),
            None => {
                for c in &chunks {
                    if !self.new_chunks.contains(&(p.fs, *c))
                        && t.get(&keys::chunk(p.fs, c)).await?.is_none()
                    {
                        return Err(bad_request("unknown chunk in page"));
                    }
                }
                t.set(&key, &p.data);
                for c in &chunks {
                    t.atomic_add(&keys::chunk_refs(p.fs, c), 1);
                }
                self.delta.entry(p.fs).or_default().0 += p.data.len() as i64;
            }
        }
        page_gc_candidate(t, p.fs, &id);
        self.new_pages.insert((p.fs, id));
        self.reference(t, p.fs, crate::upload::KIND_PAGE, &id).await
    }

    /// Apply one operation and extend its tree's chain.
    pub async fn apply(&mut self, t: &mut Box<dyn Txn>, op: &CrdtOp) -> ApiResult<()> {
        match op {
            CrdtOp::Move {
                fs,
                tree,
                node,
                parent,
                hlc,
                meta,
            } => {
                let (tree, node, parent) = (
                    id16(tree, "tree")?,
                    id16(node, "node")?,
                    id16(parent, "parent")?,
                );
                self.apply_move(t, *fs, tree, node, parent, *hlc).await?;
                if let Some(m) = meta {
                    self.apply_meta(t, *fs, tree, node, *hlc, m).await?;
                }
                let b = zfs::move_bytes(
                    *fs,
                    &tree,
                    &node,
                    &parent,
                    *hlc,
                    meta.as_deref().unwrap_or(&[]),
                );
                self.chain(t, *fs, tree, &b).await
            }
            CrdtOp::Meta {
                fs,
                tree,
                node,
                hlc,
                meta,
            } => {
                let (tree, node) = (id16(tree, "tree")?, id16(node, "node")?);
                if node == ROOT || node == TRASH {
                    return Err(bad_request("ROOT and TRASH have no meta"));
                }
                self.check_clock(*hlc)?;
                self.apply_meta(t, *fs, tree, node, *hlc, meta).await?;
                let b = zfs::meta_bytes(*fs, &tree, &node, *hlc, meta);
                self.chain(t, *fs, tree, &b).await
            }
            CrdtOp::Write {
                fs,
                tree,
                node,
                replaces,
                chunks,
                pages,
                manifest,
            } => {
                let (tree, node) = (id16(tree, "tree")?, id16(node, "node")?);
                if node == ROOT || node == TRASH {
                    return Err(bad_request("ROOT and TRASH have no content"));
                }
                if !chunks.is_empty() && !pages.is_empty() {
                    return Err(bad_request("a write carries chunks or pages, not both"));
                }
                let content = if pages.is_empty() {
                    Content::Chunks(
                        chunks
                            .iter()
                            .map(|c| id16(c, "chunk id"))
                            .collect::<ApiResult<_>>()?,
                    )
                } else {
                    Content::Pages(
                        pages
                            .iter()
                            .map(|p| id16(p, "page id"))
                            .collect::<ApiResult<_>>()?,
                    )
                };
                self.apply_write(t, (*fs, tree, node), replaces, &content, manifest)
                    .await?;
                let dots: Vec<[u8; 12]> = replaces
                    .iter()
                    .map(|d| d[..].try_into().expect("checked"))
                    .collect();
                let b = match &content {
                    Content::Chunks(c) => zfs::write_bytes(*fs, &tree, &node, &dots, c, manifest),
                    Content::Pages(p) => {
                        zfs::write_paged_bytes(*fs, &tree, &node, &dots, p, manifest)
                    }
                };
                self.chain(t, *fs, tree, &b).await
            }
            _ => Err(internal("not a filesystem operation")),
        }
    }

    /// Write every changed node, its indexes and the tree headers.
    pub fn flush(&mut self, t: &mut Box<dyn Txn>) -> ApiResult<()> {
        for ((fs, tree), h) in &self.trees {
            t.set(&keys::tree_header(*fs, tree), &h.encode());
            t.set_versionstamped_value(&keys::tree_head(*fs, tree), &[], &[]);
        }
        // A move adds a move-log entry, and maybe a trash child: work for
        // the sweeper (a blind write, so concurrent commits don't conflict).
        for (fs, tree) in &self.moved {
            t.set(&keys::sweep_needed(*fs, tree), &[]);
        }
        let mut idx: u16 = 0;
        for k @ (fs, tree, node) in &self.dirty {
            let rec = self.nodes[k].clone().expect("dirty nodes exist");
            let orig = self.orig.get(k).cloned().flatten();
            if !self.touched.contains(k) && orig.as_ref().is_some_and(|o| o.body() == rec.body()) {
                continue; // undone and redone back to the same state
            }
            if let Some(o) = &orig {
                t.clear(&keys::changes(*fs, tree).vs(&o.changed).bytes(node).finish());
            }
            let old_parent = orig.as_ref().and_then(|o| o.parent);
            if old_parent != rec.parent {
                if let Some(p) = old_parent {
                    t.clear(&keys::children(*fs, tree, &p).bytes(node).finish());
                }
                if let Some(p) = rec.parent {
                    t.set(&keys::children(*fs, tree, &p).bytes(node).finish(), &[]);
                }
            }
            let mut suffix = idx.to_be_bytes().to_vec();
            suffix.extend_from_slice(&rec.body());
            t.set_versionstamped_value(&keys::node(*fs, tree, node), &[], &suffix);
            let (p, s) = keys::changes(*fs, tree)
                .vs_incomplete(idx)
                .bytes(node)
                .finish_incomplete();
            t.set_versionstamped_key(&p, &s, &[]);
            idx = idx
                .checked_add(1)
                .ok_or_else(|| too_large("a commit may change at most 65535 nodes"))?;
        }
        Ok(())
    }
}

// ------------------------------------------------------------------ reads

async fn read_txn(st: &Shared, rv: Option<u64>) -> ApiResult<Box<dyn Txn>> {
    Ok(st.view.begin(rv).await?)
}

async fn load_node(
    t: &mut Box<dyn Txn>,
    fs: u32,
    tree: &Id,
    node: &Id,
) -> ApiResult<Option<NodeRec>> {
    match t.snapshot_get(&keys::node(fs, tree, node)).await? {
        Some(v) => Ok(Some(NodeRec::decode(&v)?)),
        None => Ok(None),
    }
}

async fn load_header(t: &mut Box<dyn Txn>, fs: u32, tree: &Id) -> ApiResult<Header> {
    match t.snapshot_get(&keys::tree_header(fs, tree)).await? {
        Some(v) => Header::decode(&v),
        None => Ok(Header::default()),
    }
}

fn check_read(st: &Shared, caller: &Caller, fs: u32) -> ApiResult<()> {
    st.check_fs(fs)?;
    caller.require_fs(fs, R_READ)
}

fn limit_of(st: &Shared, limit: Option<u32>) -> usize {
    limit
        .unwrap_or(1000)
        .clamp(1, st.cfg.limits.max_range_items) as usize
}

/// `POST /v1/fs/tree/list`.
pub async fn tree_list(
    State(st): State<Shared>,
    caller: Caller,
    Cbor(req): Cbor<TreeList>,
) -> ApiResult<Cbor<Trees>> {
    check_read(&st, &caller, req.fs)?;
    let mut t = read_txn(&st, None).await?;
    let pfx = keys::trees(req.fs).finish();
    let got = t
        .snapshot_get_range(
            &pfx,
            &keys::end_of(&pfx),
            st.cfg.limits.max_range_items as usize,
            false,
        )
        .await?;
    let mut trees = Vec::new();
    for (k, v) in got {
        let (elems, _) = unpack_prefix(&k[pfx.len()..], 1).map_err(|_| internal("bad tree key"))?;
        if let [Elem::Bytes(tree)] = elems.as_slice() {
            trees.push(TreeEntry {
                tree: tree.clone(),
                ops: Header::decode(&v)?.ops,
            });
        }
    }
    Ok(Cbor(Trees { trees }))
}

/// `POST /v1/fs/tree/get`.
pub async fn tree_get(
    State(st): State<Shared>,
    caller: Caller,
    Cbor(req): Cbor<TreeGet>,
) -> ApiResult<Cbor<Nodes>> {
    check_read(&st, &caller, req.fs)?;
    if req.nodes.len() > 1000 {
        return Err(too_large("at most 1000 nodes"));
    }
    let tree = id16(&req.tree, "tree")?;
    let mut t = read_txn(&st, req.read_version).await?;
    let mut nodes = Vec::new();
    for n in &req.nodes {
        let n = id16(n, "node")?;
        if let Some(r) = load_node(&mut t, req.fs, &tree, &n).await? {
            nodes.push(r.state(&n));
        }
    }
    Ok(Cbor(Nodes {
        read_version: t.read_version(),
        nodes,
        more: false,
    }))
}

/// `POST /v1/fs/tree/children`.
pub async fn tree_children(
    State(st): State<Shared>,
    caller: Caller,
    Cbor(req): Cbor<TreeChildren>,
) -> ApiResult<Cbor<Nodes>> {
    check_read(&st, &caller, req.fs)?;
    let (tree, parent) = (id16(&req.tree, "tree")?, id16(&req.parent, "parent")?);
    let limit = limit_of(&st, req.limit);
    let mut t = read_txn(&st, req.read_version).await?;
    let prefix = keys::children(req.fs, &tree, &parent);
    let pfx = prefix.clone().finish();
    let begin = match &req.after {
        Some(a) => key_after(&prefix.bytes(&id16(a, "after")?).finish()),
        None => pfx.clone(),
    };
    let got = t
        .snapshot_get_range(&begin, &keys::end_of(&pfx), limit + 1, false)
        .await?;
    let mut more = got.len() > limit;
    let max_bytes = st.cfg.limits.max_range_bytes as usize;
    let mut bytes = 0usize;
    let mut nodes = Vec::new();
    for (k, _) in got.into_iter().take(limit) {
        if bytes >= max_bytes {
            more = true; // continue after the last node returned
            break;
        }
        let n = tail_id(&k, pfx.len())?;
        if let Some(r) = load_node(&mut t, req.fs, &tree, &n).await? {
            bytes += 12 + REC_FIXED + r.meta.as_ref().map_or(0, |m| m.1.len());
            nodes.push(r.state(&n));
        }
    }
    Ok(Cbor(Nodes {
        read_version: t.read_version(),
        nodes,
        more,
    }))
}

async fn read_changes(st: &Shared, req: &TreeChanges, tree: &Id) -> ApiResult<Changes> {
    let limit = limit_of(st, req.limit);
    let mut t = read_txn(st, None).await?;
    let prefix = keys::changes(req.fs, tree);
    let pfx = prefix.clone().finish();
    let mut header = None;
    let begin = match &req.after {
        Some(a) => {
            let a: [u8; 12] = a[..]
                .try_into()
                .map_err(|_| bad_request("after must be 12 bytes"))?;
            let h = header.insert(load_header(&mut t, req.fs, tree).await?);
            if a < h.resync_before {
                return Err(resync("the cursor is older than the kept tombstones"));
            }
            strinc(&prefix.vs(&a).finish()).ok_or_else(|| internal("bad cursor key"))?
        }
        None => pfx.clone(),
    };
    let got = t
        .snapshot_get_range(&begin, &keys::end_of(&pfx), limit + 1, false)
        .await?;
    let mut more = got.len() > limit;
    let max_bytes = st.cfg.limits.max_range_bytes as usize;
    let mut bytes = 0usize;
    let mut changes = Vec::new();
    for (k, v) in got.into_iter().take(limit) {
        if bytes >= max_bytes {
            more = true; // the cursor is the last change returned
            break;
        }
        let (elems, _) =
            unpack_prefix(&k[pfx.len()..], 2).map_err(|_| internal("bad change key"))?;
        let [Elem::Vs(o), Elem::Bytes(n)] = elems.as_slice() else {
            return Err(internal("bad change key"));
        };
        let node = id16(n, "node")?;
        let state = if v.first() == Some(&1) {
            None
        } else {
            match load_node(&mut t, req.fs, tree, &node).await? {
                Some(r) => {
                    bytes += 12 + REC_FIXED + r.meta.as_ref().map_or(0, |m| m.1.len());
                    Some(r.state(&node))
                }
                None => continue,
            }
        };
        changes.push(Change {
            offset: o.to_vec(),
            node: node.to_vec(),
            state,
        });
    }
    let cursor = changes
        .last()
        .map(|c| c.offset.clone())
        .or_else(|| req.after.clone());
    // The complete feed carries the header of the same read, so a replica
    // knows which `ops` its tree state stands for (api.md §12, fs.md §9.1).
    let (ops, chain) = if more {
        (None, None)
    } else {
        let h = match header {
            Some(h) => h,
            None => load_header(&mut t, req.fs, tree).await?,
        };
        (Some(h.ops), Some(h.chain.to_vec()))
    };
    Ok(Changes {
        changes,
        cursor,
        more,
        ops,
        chain,
    })
}

/// `POST /v1/fs/tree/changes` (long-polls with `wait_ms`).
pub async fn tree_changes(
    State(st): State<Shared>,
    caller: Caller,
    Cbor(req): Cbor<TreeChanges>,
) -> ApiResult<Cbor<Changes>> {
    check_read(&st, &caller, req.fs)?;
    let tree = id16(&req.tree, "tree")?;
    let wait = Duration::from_millis(req.wait_ms.unwrap_or(0).min(MAX_WAIT_MS).into());
    let deadline = Instant::now() + wait;
    let head = keys::tree_head(req.fs, &tree);
    loop {
        // Watch before reading, so no change is missed.
        let w = if wait.is_zero() {
            None
        } else {
            Some(st.store.watch(&head).await?)
        };
        let c = read_changes(&st, &req, &tree).await?;
        let now = Instant::now();
        if !c.changes.is_empty() || now >= deadline {
            return Ok(Cbor(c));
        }
        if let Some(w) = w {
            let _ = tokio::time::timeout(deadline - now, w).await;
        }
    }
}

/// `POST /v1/fs/tree/chain`.
pub async fn tree_chain(
    State(st): State<Shared>,
    caller: Caller,
    Cbor(req): Cbor<TreeRef>,
) -> ApiResult<Cbor<TreeChain>> {
    check_read(&st, &caller, req.fs)?;
    let tree = id16(&req.tree, "tree")?;
    let mut t = read_txn(&st, None).await?;
    let h = load_header(&mut t, req.fs, &tree).await?;
    Ok(Cbor(TreeChain {
        ops: h.ops,
        chain: h.chain.to_vec(),
    }))
}

/// `POST /v1/fs/file/get`.
pub async fn file_get(
    State(st): State<Shared>,
    caller: Caller,
    Cbor(req): Cbor<FileGet>,
) -> ApiResult<Cbor<Versions>> {
    let (tree, node) = (id16(&req.tree, "tree")?, id16(&req.node, "node")?);
    if caller.share.is_some() {
        st.check_fs(req.fs)?;
        crate::share::check_file(&caller, req.fs, &tree, &node)?;
    } else {
        check_read(&st, &caller, req.fs)?;
    }
    let mut t = read_txn(&st, req.read_version).await?;
    let pfx = keys::versions(req.fs, &tree, &node).finish();
    let l = &st.cfg.limits;
    let (got, capped) = crate::kv::read_capped(
        &mut t,
        &pfx,
        &keys::end_of(&pfx),
        l.max_range_items as usize + 1,
        false,
        l.max_range_bytes as usize,
        false,
    )
    .await?;
    if capped || got.len() > l.max_range_items as usize {
        return Err(too_large(
            "too many content versions; resolve some siblings",
        ));
    }
    let mut versions = Vec::new();
    for (k, v) in got {
        let (elems, _) =
            unpack_prefix(&k[pfx.len()..], 1).map_err(|_| internal("bad version key"))?;
        let [Elem::Vs(dot)] = elems.as_slice() else {
            return Err(internal("bad version key"));
        };
        let (device, content, manifest) = decode_version(&v)?;
        let ids = |v: &[Id]| v.iter().map(|c| ByteBuf::from(c.to_vec())).collect();
        let (chunks, pages) = match &content {
            Content::Chunks(c) => (ids(c), Vec::new()),
            Content::Pages(p) => (Vec::new(), ids(p)),
        };
        versions.push(FileVersion {
            dot: dot.to_vec(),
            device: device.to_vec(),
            chunks,
            pages,
            manifest,
        });
    }
    Ok(Cbor(Versions {
        read_version: t.read_version(),
        versions,
    }))
}

/// `POST /v1/fs/chunks/get`.
pub async fn chunks_get(
    State(st): State<Shared>,
    caller: Caller,
    Cbor(req): Cbor<ChunksGet>,
) -> ApiResult<Cbor<Chunks>> {
    if caller.share.is_some() {
        st.check_fs(req.fs)?;
    } else {
        check_read(&st, &caller, req.fs)?;
    }
    if req.ids.len() > 64 {
        return Err(too_large("at most 64 chunks per request"));
    }
    let ids = req
        .ids
        .iter()
        .map(|id| id16(id, "chunk id"))
        .collect::<ApiResult<Vec<_>>>()?;
    let mut t = read_txn(&st, None).await?;
    if caller.share.is_some() {
        crate::share::check_chunks(
            &mut t,
            &caller,
            req.fs,
            &ids,
            req.page.as_deref().map(|p| p.as_slice()),
        )
        .await?;
    }
    let mut chunks = Vec::new();
    for id in ids {
        chunks.push(ChunkData {
            id: id.to_vec(),
            data: t.snapshot_get(&keys::chunk(req.fs, &id)).await?,
        });
    }
    Ok(Cbor(Chunks { chunks }))
}

/// `POST /v1/fs/pages/get`.
pub async fn pages_get(
    State(st): State<Shared>,
    caller: Caller,
    Cbor(req): Cbor<PagesGet>,
) -> ApiResult<Cbor<Pages>> {
    if caller.share.is_some() {
        st.check_fs(req.fs)?;
    } else {
        check_read(&st, &caller, req.fs)?;
    }
    if req.ids.len() > 64 {
        return Err(too_large("at most 64 pages per request"));
    }
    let ids = req
        .ids
        .iter()
        .map(|id| id16(id, "page id"))
        .collect::<ApiResult<Vec<_>>>()?;
    let mut t = read_txn(&st, None).await?;
    if caller.share.is_some() {
        crate::share::check_pages(&mut t, &caller, req.fs, &ids).await?;
    }
    let mut pages = Vec::new();
    for id in ids {
        pages.push(PageData {
            id: id.to_vec(),
            data: t.snapshot_get(&keys::page(req.fs, &id)).await?,
        });
    }
    Ok(Cbor(Pages { pages }))
}

// ------------------------------------------------------------------ sweeper

/// One sweeper pass over every configured fs (spec/fs.md §6). Only the
/// trees in the sweep index are visited: those with moves, trash or
/// tombstones left.
pub async fn sweep(st: &Shared, now: Version) -> ApiResult<()> {
    let l = &st.cfg.limits;
    let now_ms = unix_ms();
    // Another node with a slower clock still accepts ops down to its own
    // `now − horizon`: keep `crdt_max_skew_ms` of margin.
    let cutoff_ms = now_ms.saturating_sub(l.crdt_horizon_secs * 1000 + l.crdt_max_skew_ms);
    let horizon_cvs = offset(
        &stamp_of(now.saturating_sub(l.crdt_horizon_secs * VERSIONS_PER_SEC)),
        0,
    );
    let grace_cvs = offset(
        &stamp_of(now.saturating_sub(l.chunk_grace_secs * VERSIONS_PER_SEC)),
        0,
    );
    for f in &st.cfg.fs {
        let fs = f.id;
        backfill_sweep_index(st, fs).await?;
        let ipfx = keys::sweep_index(fs).finish();
        let mut begin = ipfx.clone();
        loop {
            let page = {
                let mut t = st.store.begin(None).await?;
                t.snapshot_get_range(&begin, &keys::end_of(&ipfx), 1000, false)
                    .await?
            };
            for (k, _) in &page {
                let tree = tail_id(k, ipfx.len())?;
                trim_log(st, fs, &tree, cutoff_ms).await?;
                purge_tree(st, fs, &tree, cutoff_ms, PURGE).await?;
                drop_tombstones(st, fs, &tree, &horizon_cvs).await?;
                settle(st, fs, &tree).await?;
            }
            match page.last() {
                Some((k, _)) if page.len() == 1000 => begin = key_after(k),
                _ => break,
            }
        }
        // Pages first: collecting one releases its chunks, which then wait
        // a grace period of their own.
        for _ in 0..100 {
            if collect_pages(st, fs, &grace_cvs).await? == 0 {
                break;
            }
        }
        for _ in 0..100 {
            if collect_chunks(st, fs, &grace_cvs).await? == 0 {
                break;
            }
        }
    }
    Ok(())
}

/// List every existing tree of `fs` in the sweep index, once: data from
/// before the index has trees with work but no entries. A tree without work
/// leaves the index on its first sweep.
async fn backfill_sweep_index(st: &Shared, fs: u32) -> ApiResult<()> {
    let ready = keys::sweep_index_ready(fs);
    if st
        .store
        .begin(None)
        .await?
        .snapshot_get(&ready)
        .await?
        .is_some()
    {
        return Ok(());
    }
    let pfx = keys::trees(fs).finish();
    let mut begin = pfx.clone();
    loop {
        let (next, _) = txn_loop!(st.store, None, |t| {
            let page = t
                .snapshot_get_range(&begin, &keys::end_of(&pfx), 1000, false)
                .await?;
            for (k, _) in &page {
                t.set(&keys::sweep_needed(fs, &tail_id(k, pfx.len())?), &[]);
            }
            Ok(match page.last() {
                Some((k, _)) if page.len() == 1000 => Some(key_after(k)),
                _ => None,
            })
        })?;
        match next {
            Some(k) => begin = k,
            None => break,
        }
    }
    txn_loop!(st.store, None, |t| {
        t.set(&ready, &[]);
        Ok(())
    })?;
    tracing::info!(fs, "sweep index backfilled");
    Ok(())
}

/// Drop a tree from the sweep index once it has no move log, trash or
/// tombstones left. Reads the entry and the ranges with conflicts, so a
/// commit that adds work meanwhile keeps it listed.
async fn settle(st: &Shared, fs: u32, tree: &Id) -> ApiResult<()> {
    let entry = keys::sweep_needed(fs, tree);
    txn_loop!(st.store, None, |t| {
        if t.get(&entry).await?.is_none() {
            return Ok(());
        }
        for p in [
            keys::move_log(fs, tree).finish(),
            keys::children(fs, tree, &TRASH).finish(),
            keys::tombstones(fs, tree).finish(),
        ] {
            if !t
                .get_range(&p, &keys::end_of(&p), 1, false)
                .await?
                .is_empty()
            {
                return Ok(());
            }
        }
        t.clear(&entry);
        t.clear(&keys::trash_cursor(fs, tree));
        Ok(())
    })?;
    Ok(())
}

async fn trim_log(st: &Shared, fs: u32, tree: &Id, cutoff_ms: u64) -> ApiResult<()> {
    let b = keys::move_log(fs, tree).finish();
    let e = keys::move_log(fs, tree)
        .int(zfs::hlc(cutoff_ms, 0) as i64)
        .finish();
    txn_loop!(st.store, None, |t| {
        t.clear_range(&b, &e);
        Ok(())
    })?;
    Ok(())
}

pub(crate) fn add_quota(t: &mut Box<dyn Txn>, fs: u32, bytes: i64, nkeys: i64) {
    if bytes != 0 {
        t.atomic_add(&keys::quota(fs, "bytes"), bytes);
    }
    if nkeys != 0 {
        t.atomic_add(&keys::quota(fs, "keys"), nkeys);
    }
}

/// Trash-purge sizes. They are independent of each other: a node with more
/// children than one page is never purged in that round, nor are its
/// ancestors.
#[derive(Clone, Copy, Debug)]
struct PurgeSizes {
    /// `TRASH` children examined per round.
    tops: usize,
    /// Nodes purged per round (one transaction).
    batch: usize,
    /// Children read per node per round.
    page: usize,
    /// Before a partial purge, at most this many recent move-log entries
    /// are checked, and at most this many node records read for their
    /// ancestors. Past either, partial purges wait (the subtree counts as
    /// blocked).
    recent_entries: usize,
    recent_reads: usize,
}

const PURGE: PurgeSizes = PurgeSizes {
    tops: 100,
    batch: 500,
    page: 500,
    recent_entries: 5_000,
    recent_reads: 2_000,
};

/// Rounds per tree per sweeper pass.
const PURGE_ROUNDS: usize = 100;

/// What one purge round did.
#[derive(Debug)]
struct PurgeRound {
    /// Nodes purged.
    purged: usize,
    /// The round started at the first `TRASH` child.
    from_start: bool,
    /// The round reached the last `TRASH` child: the next starts over.
    wrapped: bool,
}

/// Purge a tree's old trash for one sweeper pass: rounds resume where the
/// previous one stopped (the `tq` cursor), so subtrees that can't be purged
/// yet don't hold up the ones after them. Stops after a whole cycle through
/// the trash that purged nothing.
async fn purge_tree(
    st: &Shared,
    fs: u32,
    tree: &Id,
    cutoff_ms: u64,
    z: PurgeSizes,
) -> ApiResult<()> {
    for _ in 0..PURGE_ROUNDS {
        let r = purge_trash(st, fs, tree, cutoff_ms, z).await?;
        if r.purged == 0 && r.from_start && r.wrapped {
            break;
        }
    }
    Ok(())
}

/// The id after `id` (the next round's start), if any.
fn id_after(id: &Id) -> Option<Id> {
    u128::from_be_bytes(*id)
        .checked_add(1)
        .map(u128::to_be_bytes)
}

/// How walking one `TRASH` child went.
enum Walk {
    /// A node of the subtree moved after the cutoff: none of it is purged.
    Blocked,
    /// The whole subtree is in the order.
    Purged,
    /// Only part of it is (possibly nothing): the rest needs more rounds.
    Partial,
}

/// One node on the purge walk.
struct Frame {
    id: Id,
    rec: NodeRec,
    parent: Option<usize>,
    /// Children read, and how many of them are in the order.
    read: usize,
    purged: usize,
    /// Every child was read.
    all_read: bool,
}

/// Walk the subtree of the `TRASH` child `top` in post-order and list at
/// most `room` nodes to purge (returned with the outcome), children before
/// parents. A node is listed
/// only when all of its children were read and listed, so a partial purge
/// never leaves an orphan, whatever the page and batch sizes.
async fn walk_top(
    t: &mut Box<dyn Txn>,
    fs: u32,
    tree: &Id,
    top: Id,
    cutoff_ms: u64,
    z: PurgeSizes,
    room: usize,
) -> ApiResult<(Walk, Vec<(Id, NodeRec)>)> {
    enum Step {
        Enter(Id, Option<usize>),
        Exit(usize),
    }
    let mut frames: Vec<Frame> = Vec::new();
    let mut stack = vec![Step::Enter(top, None)];
    let mut out = Vec::new();
    while let Some(step) = stack.pop() {
        match step {
            Step::Enter(n, parent) => {
                let Some(rec) = t
                    .get(&keys::node(fs, tree, &n))
                    .await?
                    .map(|v| NodeRec::decode(&v))
                    .transpose()?
                else {
                    // A children entry without a record: nothing to purge.
                    match parent {
                        Some(p) => frames[p].purged += 1,
                        None => return Ok((Walk::Purged, out)),
                    }
                    continue;
                };
                if hlc_ms(rec.move_ts.hlc) >= cutoff_ms {
                    // A late op may still need it.
                    return Ok((Walk::Blocked, Vec::new()));
                }
                let cpfx = keys::children(fs, tree, &n).finish();
                let kids = t
                    .get_range(&cpfx, &keys::end_of(&cpfx), z.page + 1, false)
                    .await?;
                let i = frames.len();
                frames.push(Frame {
                    id: n,
                    rec,
                    parent,
                    read: kids.len().min(z.page),
                    purged: 0,
                    all_read: kids.len() <= z.page,
                });
                stack.push(Step::Exit(i));
                for (ck, _) in kids.iter().take(z.page) {
                    stack.push(Step::Enter(tail_id(ck, cpfx.len())?, Some(i)));
                }
            }
            Step::Exit(i) => {
                let f = &frames[i];
                if !f.all_read || f.purged < f.read {
                    continue; // not a leaf yet: neither it nor its ancestors go
                }
                out.push((f.id, f.rec.clone()));
                match f.parent {
                    Some(p) => frames[p].purged += 1,
                    None => return Ok((Walk::Purged, out)),
                }
                if out.len() >= room {
                    break; // the ancestors still on the stack stay
                }
            }
        }
    }
    Ok((Walk::Partial, out))
}

/// The `TRASH` children whose subtree holds a node that moved at or after
/// the cutoff, found from the move log (which keeps every such move): each
/// named node whose current move is recent, walked up to its `TRASH` child.
/// `None` when there are too many to check within the caps. The log range is
/// read with a conflict, so a move committed meanwhile retries the round.
async fn recent_tops(
    t: &mut Box<dyn Txn>,
    fs: u32,
    tree: &Id,
    cutoff_ms: u64,
    max_depth: u32,
    z: PurgeSizes,
) -> ApiResult<Option<HashSet<Id>>> {
    let prefix = keys::move_log(fs, tree);
    let pfx = prefix.clone().finish();
    let begin = prefix.int(zfs::hlc(cutoff_ms, 0) as i64).finish();
    let got = t
        .get_range(&begin, &keys::end_of(&pfx), z.recent_entries + 1, false)
        .await?;
    if got.len() > z.recent_entries {
        return Ok(None);
    }
    let named: BTreeSet<Id> = got
        .iter()
        .map(|(_, v)| LogEntry::decode(v).map(|e| e.node))
        .collect::<ApiResult<_>>()?;
    // Node → the `TRASH` child at or above it (`None`: not in the trash).
    let mut top_of: HashMap<Id, Option<Id>> = HashMap::new();
    let mut tops = HashSet::new();
    let mut reads = 0usize;
    for x in named {
        reads += 1;
        if reads > z.recent_reads {
            return Ok(None);
        }
        let Some(rec) = t
            .get(&keys::node(fs, tree, &x))
            .await?
            .map(|v| NodeRec::decode(&v))
            .transpose()?
        else {
            continue; // purged since
        };
        if hlc_ms(rec.move_ts.hlc) < cutoff_ms {
            continue; // a skipped or superseded move: the node's own is old
        }
        let mut path = Vec::new();
        let (mut n, mut parent) = (x, rec.parent);
        let top = loop {
            if let Some(known) = top_of.get(&n) {
                break *known;
            }
            path.push(n);
            if path.len() > max_depth as usize + 2 {
                return Ok(None); // not a tree: don't guess
            }
            match parent {
                Some(p) if p == TRASH => break Some(n),
                Some(p) if p != ROOT => {
                    reads += 1;
                    if reads > z.recent_reads {
                        return Ok(None);
                    }
                    n = p;
                    parent = match t.get(&keys::node(fs, tree, &p)).await? {
                        Some(v) => NodeRec::decode(&v)?.parent,
                        None => break None, // an orphan: not in the trash
                    };
                }
                _ => break None,
            }
        };
        for p in path {
            top_of.insert(p, top);
        }
        tops.extend(top);
    }
    Ok(Some(tops))
}

/// One purge round (one transaction): examine up to `z.tops` `TRASH`
/// children from the tree's purge cursor on, purge up to `z.batch` nodes of
/// the subtrees whose every node moved before the cutoff, and move the
/// cursor past the subtrees examined.
async fn purge_trash(
    st: &Shared,
    fs: u32,
    tree: &Id,
    cutoff_ms: u64,
    z: PurgeSizes,
) -> ApiResult<PurgeRound> {
    let (round, _) = txn_loop!(st.store, None, |t| {
        let cursor = keys::trash_cursor(fs, tree);
        let start: Option<Id> = t
            .get(&cursor)
            .await?
            .and_then(|v| v.as_slice().try_into().ok());
        let tkey = keys::children(fs, tree, &TRASH);
        let tpfx = tkey.clone().finish();
        let begin = match &start {
            Some(s) => tkey.clone().bytes(s).finish(),
            None => tpfx.clone(),
        };
        let tops = t
            .get_range(&begin, &keys::end_of(&tpfx), z.tops, false)
            .await?;
        let mut doomed: Vec<(Id, NodeRec)> = Vec::new();
        // Where the next round starts; `None` is the beginning.
        let mut next = None;
        let mut all = true;
        // Subtrees with a recent node, read once per round when needed.
        let mut recent: Option<Option<HashSet<Id>>> = None;
        for (k, _) in &tops {
            let top = tail_id(k, tpfx.len())?;
            let room = z.batch - doomed.len();
            let (mut walk, order) = walk_top(&mut t, fs, tree, top, cutoff_ms, z, room).await?;
            let progress = !order.is_empty();
            if matches!(walk, Walk::Partial) && progress {
                // The walk didn't see the whole subtree: a recent node may
                // be in the part it didn't reach.
                if recent.is_none() {
                    let depth = st.cfg.limits.crdt_max_depth;
                    recent = Some(recent_tops(&mut t, fs, tree, cutoff_ms, depth, z).await?);
                }
                if recent
                    .as_ref()
                    .and_then(Option::as_ref)
                    .is_none_or(|r| r.contains(&top))
                {
                    walk = Walk::Blocked;
                }
            }
            match walk {
                Walk::Blocked => next = id_after(&top),
                // More of it can go next round: resume there.
                Walk::Partial if progress => {
                    doomed.extend(order);
                    next = Some(top);
                    all = false;
                    break;
                }
                // Purged, or stuck: move on.
                _ => {
                    doomed.extend(order);
                    next = id_after(&top);
                }
            }
            if doomed.len() >= z.batch {
                all = false;
                break;
            }
        }
        let wrapped = all && tops.len() < z.tops;
        if wrapped {
            next = None;
        }
        match next {
            Some(n) => t.set(&cursor, &n),
            None => t.clear(&cursor),
        }
        let (mut bytes, mut nkeys) = (0i64, 0i64);
        for (i, (n, rec)) in doomed.iter().enumerate() {
            let i = i as u16;
            t.clear(&keys::node(fs, tree, n));
            if let Some(p) = rec.parent {
                t.clear(&keys::children(fs, tree, &p).bytes(n).finish());
            }
            t.clear(&keys::changes(fs, tree).vs(&rec.changed).bytes(n).finish());
            let (p, s) = keys::changes(fs, tree)
                .vs_incomplete(i)
                .bytes(n)
                .finish_incomplete();
            t.set_versionstamped_key(&p, &s, &[1]);
            let (p, s) = keys::tombstones(fs, tree)
                .vs_incomplete(i)
                .bytes(n)
                .finish_incomplete();
            t.set_versionstamped_key(&p, &s, &[]);
            t.set_versionstamped_value(&keys::purged(fs, tree, n), &[], &i.to_be_bytes());
            let vpfx = keys::versions(fs, tree, n).finish();
            for (_, v) in t
                .get_range(&vpfx, &keys::end_of(&vpfx), 10_000, false)
                .await?
            {
                let (_, content, manifest) = decode_version(&v)?;
                release_content(&mut t, fs, &content);
                bytes -= (manifest.len() + 16 * content.ids().len()) as i64;
            }
            t.clear_range(&vpfx, &keys::end_of(&vpfx));
            bytes -= rec.meta.as_ref().map_or(0, |m| m.1.len()) as i64;
            nkeys -= 1;
        }
        if !doomed.is_empty() {
            add_quota(&mut t, fs, bytes, nkeys);
            // A purge record extends the op chain (formats.md §11.5), so
            // `(ops, chain)` names the node set. A normal read: a commit on
            // the tree conflicts with the round.
            let hk = keys::tree_header(fs, tree);
            let mut h = match t.get(&hk).await? {
                Some(v) => Header::decode(&v)?,
                None => Header::default(),
            };
            let ids: Vec<Id> = doomed.iter().map(|(n, _)| *n).collect();
            h.ops += 1;
            h.chain = zfs::chain_next(
                &h.chain,
                &zfs::purge_bytes(fs, tree, &ids),
                &zfs::PURGE_DEVICE,
            );
            t.set(&hk, &h.encode());
            t.set_versionstamped_value(&keys::tree_head(fs, tree), &[], &[]);
        }
        Ok(PurgeRound {
            purged: doomed.len(),
            from_start: start.is_none(),
            wrapped,
        })
    })?;
    Ok(round)
}

/// Drop tombstones older than the horizon; later cursors before them resync.
async fn drop_tombstones(st: &Shared, fs: u32, tree: &Id, before: &[u8; 12]) -> ApiResult<()> {
    let prefix = keys::tombstones(fs, tree);
    let pfx = prefix.clone().finish();
    let end = prefix.vs(before).finish();
    txn_loop!(st.store, None, |t| {
        let got = t.get_range(&pfx, &end, 1000, false).await?;
        let Some((last, _)) = got.last() else {
            return Ok(());
        };
        let mut newest = [0u8; 12];
        for (k, _) in &got {
            let (elems, _) =
                unpack_prefix(&k[pfx.len()..], 2).map_err(|_| internal("bad tombstone"))?;
            let [Elem::Vs(o), Elem::Bytes(n)] = elems.as_slice() else {
                return Err(internal("bad tombstone"));
            };
            t.clear(&keys::changes(fs, tree).vs(o).bytes(n).finish());
            t.clear(&keys::purged(fs, tree, n));
            newest = newest.max(*o);
        }
        t.clear_range(&pfx, &key_after(last));
        let hk = keys::tree_header(fs, tree);
        let mut h = match t.get(&hk).await? {
            Some(v) => Header::decode(&v)?,
            None => Header::default(),
        };
        h.resync_before = h.resync_before.max(newest);
        t.set(&hk, &h.encode());
        Ok(())
    })?;
    Ok(())
}

/// Delete unreferenced chunks whose candidacy is older than the grace
/// period; returns the candidates processed.
async fn collect_chunks(st: &Shared, fs: u32, before: &[u8; 12]) -> ApiResult<usize> {
    let prefix = keys::chunk_gc(fs);
    let pfx = prefix.clone().finish();
    let end = prefix.vs(before).finish();
    let (n, _) = txn_loop!(st.store, None, |t| {
        let got = t.get_range(&pfx, &end, 500, false).await?;
        let mut bytes = 0i64;
        for (k, _) in &got {
            t.clear(k);
            let (elems, _) =
                unpack_prefix(&k[pfx.len()..], 2).map_err(|_| internal("bad gc key"))?;
            let [Elem::Vs(cvs), Elem::Bytes(c)] = elems.as_slice() else {
                return Err(internal("bad gc key"));
            };
            // Only the chunk's newest candidate decides: an older one was
            // superseded by a re-upload or a later release, which restarted
            // the grace period. A chunk without a pointer predates it.
            let ptr = t.get(&keys::chunk_gc_ptr(fs, c)).await?;
            if ptr.is_some_and(|p| p[..] != cvs[..]) {
                continue;
            }
            let refs = t
                .get(&keys::chunk_refs(fs, c))
                .await?
                .map(|v| i64::from_le_bytes(v.try_into().unwrap_or_default()))
                .unwrap_or(0);
            if refs <= 0 {
                if let Some(v) = t.get(&keys::chunk(fs, c)).await? {
                    bytes -= v.len() as i64;
                    t.clear(&keys::chunk(fs, c));
                }
                t.clear(&keys::chunk_refs(fs, c));
                t.clear(&keys::chunk_gc_ptr(fs, c));
            }
        }
        add_quota(&mut t, fs, bytes, 0);
        Ok(got.len())
    })?;
    Ok(n)
}

/// Delete unreferenced pages whose candidacy is older than the grace
/// period, releasing their chunks; returns the candidates processed.
async fn collect_pages(st: &Shared, fs: u32, before: &[u8; 12]) -> ApiResult<usize> {
    let prefix = keys::page_gc(fs);
    let pfx = prefix.clone().finish();
    let end = prefix.vs(before).finish();
    let (n, _) = txn_loop!(st.store, None, |t| {
        let got = t.get_range(&pfx, &end, 100, false).await?;
        let mut bytes = 0i64;
        // A page releases up to ~5,600 chunks, three mutations each: stop
        // once a transaction has released this many.
        const RELEASE_BUDGET: usize = 20_000;
        let mut released = 0;
        let mut done = 0;
        for (k, _) in &got {
            if released >= RELEASE_BUDGET {
                break;
            }
            done += 1;
            t.clear(k);
            let (elems, _) =
                unpack_prefix(&k[pfx.len()..], 2).map_err(|_| internal("bad gc key"))?;
            let [Elem::Vs(cvs), Elem::Bytes(p)] = elems.as_slice() else {
                return Err(internal("bad gc key"));
            };
            // Only the page's newest candidate decides, as for chunks.
            let ptr = t.get(&keys::page_gc_ptr(fs, p)).await?;
            if ptr.is_some_and(|v| v[..] != cvs[..]) {
                continue;
            }
            let refs = t
                .get(&keys::page_refs(fs, p))
                .await?
                .map(|v| i64::from_le_bytes(v.try_into().unwrap_or_default()))
                .unwrap_or(0);
            if refs <= 0 {
                if let Some(v) = t.get(&keys::page(fs, p)).await? {
                    bytes -= v.len() as i64;
                    t.clear(&keys::page(fs, p));
                    let chunks = zfs::decode_any_page(&v)
                        .map_err(|_| internal("bad stored page"))?
                        .ids;
                    released += chunks.len();
                    for c in &chunks {
                        release_chunk(&mut t, fs, c);
                    }
                }
                t.clear(&keys::page_refs(fs, p));
                t.clear(&keys::page_gc_ptr(fs, p));
            }
        }
        add_quota(&mut t, fs, bytes, 0);
        Ok(done)
    })?;
    Ok(n)
}

/// Read every node of a tree (tests, tools): `(node, record)` in id order.
pub async fn all_nodes(store: &dyn Storage, fs: u32, tree: &Id) -> ApiResult<Vec<(Id, NodeRec)>> {
    let mut t = store.begin(None).await?;
    let pfx = zen_store::tuple::Key::new()
        .str("tn")
        .int(fs.into())
        .bytes(tree)
        .finish();
    let mut out = Vec::new();
    for (k, v) in t
        .snapshot_get_range(&pfx, &keys::end_of(&pfx), 1_000_000, false)
        .await?
    {
        let n = tail_id(&k, pfx.len())?;
        out.push((n, NodeRec::decode(&v)?));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acl::AclState;
    use crate::config::Config;
    use crate::state::AppState;
    use std::sync::Arc;
    use zen_store::embedded::{Embedded, Options};

    const FS: u32 = 1;
    const TREE: Id = [0x7E; 16];
    const HOUR_MS: u64 = 3_600_000;

    fn id(n: u8) -> Id {
        [n; 16]
    }

    fn state() -> (Shared, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let store =
            Arc::new(Embedded::open(dir.path().join("zen.redb"), Options::default()).unwrap());
        let cfg = Config::with_data_dir(dir.path().to_path_buf());
        let st = AppState::new(cfg, store, AclState::default(), None, [0; 32]);
        (Arc::new(st), dir)
    }

    /// Apply `(node, parent, unix_ms)` moves in one commit.
    async fn moves(st: &Shared, ops: &[(Id, Id, u64)]) {
        txn_loop!(st.store, None, |t| {
            let mut e = Engine::new(st, [7; 32]);
            for (i, (node, parent, ms)) in ops.iter().enumerate() {
                let op = CrdtOp::Move {
                    fs: FS,
                    tree: TREE.to_vec(),
                    node: node.to_vec(),
                    parent: parent.to_vec(),
                    hlc: zfs::hlc(*ms, i as u16),
                    meta: None,
                };
                e.apply(&mut t, &op).await?;
            }
            e.flush(&mut t)?;
            Ok(())
        })
        .unwrap();
    }

    async fn nodes(st: &Shared) -> BTreeMap<Id, NodeRec> {
        all_nodes(st.store.as_ref(), FS, &TREE)
            .await
            .unwrap()
            .into_iter()
            .collect()
    }

    /// No node's parent is missing (an orphan).
    async fn assert_no_orphans(st: &Shared) {
        let all = nodes(st).await;
        for (n, r) in &all {
            let p = r.parent.expect("has a parent");
            assert!(
                p == ROOT || p == TRASH || all.contains_key(&p),
                "{n:?} orphaned: parent {p:?} purged first"
            );
        }
    }

    /// Run rounds one by one until a full cycle purges nothing, checking
    /// for orphans after each.
    async fn purge_checked(st: &Shared, cutoff_ms: u64, z: PurgeSizes) -> usize {
        let mut purged = 0;
        for _ in 0..200 {
            let r = purge_trash(st, FS, &TREE, cutoff_ms, z).await.unwrap();
            assert_no_orphans(st).await;
            purged += r.purged;
            if r.purged == 0 && r.from_start && r.wrapped {
                return purged;
            }
        }
        panic!("purge did not settle");
    }

    /// A directory with more children than one page is purged only after
    /// all of them, whatever the page and batch sizes.
    #[tokio::test]
    async fn purge_is_safe_for_any_page_and_batch_size() {
        let old = unix_ms() - HOUR_MS;
        let cutoff = unix_ms() - 60_000;
        for z in [
            PurgeSizes {
                tops: 100,
                batch: 100,
                page: 2,
                ..PURGE
            },
            PurgeSizes {
                tops: 1,
                batch: 3,
                page: 2,
                ..PURGE
            },
            PurgeSizes {
                tops: 2,
                batch: 1,
                page: 5,
                ..PURGE
            },
        ] {
            let (st, _dir) = state();
            // D(1) → {E(2) → {30..35}, 20..24}; F(3) → {40}; all in trash.
            let mut ops = vec![(id(1), ROOT, old), (id(2), id(1), old)];
            ops.extend((20..25).map(|n| (id(n), id(1), old)));
            ops.extend((30..36).map(|n| (id(n), id(2), old)));
            ops.extend([(id(3), ROOT, old), (id(40), id(3), old)]);
            ops.extend([(id(1), TRASH, old + 1), (id(3), TRASH, old + 1)]);
            ops.push((id(9), ROOT, old)); // live
            moves(&st, &ops).await;
            let n = purge_checked(&st, cutoff, z).await;
            assert_eq!(n, 15, "{z:?}");
            let left: Vec<Id> = nodes(&st).await.into_keys().collect();
            assert_eq!(left, vec![id(9)], "{z:?}");
            let mut t = st.store.begin(None).await.unwrap();
            assert!(
                t.get(&keys::trash_cursor(FS, &TREE))
                    .await
                    .unwrap()
                    .is_none(),
                "cursor cleared at the end"
            );
        }
    }

    /// Subtrees with a recent move don't hold up the ones after them, and
    /// keep every node (the horizon rule).
    #[tokio::test]
    async fn purge_moves_past_recent_subtrees() {
        let old = unix_ms() - HOUR_MS;
        let recent = unix_ms();
        let cutoff = unix_ms() - 60_000;
        let (st, _dir) = state();
        let mut ops = Vec::new();
        for n in 1..=8 {
            ops.push((id(n), ROOT, old));
        }
        ops.push((id(50), id(5), old));
        ops.push((id(51), id(50), old));
        for n in 3..=8 {
            ops.push((id(n), TRASH, old + 1));
        }
        moves(&st, &ops).await;
        // The lowest ids were trashed recently; under 5 a node moved recently.
        moves(
            &st,
            &[
                (id(1), TRASH, recent),
                (id(2), TRASH, recent),
                (id(52), id(51), recent),
            ],
        )
        .await;
        let z = PurgeSizes {
            tops: 2,
            batch: 100,
            page: 100,
            ..PURGE
        };
        purge_tree(&st, FS, &TREE, cutoff, z).await.unwrap();
        let left: Vec<Id> = nodes(&st).await.into_keys().collect();
        assert_eq!(left, vec![id(1), id(2), id(5), id(50), id(51), id(52)]);
        assert_no_orphans(&st).await;
        // Once they are old too, the rest goes.
        purge_tree(&st, FS, &TREE, recent + 1, z).await.unwrap();
        assert!(nodes(&st).await.is_empty());
    }

    /// A subtree larger than one round, with a node deep inside that moved
    /// recently: nothing of it is purged, even where the walk stops before
    /// reaching that node, until the move is older than the cutoff.
    #[tokio::test]
    async fn partial_purge_waits_for_a_recent_node_anywhere_in_the_subtree() {
        let old = unix_ms() - HOUR_MS;
        let recent = unix_ms();
        let cutoff = unix_ms() - 60_000;
        let (st, _dir) = state();
        // D(1) → {E(2) → F(3), 100..130}. The walk visits the highest ids
        // first, so the leaves fill the round before it reaches E and F.
        let mut ops = vec![(id(1), ROOT, old), (id(2), id(1), old), (id(3), id(2), old)];
        ops.extend((100..130).map(|n| (id(n), id(1), old)));
        ops.push((id(1), TRASH, old + 1));
        ops.push((id(9), ROOT, old)); // live, with a recent move of its own
        moves(&st, &ops).await;
        moves(&st, &[(id(4), id(3), recent), (id(10), id(9), recent)]).await;
        let z = PurgeSizes {
            tops: 100,
            batch: 5,
            page: 100,
            ..PURGE
        };
        let all = nodes(&st).await.len();
        purge_tree(&st, FS, &TREE, cutoff, z).await.unwrap();
        assert_eq!(nodes(&st).await.len(), all, "nothing purged");
        // Once the move is older than the cutoff, the subtree goes, over
        // several rounds.
        purge_tree(&st, FS, &TREE, recent + 1, z).await.unwrap();
        let left: Vec<Id> = nodes(&st).await.into_keys().collect();
        assert_eq!(left, vec![id(9), id(10)]);
        assert_no_orphans(&st).await;
    }

    /// When the recent moves are too many to check, a partial purge waits;
    /// a subtree small enough for one round is still purged (its walk sees
    /// every node).
    #[tokio::test]
    async fn partial_purge_waits_when_recent_moves_exceed_the_caps() {
        let old = unix_ms() - HOUR_MS;
        let recent = unix_ms();
        let cutoff = unix_ms() - 60_000;
        let (st, _dir) = state();
        // Big D(1) → 100..110 and small S(2) → 120, both in the trash.
        let mut ops = vec![(id(1), ROOT, old), (id(2), ROOT, old)];
        ops.extend((100..110).map(|n| (id(n), id(1), old)));
        ops.push((id(120), id(2), old));
        ops.extend([(id(1), TRASH, old + 1), (id(2), TRASH, old + 1)]);
        ops.push((id(9), ROOT, old));
        moves(&st, &ops).await;
        // Recent moves outside the trash only.
        let live: Vec<_> = (10..14).map(|n| (id(n), id(9), recent)).collect();
        moves(&st, &live).await;
        let z = |entries, reads| PurgeSizes {
            tops: 100,
            batch: 5,
            page: 100,
            recent_entries: entries,
            recent_reads: reads,
        };
        for capped in [z(3, 100), z(100, 3)] {
            purge_tree(&st, FS, &TREE, cutoff, capped).await.unwrap();
            let left = nodes(&st).await;
            assert!(left.contains_key(&id(1)) && left.contains_key(&id(100)));
            assert!(!left.contains_key(&id(2)), "small subtree purged");
        }
        // Within the caps, nothing recent is under D: it goes.
        purge_tree(&st, FS, &TREE, cutoff, z(100, 100))
            .await
            .unwrap();
        let left: Vec<Id> = nodes(&st).await.into_keys().collect();
        assert_eq!(left, vec![id(9), id(10), id(11), id(12), id(13)]);
    }
}
