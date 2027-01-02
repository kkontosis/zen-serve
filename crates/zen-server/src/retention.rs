//! Log retention (api.md §7.3, keyspace.md §3.2): the layered rules, the
//! consumer groups' floor, trims by the sweeper and by admins.

use crate::acl::{R_APPEND, R_READ};
use crate::auth::Caller;
use crate::cbor::Cbor;
use crate::config::RetentionConfig;
use crate::consume::{StoredGroup, partition_of};
use crate::error::*;
use crate::ids::{Offset, check_topic, decode_entry, parse_offset};
use crate::keys;
use crate::state::Shared;
use crate::txn::txn_loop;
use axum::extract::State;
use std::collections::BTreeSet;
use zen_proto::{
    ByteBuf, Empty, Hold, HoldInfo, Mode, Retention, RetentionGet, RetentionPolicy, RetentionSet,
    Trim, Trimmed, ZERO_OFFSET, from_cbor, to_cbor,
};
use zen_store::tuple::{Elem, unpack_prefix};
use zen_store::{Txn, VERSIONS_PER_SEC, Version, key_after};

/// Events one trim transaction removes at most.
pub const BATCH: usize = 1000;
/// Topics one sweep pass looks at per fs.
const SWEEP_TOPICS: usize = 1024;
/// Retention holds a topic may have.
pub const MAX_HOLDS: usize = 16;

/// One dimension: the smallest limit set.
fn min_set(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// The rule the sweeper applies (api.md §7.3), each dimension on its own:
/// `min(forced, admin-topic-else-admin-fs-else-default, member)`.
pub fn effective(
    cfg: &RetentionConfig,
    admin_fs: Option<&RetentionPolicy>,
    admin_topic: Option<&RetentionPolicy>,
    member: Option<&RetentionPolicy>,
) -> RetentionPolicy {
    let dim = |forced: Option<u64>,
               default: Option<u64>,
               pick: &dyn Fn(&RetentionPolicy) -> Option<u64>| {
        let admin = admin_topic.and_then(pick).or(admin_fs.and_then(pick));
        let base = admin.or(default);
        min_set(min_set(forced, base), member.and_then(pick))
    };
    RetentionPolicy {
        max_age_secs: dim(cfg.max_age, cfg.default_max_age, &|p| p.max_age_secs),
        max_bytes: dim(cfg.max_bytes, cfg.default_max_bytes, &|p| p.max_bytes),
    }
}

fn policy_of(v: Option<Vec<u8>>) -> ApiResult<Option<RetentionPolicy>> {
    v.map(|v| from_cbor(&v).map_err(internal)).transpose()
}

fn nonempty(p: RetentionPolicy) -> Option<RetentionPolicy> {
    (p != RetentionPolicy::default()).then_some(p)
}

/// The stored rules of a topic: `(admin_fs, admin_topic, member)`.
async fn rules(
    t: &mut Box<dyn Txn>,
    fs: u32,
    topic: &[u8],
) -> ApiResult<(
    Option<RetentionPolicy>,
    Option<RetentionPolicy>,
    Option<RetentionPolicy>,
)> {
    Ok((
        policy_of(t.snapshot_get(&keys::retention_admin_fs(fs)).await?)?,
        policy_of(t.snapshot_get(&keys::retention_admin(fs, topic)).await?)?,
        policy_of(t.snapshot_get(&keys::retention_member(fs, topic)).await?)?,
    ))
}

fn counter(v: Option<Vec<u8>>) -> u64 {
    v.and_then(|v| v.try_into().ok())
        .map(i64::from_le_bytes)
        .unwrap_or(0)
        .max(0) as u64
}

async fn trimmed_to_of(t: &mut Box<dyn Txn>, fs: u32, topic: &[u8]) -> ApiResult<Option<Offset>> {
    Ok(t.snapshot_get(&keys::trimmed_to(fs, topic))
        .await?
        .and_then(|v| v.try_into().ok()))
}

/// 410 `retained` when a read after `after` would miss removed events.
pub async fn check_read(
    t: &mut Box<dyn Txn>,
    fs: u32,
    topic: &[u8],
    after: &Offset,
) -> ApiResult<()> {
    if *after == ZERO_OFFSET {
        return Ok(());
    }
    match trimmed_to_of(t, fs, topic).await? {
        Some(rf) if *after < rf => Err(retained(&rf)),
        _ => Ok(()),
    }
}

/// The topic's `trimmed_to`, for the consumer cursor (api.md §8.5).
pub async fn trimmed_to(t: &mut Box<dyn Txn>, fs: u32, topic: &[u8]) -> ApiResult<Option<Offset>> {
    trimmed_to_of(t, fs, topic).await
}

// ---- the floor

/// A consumer group on the topic that keeps a server cursor.
struct Holder {
    g: StoredGroup,
}

/// The groups on a topic, read conflict-tracked: a group created meanwhile
/// (which may backfill from the oldest event) makes the trim retry.
async fn holders(t: &mut Box<dyn Txn>, fs: u32, topic: &[u8]) -> ApiResult<Vec<Holder>> {
    let prefix = keys::topic_groups(fs, topic).finish();
    let mut out = Vec::new();
    for (k, _) in t
        .get_range(&prefix, &keys::end_of(&prefix), 10_000, false)
        .await?
    {
        let (elems, _) =
            unpack_prefix(&k[prefix.len()..], 1).map_err(|_| internal("bad ct key"))?;
        let Some(Elem::Bytes(name)) = elems.into_iter().next() else {
            continue;
        };
        let Some(v) = t.get(&keys::group(fs, &name)).await? else {
            continue;
        };
        let g: StoredGroup = from_cbor(&v).map_err(internal)?;
        if g.def.mode != Mode::Broadcast {
            out.push(Holder { g });
        }
    }
    Ok(out)
}

fn start_of(g: &StoredGroup) -> Offset {
    g.start.as_slice().try_into().unwrap_or(ZERO_OFFSET)
}

/// A partition's committed cursor, read without conflict: cursors only move
/// forward, so an older value only holds more back.
async fn part_cursor(t: &mut Box<dyn Txn>, fs: u32, g: &StoredGroup, p: u32) -> ApiResult<Offset> {
    Ok(
        match t.snapshot_get(&keys::cursor(fs, &g.def.group, p)).await? {
            Some(v) => parse_offset(Some(&v))?,
            None => start_of(g),
        },
    )
}

/// The first key of `[b, e)`, by snapshot read.
async fn first(t: &mut Box<dyn Txn>, b: &[u8], e: &[u8]) -> ApiResult<Option<Vec<u8>>> {
    Ok(t.snapshot_get_range(b, e, 1, false)
        .await?
        .pop()
        .map(|(k, _)| k))
}

fn tail(k: &[u8]) -> Offset {
    k[k.len() - 12..].try_into().expect("12 bytes")
}

/// The oldest event below `limit` that `g` hasn't delivered and committed.
async fn needs(
    t: &mut Box<dyn Txn>,
    fs: u32,
    g: &StoredGroup,
    limit: &Offset,
) -> ApiResult<Option<Offset>> {
    let topic = &g.def.topic;
    let below = |o: Offset| (o < *limit).then_some(o);
    match g.def.mode {
        Mode::Broadcast => Ok(None),
        Mode::Sequential => {
            let c = part_cursor(t, fs, g, 0).await?;
            let (b, e) = keys::after_offset(keys::log_prefix(fs, topic), &c);
            Ok(first(t, &b, &e).await?.map(|k| tail(&k)).and_then(below))
        }
        Mode::SingleKey => {
            let c = part_cursor(t, fs, g, 0).await?;
            let key = g.def.key_token.clone().unwrap_or_default();
            let (b, e) = keys::after_offset(keys::lk_prefix(fs, topic, &key), &c);
            Ok(first(t, &b, &e).await?.map(|k| tail(&k)).and_then(below))
        }
        Mode::PerKey => {
            let prefix = keys::ready_prefix(fs, &g.def.group).finish();
            let Some(k) = first(t, &prefix, &keys::end_of(&prefix)).await? else {
                return Ok(None);
            };
            let (elems, _) =
                unpack_prefix(&k[prefix.len()..], 1).map_err(|_| internal("bad ready key"))?;
            Ok(match elems.first() {
                Some(Elem::Vs(o)) => below(*o),
                _ => None,
            })
        }
        Mode::Partitioned => {
            let n = g.def.partitions.unwrap_or(1);
            let mut cursors = Vec::with_capacity(n as usize);
            for p in 0..n {
                cursors.push(part_cursor(t, fs, g, p).await?);
            }
            let ix = g
                .indexed_from
                .as_ref()
                .and_then(|o| o.as_slice().try_into().ok());
            let mut best: Option<Offset> = None;
            // Events up to `indexed_from` are in no partition index: scan
            // them once for the first one its partition still needs.
            let scan_to = ix.map_or(*limit, |ix: Offset| ix.min(*limit));
            let mut from = *cursors.iter().min().expect("at least one partition");
            'scan: while from < scan_to {
                let (b, e) = keys::after_offset(keys::log_prefix(fs, topic), &from);
                let got = t.snapshot_get_range(&b, &e, 256, false).await?;
                let done = got.len() < 256;
                for (k, v) in got {
                    let o = tail(&k);
                    if o > scan_to {
                        break 'scan;
                    }
                    let (key, _) = decode_entry(&v);
                    if cursors[partition_of(key.as_deref(), n) as usize] < o {
                        best = below(o);
                        break 'scan;
                    }
                    from = o;
                }
                if done {
                    break;
                }
            }
            if ix.is_some() {
                for (p, c) in cursors.iter().enumerate() {
                    let (b, e) =
                        keys::after_offset(keys::partition_index(fs, &g.def.group, p as u32), c);
                    if let Some(o) = first(t, &b, &e).await?.map(|k| tail(&k)).and_then(below) {
                        best = Some(best.map_or(o, |b| b.min(o)));
                    }
                }
            }
            Ok(best)
        }
    }
}

// ---- holds

/// A hold's shape: a 16-byte name, a 12-byte offset when given.
pub fn check_hold(h: &Hold) -> ApiResult<()> {
    if h.name.len() != 16 {
        return Err(bad_request("a hold's name is 16 bytes"));
    }
    if let Some(o) = &h.offset {
        parse_offset(Some(o))?;
    }
    Ok(())
}

/// A topic's holds, read conflict-tracked: a hold set while a trim runs
/// either comes first, and holds, or conflicts.
async fn holds(t: &mut Box<dyn Txn>, fs: u32, topic: &[u8]) -> ApiResult<Vec<(Vec<u8>, Offset)>> {
    let prefix = keys::hold_prefix(fs, topic).finish();
    let mut out = Vec::new();
    for (k, v) in t
        .get_range(&prefix, &keys::end_of(&prefix), MAX_HOLDS + 1, false)
        .await?
    {
        let (elems, _) =
            unpack_prefix(&k[prefix.len()..], 1).map_err(|_| internal("bad rh key"))?;
        let Some(Elem::Bytes(name)) = elems.into_iter().next() else {
            continue;
        };
        out.push((name, parse_offset(Some(&v))?));
    }
    Ok(out)
}

/// A commit's hold (api.md §6): raise it (never lower it), or release it.
pub async fn apply_hold(t: &mut Box<dyn Txn>, h: &Hold) -> ApiResult<()> {
    let key = keys::hold(h.fs, &h.topic, &h.name);
    let Some(o) = &h.offset else {
        t.clear(&key);
        return Ok(());
    };
    let o = parse_offset(Some(o))?;
    match t.get(&key).await? {
        Some(v) if parse_offset(Some(&v))? >= o => {}
        Some(_) => t.set(&key, &o),
        None => {
            if holds(t, h.fs, &h.topic).await?.len() >= MAX_HOLDS {
                return Err(quota("too many retention holds on this topic"));
            }
            t.set(&key, &o);
        }
    }
    Ok(())
}

// ---- trims

/// The bytes an event counts for (`tb`, `q`): its envelope plus the topic.
fn counted(entry: &[u8], topic: &[u8]) -> i64 {
    let (_, envelope) = decode_entry(entry);
    (envelope.len() + topic.len()) as i64
}

/// What removes an event: an explicit `before`, or the rule.
#[derive(Clone, Copy)]
pub enum Want {
    /// Every event below this offset.
    Before(Offset),
    /// What the rule removes: older than `age_below` (a version), or while
    /// the topic is over `max_bytes`.
    Rule {
        /// Events of versions below this are too old.
        age_below: Option<Version>,
        /// The byte cap.
        max_bytes: Option<u64>,
    },
}

impl Want {
    fn from_rule(p: &RetentionPolicy, now: Version) -> Self {
        Want::Rule {
            age_below: p
                .max_age_secs
                .map(|a| now.saturating_sub(a.saturating_mul(VERSIONS_PER_SEC))),
            max_bytes: p.max_bytes,
        }
    }

    fn wants(&self, o: &Offset, remaining: u64) -> bool {
        match self {
            Want::Before(b) => o < b,
            Want::Rule {
                age_below,
                max_bytes,
            } => {
                let v = u64::from_be_bytes(o[..8].try_into().expect("8"));
                age_below.is_some_and(|a| v < a) || max_bytes.is_some_and(|m| remaining > m)
            }
        }
    }
}

/// What one batch did.
pub struct Batch {
    /// Events removed.
    pub removed: u64,
    /// More to remove: run another batch.
    pub more: bool,
    /// Groups whose undelivered events were removed (forced only).
    pub passed: Vec<Vec<u8>>,
    /// Holds whose events were removed (forced only).
    pub passed_holds: Vec<Vec<u8>>,
}

/// One trim transaction of at most `BATCH` events, oldest first.
pub async fn batch(
    t: &mut Box<dyn Txn>,
    fs: u32,
    topic: &[u8],
    want: Want,
    force: bool,
) -> ApiResult<Batch> {
    let mut remaining = counter(t.snapshot_get(&keys::topic_bytes(fs, topic)).await?);
    let prefix = keys::log_prefix(fs, topic).finish();
    let end = match want {
        Want::Before(b) => keys::log_prefix(fs, topic).vs(&b).finish(),
        Want::Rule { .. } => keys::end_of(&prefix),
    };
    // Conflict-tracked: nodes trimming at once remove each event once.
    let got = t.get_range(&prefix, &end, BATCH, false).await?;
    let mut take = Vec::new();
    for (k, v) in got {
        let o = tail(&k);
        if !want.wants(&o, remaining) {
            break;
        }
        remaining = remaining.saturating_sub(counted(&v, topic) as u64);
        take.push((o, v));
    }
    let Some((last, _)) = take.last() else {
        return Ok(Batch {
            removed: 0,
            more: false,
            passed: Vec::new(),
            passed_holds: Vec::new(),
        });
    };
    let limit = increment(last);
    let holders = holders(t, fs, topic).await?;
    let mut floor: Option<Offset> = None;
    let mut passed = Vec::new();
    for h in &holders {
        if let Some(o) = needs(t, fs, &h.g, &limit).await? {
            floor = Some(floor.map_or(o, |f| f.min(o)));
            passed.push(h.g.def.group.to_vec());
        }
    }
    let mut passed_holds = Vec::new();
    for (name, at) in holds(t, fs, topic).await? {
        let (b, e) = keys::after_offset(keys::log_prefix(fs, topic), &at);
        if let Some(o) = first(t, &b, &e)
            .await?
            .map(|k| tail(&k))
            .filter(|o| *o < limit)
        {
            floor = Some(floor.map_or(o, |f| f.min(o)));
            passed_holds.push(name);
        }
    }
    if let (false, Some(f)) = (force, floor) {
        take.retain(|(o, _)| *o < f);
    }
    if !force {
        passed.clear();
        passed_holds.clear();
    }
    let partitioned: Vec<(Vec<u8>, u32)> = holders
        .iter()
        .filter(|h| h.g.def.mode == Mode::Partitioned)
        .map(|h| (h.g.def.group.to_vec(), h.g.def.partitions.unwrap_or(1)))
        .collect();
    let mut bytes = 0i64;
    for (o, v) in &take {
        let (key, _) = decode_entry(v);
        t.clear(&keys::log_prefix(fs, topic).vs(o).finish());
        if let Some(k) = &key {
            t.clear(&keys::lk_prefix(fs, topic, k).vs(o).finish());
        }
        t.clear(&keys::gl_prefix(fs).vs(o).finish());
        for (g, n) in &partitioned {
            let p = partition_of(key.as_deref(), *n);
            t.clear(&keys::partition_index(fs, g, p).vs(o).finish());
        }
        bytes += counted(v, topic);
    }
    let Some((newest, _)) = take.last() else {
        return Ok(Batch {
            removed: 0,
            more: false,
            passed,
            passed_holds,
        });
    };
    let newest = *newest;
    let removed = take.len();
    if force {
        for h in holders.iter().filter(|h| h.g.def.mode == Mode::PerKey) {
            relocate(t, fs, &h.g, &newest).await?;
        }
    }
    t.atomic_add(&keys::topic_bytes(fs, topic), -bytes);
    t.atomic_add(&keys::quota(fs, "bytes"), -bytes);
    if trimmed_to_of(t, fs, topic)
        .await?
        .is_none_or(|rf| rf < newest)
    {
        t.set(&keys::trimmed_to(fs, topic), &newest);
    }
    Ok(Batch {
        removed: removed as u64,
        // A full batch: there may be more. The floor or the rule stopped a
        // shorter one.
        more: removed == BATCH,
        passed,
        passed_holds,
    })
}

/// The offset right after `o` (the smallest greater one).
fn increment(o: &Offset) -> Offset {
    let mut n = *o;
    for b in n.iter_mut().rev() {
        let (v, carry) = b.overflowing_add(1);
        *b = v;
        if !carry {
            break;
        }
    }
    n
}

/// A forced trim removed events a `per_key` group's ready list points at:
/// move each such key to its next kept event, dropping its claim.
async fn relocate(
    t: &mut Box<dyn Txn>,
    fs: u32,
    g: &StoredGroup,
    newest: &Offset,
) -> ApiResult<()> {
    let group = &g.def.group;
    let prefix = keys::ready_prefix(fs, group).finish();
    let end = keys::ready_prefix(fs, group)
        .vs(&increment(newest))
        .finish();
    for (k, _) in t.get_range(&prefix, &end, 10_000, false).await? {
        let (elems, _) =
            unpack_prefix(&k[prefix.len()..], 2).map_err(|_| internal("bad ready key"))?;
        let Some(Elem::Bytes(key)) = elems.get(1).cloned() else {
            continue;
        };
        t.clear(&k);
        let (b, e) = keys::after_offset(keys::lk_prefix(fs, &g.def.topic, &key), newest);
        let ptr = keys::ready_ptr(fs, group, &key);
        match t.get_range(&b, &e, 1, false).await?.pop() {
            Some((lk, _)) => {
                let next = tail(&lk);
                t.set(
                    &keys::ready_prefix(fs, group).vs(&next).bytes(&key).finish(),
                    &[],
                );
                t.set(&ptr, &next);
            }
            None => t.clear(&ptr),
        }
        t.clear(&keys::claim(fs, group, &key));
        t.clear(&keys::attempts(fs, group, &keys::Sub::Key(key.clone())));
    }
    Ok(())
}

/// What a trim did: events removed, and (forced) the groups and holds it passed.
pub struct TrimResult {
    /// Events removed.
    pub removed: u64,
    /// Groups passed.
    pub passed: Vec<Vec<u8>>,
    /// Holds passed.
    pub passed_holds: Vec<Vec<u8>>,
}

/// Trim a topic until `want` is met or the floor stops it.
pub async fn trim_topic(
    st: &Shared,
    fs: u32,
    topic: &[u8],
    want: Want,
    force: bool,
) -> ApiResult<TrimResult> {
    let mut removed = 0;
    let mut passed = BTreeSet::new();
    let mut passed_holds = BTreeSet::new();
    loop {
        let (b, _) = txn_loop!(st.store, None, idempotent, |t| {
            batch(&mut t, fs, topic, want, force).await
        })?;
        removed += b.removed;
        passed.extend(b.passed);
        passed_holds.extend(b.passed_holds);
        if !b.more || b.removed == 0 {
            break;
        }
    }
    Ok(TrimResult {
        removed,
        passed: passed.into_iter().collect(),
        passed_holds: passed_holds.into_iter().collect(),
    })
}

// ---- the sweeper

/// One sweep pass: per fs, up to `SWEEP_TOPICS` topics from where the last
/// pass stopped, each trimmed by its rule down to its floor.
pub async fn sweep(st: &Shared, now: Version) -> ApiResult<u64> {
    let mut removed = 0;
    for f in &st.cfg.fs {
        let fs = f.id;
        let prefix = keys::topic_bytes_prefix(fs).finish();
        let from = st
            .retention_pos
            .lock()
            .expect("retention_pos")
            .get(&fs)
            .cloned();
        let begin = from.map_or_else(|| prefix.clone(), |k| key_after(&k));
        let mut t = st.store.begin(None).await?;
        let got = t
            .snapshot_get_range(&begin, &keys::end_of(&prefix), SWEEP_TOPICS, false)
            .await?;
        let admin_fs = policy_of(t.snapshot_get(&keys::retention_admin_fs(fs)).await?)?;
        let mut work = Vec::new();
        for (k, v) in &got {
            let (elems, _) =
                unpack_prefix(&k[prefix.len()..], 1).map_err(|_| internal("bad tb key"))?;
            let Some(Elem::Bytes(topic)) = elems.into_iter().next() else {
                continue;
            };
            let admin = policy_of(t.snapshot_get(&keys::retention_admin(fs, &topic)).await?)?;
            let member = policy_of(t.snapshot_get(&keys::retention_member(fs, &topic)).await?)?;
            let p = effective(
                &st.cfg.retention,
                admin_fs.as_ref(),
                admin.as_ref(),
                member.as_ref(),
            );
            let over = p.max_bytes.is_some_and(|m| counter(Some(v.clone())) > m);
            let old = match p.max_age_secs {
                Some(_) => {
                    let lp = keys::log_prefix(fs, &topic).finish();
                    match first(&mut t, &lp, &keys::end_of(&lp)).await? {
                        Some(k) => Want::from_rule(&p, now).wants(&tail(&k), 0),
                        None => false,
                    }
                }
                None => false,
            };
            if over || old {
                work.push((topic, p));
            }
        }
        drop(t);
        {
            let mut pos = st.retention_pos.lock().expect("retention_pos");
            match got.last() {
                Some((k, _)) if got.len() == SWEEP_TOPICS => {
                    pos.insert(fs, k.clone());
                }
                _ => {
                    pos.remove(&fs);
                }
            }
        }
        for (topic, p) in work {
            removed += trim_topic(st, fs, &topic, Want::from_rule(&p, now), false)
                .await?
                .removed;
        }
    }
    Ok(removed)
}

// ---- endpoints

fn check_policy(p: &RetentionPolicy) -> ApiResult<()> {
    if p.max_age_secs == Some(0) || p.max_bytes == Some(0) {
        return Err(bad_request(
            "a limit of 0 is refused: leave it out for none, or trim",
        ));
    }
    Ok(())
}

/// `POST /v1/log/retention/set`.
pub async fn set(
    State(st): State<Shared>,
    caller: Caller,
    Cbor(req): Cbor<RetentionSet>,
) -> ApiResult<Cbor<Empty>> {
    st.check_fs(req.fs)?;
    let p = RetentionPolicy {
        max_age_secs: req.max_age_secs,
        max_bytes: req.max_bytes,
    };
    check_policy(&p)?;
    let key = match (&req.topic, req.admin) {
        (Some(topic), false) => {
            check_topic(topic)?;
            caller.require_topic(req.fs, topic, R_APPEND)?;
            keys::retention_member(req.fs, topic)
        }
        (None, false) => return Err(bad_request("a member rule needs a topic")),
        (Some(topic), true) => {
            check_topic(topic)?;
            caller.require_admin()?;
            keys::retention_admin(req.fs, topic)
        }
        (None, true) => {
            caller.require_admin()?;
            keys::retention_admin_fs(req.fs)
        }
    };
    let value = nonempty(p).map(|p| to_cbor(&p));
    txn_loop!(st.store, None, idempotent, |t| {
        match &value {
            Some(v) => t.set(&key, v),
            None => t.clear(&key),
        }
        Ok(())
    })?;
    Ok(Cbor(Empty {}))
}

/// `POST /v1/log/retention/get`.
pub async fn get(
    State(st): State<Shared>,
    caller: Caller,
    Cbor(req): Cbor<RetentionGet>,
) -> ApiResult<Cbor<Retention>> {
    st.check_fs(req.fs)?;
    check_topic(&req.topic)?;
    caller.require_topic(req.fs, &req.topic, R_READ)?;
    let mut t = st.store.begin(None).await?;
    let (admin_fs, admin_topic, member) = rules(&mut t, req.fs, &req.topic).await?;
    let cfg = &st.cfg.retention;
    Ok(Cbor(Retention {
        effective: effective(
            cfg,
            admin_fs.as_ref(),
            admin_topic.as_ref(),
            member.as_ref(),
        ),
        forced: nonempty(RetentionPolicy {
            max_age_secs: cfg.max_age,
            max_bytes: cfg.max_bytes,
        }),
        default: nonempty(RetentionPolicy {
            max_age_secs: cfg.default_max_age,
            max_bytes: cfg.default_max_bytes,
        }),
        admin_fs,
        admin_topic,
        member,
        bytes: counter(
            t.snapshot_get(&keys::topic_bytes(req.fs, &req.topic))
                .await?,
        ),
        trimmed_to: trimmed_to_of(&mut t, req.fs, &req.topic)
            .await?
            .map(|o| o.to_vec()),
        holds: holds(&mut t, req.fs, &req.topic)
            .await?
            .into_iter()
            .map(|(name, offset)| HoldInfo {
                name,
                offset: offset.to_vec(),
            })
            .collect(),
    }))
}

/// `POST /v1/log/trim`.
pub async fn trim(
    State(st): State<Shared>,
    caller: Caller,
    Cbor(req): Cbor<Trim>,
) -> ApiResult<Cbor<Trimmed>> {
    st.check_fs(req.fs)?;
    check_topic(&req.topic)?;
    caller.require_admin()?;
    let want = match &req.before {
        Some(b) => Want::Before(parse_offset(Some(b))?),
        None => {
            let mut t = st.store.begin(None).await?;
            let (admin_fs, admin_topic, member) = rules(&mut t, req.fs, &req.topic).await?;
            let p = effective(
                &st.cfg.retention,
                admin_fs.as_ref(),
                admin_topic.as_ref(),
                member.as_ref(),
            );
            Want::from_rule(&p, st.store.now_version().await?)
        }
    };
    let done = trim_topic(&st, req.fs, &req.topic, want, req.force).await?;
    let mut t = st.store.begin(None).await?;
    Ok(Cbor(Trimmed {
        trimmed: done.removed,
        trimmed_to: trimmed_to_of(&mut t, req.fs, &req.topic)
            .await?
            .map(|o| o.to_vec()),
        passed: done.passed.into_iter().map(ByteBuf::from).collect(),
        passed_holds: done.passed_holds.into_iter().map(ByteBuf::from).collect(),
    }))
}
