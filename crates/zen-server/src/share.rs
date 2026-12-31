//! Sign-in method 7, share links (spec/auth.md §15, api.md §17): a bearer
//! token T derived from a link's secret, reading one share's content only.
//!
//! * The credential (`cred`, method 7) names the share's fs, its part
//!   count, a live link's nodes, and the share's own upload session.
//! * The session holds the share's pins (`ur`) and parts (`sp`), so the
//!   upload sweeper ends them together once the link is revoked or expires.
//! * A share credential reaches `share/get` and, within its share,
//!   `fs/file/get`, `fs/chunks/get` and `fs/pages/get`; every other route
//!   refuses it, and every route needs the sharer's fs `read` in the head ACL.

use crate::acl::{Fp, R_READ};
use crate::auth::{Caller, SESSION_CACHE};
use crate::cbor::Cbor;
use crate::cred::{self, CredRecord, ShareLiveRec, ShareRec};
use crate::error::*;
use crate::ids::unix_now;
use crate::keys;
use crate::state::{CachedSession, SessionInfo, Shared};
use crate::tree::{Content, decode_version, id16};
use crate::txn::txn_loop;
use crate::upload::{self, KIND_CHUNK, KIND_PAGE, Session};
use axum::extract::State;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;
use zen_core::fs::{self as zfs, Id};
use zen_proto::{
    AuthMethod, ByteBuf, SHARE_TOKEN_PREFIX, Share, ShareCreate, ShareCreated, ShareGet,
};
use zen_store::{Txn, VERSIONS_PER_SEC};

pub(crate) const METHOD: AuthMethod = AuthMethod::ShareLink;

/// The most parts a share has (formats.md §15).
pub const MAX_PARTS: usize = zen_core::share::MAX_PARTS as usize;
/// The most files a live link has.
pub const MAX_LIVE_NODES: usize = 64;
/// A link's default lifetime: 7 days.
pub const DEFAULT_TTL_SECS: u64 = 7 * 86_400;
/// The longest lifetime: 365 days.
pub const MAX_TTL_SECS: u64 = 365 * 86_400;
const MAX_LABEL: usize = 128;

/// The routes a share credential may call (auth.md §15).
const ROUTES: [&str; 4] = [
    "/v1/share/get",
    "/v1/fs/file/get",
    "/v1/fs/chunks/get",
    "/v1/fs/pages/get",
];

/// What a share credential reaches, cached with its lookup.
#[derive(Debug)]
pub struct ShareCap {
    /// The fs.
    pub fs: u32,
    /// The share's session: its pins and parts.
    pub session: Session,
    /// The part count.
    pub parts: u32,
    /// A live link's tree and nodes.
    pub live: Option<(Id, Vec<Id>)>,
    /// Expiry, unix seconds.
    pub expires_unix: u64,
}

/// The credential id of a share token T.
pub fn share_id(token: &[u8; 32]) -> Fp {
    blake3::derive_key("zen-serve 2026 share link", token)
}

/// Whether bearer bytes are a share link's token.
pub fn is_share_token(bearer: &[u8]) -> bool {
    bearer.len() == SHARE_TOKEN_PREFIX.len() + 43
        && bearer.starts_with(SHARE_TOKEN_PREFIX.as_bytes())
}

fn ids16(v: &[ByteBuf], what: &str) -> ApiResult<Vec<Id>> {
    v.iter().map(|b| id16(b, what)).collect()
}

/// `POST /v1/share/create`: a member with fs `read` shares content.
pub async fn create(
    State(st): State<Shared>,
    caller: Caller,
    Cbor(req): Cbor<ShareCreate>,
) -> ApiResult<Cbor<ShareCreated>> {
    st.require_method(METHOD)?;
    st.check_fs(req.fs)?;
    if caller.share.is_some() {
        return Err(forbidden("a share link can't share"));
    }
    caller.require_fs(req.fs, R_READ)?;
    let token: [u8; 32] = req
        .token
        .as_slice()
        .try_into()
        .map_err(|_| bad_request("token must be 32 bytes"))?;
    let l = &st.cfg.limits;
    if req.parts.is_empty() || req.parts.len() > MAX_PARTS {
        return Err(bad_request(format!("a share has 1 to {MAX_PARTS} parts")));
    }
    let mut bytes = 0usize;
    for p in &req.parts {
        if p.len() > l.max_value_bytes as usize {
            return Err(bad_request("a part is over max_value_bytes"));
        }
        bytes += p.len();
    }
    if bytes > l.max_commit_bytes as usize {
        return Err(bad_request("the parts are over max_commit_bytes"));
    }
    let ttl = match req.ttl_secs {
        Some(0) => return Err(bad_request("ttl_secs must be at least 1")),
        Some(t) => t.min(MAX_TTL_SECS),
        None => DEFAULT_TTL_SECS,
    };
    if req.label.as_ref().is_some_and(|l| l.len() > MAX_LABEL) {
        return Err(bad_request(format!("a label is at most {MAX_LABEL} bytes")));
    }
    let (chunks, pages) = match &req.pins {
        Some(p) => (ids16(&p.chunks, "chunk id")?, ids16(&p.pages, "page id")?),
        None => (Vec::new(), Vec::new()),
    };
    if chunks.len() + pages.len() > l.max_commit_ops as usize {
        return Err(bad_request("more pins than max_commit_ops"));
    }
    let live = match &req.live {
        None => None,
        Some(_) if req.pins.is_some() => {
            return Err(bad_request("a share is a snapshot or live, not both"));
        }
        Some(lv) => {
            if lv.nodes.is_empty() || lv.nodes.len() > MAX_LIVE_NODES {
                return Err(bad_request(format!(
                    "a live link has 1 to {MAX_LIVE_NODES} nodes"
                )));
            }
            Some((id16(&lv.tree, "tree")?, ids16(&lv.nodes, "node")?))
        }
    };
    let id = share_id(&token);
    let mut session: Session = [0; 16];
    getrandom::fill(&mut session).expect("OS RNG");
    let now_unix = unix_now();
    let expires_unix = now_unix + ttl;
    let rec = CredRecord {
        method: METHOD.id(),
        created_unix: now_unix,
        expires_unix: Some(expires_unix),
        label: req.label.clone(),
        share: Some(ShareRec {
            fs: req.fs,
            session: ByteBuf::from(session.to_vec()),
            parts: req.parts.len() as u32,
            live: live.as_ref().map(|(tree, nodes)| ShareLiveRec {
                tree: ByteBuf::from(tree.to_vec()),
                nodes: nodes.iter().map(|n| ByteBuf::from(n.to_vec())).collect(),
            }),
        }),
        ..Default::default()
    };
    let fs = req.fs;
    let limits = caller.acl.limits.clone();
    txn_loop!(st.store, None, |t| {
        if cred::owner(&mut t, &id).await?.is_some() {
            return Err(bad_request("this token is already a share link"));
        }
        if cred::list(&mut t, &caller.user).await?.len() >= cred::MAX_PER_USER {
            return Err(quota("too many credentials"));
        }
        if let Some((tree, nodes)) = &live {
            for n in nodes {
                if t.get(&keys::node(fs, tree, n)).await?.is_none() {
                    return Err(bad_request("a live node the tree doesn't hold"));
                }
            }
        }
        let mut refs = 0i64;
        for (kind, ids) in [(KIND_CHUNK, &chunks), (KIND_PAGE, &pages)] {
            for x in ids {
                let held = if kind == KIND_CHUNK {
                    keys::chunk(fs, x)
                } else {
                    keys::page(fs, x)
                };
                if t.get(&held).await?.is_none() {
                    return Err(bad_request("a pinned chunk or page the fs doesn't hold"));
                }
                if upload::reference(&mut t, fs, &session, kind, x).await? {
                    refs += 1;
                }
            }
        }
        for (i, p) in req.parts.iter().enumerate() {
            t.set(&keys::share_part(fs, &session, i as u32), p);
        }
        let mut delta = crate::quota::Delta::new();
        delta.insert(fs, (bytes as i64, req.parts.len() as i64 + refs));
        crate::quota::apply(&mut t, &limits, &delta).await?;
        let expires = t.read_version() + ttl * VERSIONS_PER_SEC;
        upload::put_share(&mut t, fs, &session, &caller.user, expires);
        cred::put(&mut t, &caller.user, &id, &rec);
        Ok(())
    })?;
    tracing::info!(id = %cred::hex(&id), live = live.is_some(), "share link created");
    Ok(Cbor(ShareCreated {
        id: id.to_vec(),
        expires_unix,
    }))
}

/// End a share's session (its credential is being deleted): the sweeper
/// then releases its pins and deletes its parts.
pub(crate) async fn end(t: &mut Box<dyn Txn>, s: &ShareRec) -> ApiResult<()> {
    let session: Session = s
        .session
        .as_slice()
        .try_into()
        .map_err(|_| internal("bad share session"))?;
    upload::end(t, s.fs, &session).await
}

fn cap_of(rec: &ShareRec, expires_unix: u64) -> ApiResult<ShareCap> {
    let bad = || internal("bad share record");
    Ok(ShareCap {
        fs: rec.fs,
        session: rec.session.as_slice().try_into().map_err(|_| bad())?,
        parts: rec.parts,
        expires_unix,
        live: match &rec.live {
            None => None,
            Some(l) => Some((
                l.tree.as_slice().try_into().map_err(|_| bad())?,
                l.nodes
                    .iter()
                    .map(|n| n.as_slice().try_into().map_err(|_| bad()))
                    .collect::<ApiResult<_>>()?,
            )),
        },
    })
}

/// Authenticate a share token for a request to `path`: 401 for an
/// unknown, revoked or expired one, 403 for a route outside its share.
pub async fn resolve(st: &Shared, bearer: &[u8], path: &str) -> ApiResult<Caller> {
    let bad = || unauthorized("unknown share link");
    let token: [u8; 32] = URL_SAFE_NO_PAD
        .decode(&bearer[SHARE_TOKEN_PREFIX.len()..])
        .ok()
        .and_then(|s| s.try_into().ok())
        .ok_or_else(bad)?;
    if !st.method_on(METHOD) {
        return Err(unauthorized("the sign-in method share_link is disabled"));
    }
    let id = share_id(&token);
    let cached = {
        let sessions = st.sessions.lock().expect("session lock");
        sessions
            .get(&id)
            .filter(|c| c.at.elapsed() < SESSION_CACHE)
            .map(|c| c.info.clone())
    };
    let info = match cached {
        Some(i) => i,
        None => {
            let (found, _) = txn_loop!(st.store, None, |t| {
                let Some(user) = cred::owner(&mut t, &id).await? else {
                    return Ok(None);
                };
                Ok(cred::get(&mut t, &user, &id)
                    .await?
                    .filter(|r| r.method() == Some(METHOD))
                    .map(|r| (user, r)))
            })?;
            let (user, rec) = found.ok_or_else(bad)?;
            let share = rec.share.as_ref().ok_or_else(bad)?;
            let info = SessionInfo {
                user,
                cred: id,
                method: METHOD,
                expires_unix: rec.expires_unix.unwrap_or(0),
                scope: None,
                share: Some(Arc::new(cap_of(share, rec.expires_unix.unwrap_or(0))?)),
            };
            st.sessions.lock().expect("session lock").insert(
                id,
                CachedSession {
                    info: info.clone(),
                    at: Instant::now(),
                },
            );
            info
        }
    };
    if info.expires_unix <= unix_now() {
        return Err(unauthorized("share link expired"));
    }
    let acl = st.acl();
    if !acl.members.contains_key(&info.user) {
        return Err(unauthorized("the sharer is no longer a member"));
    }
    if !ROUTES.contains(&path) {
        return Err(forbidden("a share link reads only its share"));
    }
    Ok(Caller {
        user: info.user,
        device: id,
        method: METHOD,
        session: id,
        acl,
        // No grant: every right outside the share is zero.
        scope: Some(Arc::new(crate::scope::Scope::default())),
        share: info.share,
    })
}

/// The share of a share caller, on `fs`, while the sharer can still read
/// it: 403 otherwise.
pub fn cap(caller: &Caller, fs: u32) -> ApiResult<&ShareCap> {
    let c = caller
        .share
        .as_deref()
        .ok_or_else(|| forbidden("share links only"))?;
    if c.fs != fs {
        return Err(forbidden("another fs than the share's"));
    }
    if caller.acl.fs_rights(&caller.user, fs) & R_READ == 0 {
        return Err(forbidden("the sharer can no longer read this fs"));
    }
    Ok(c)
}

/// `POST /v1/share/get`: the share's parts from `from`.
pub async fn get(
    State(st): State<Shared>,
    caller: Caller,
    Cbor(req): Cbor<ShareGet>,
) -> ApiResult<Cbor<Share>> {
    let fs = caller
        .share
        .as_ref()
        .map(|c| c.fs)
        .ok_or_else(|| forbidden("share links only"))?;
    let c = cap(&caller, fs)?;
    let from = req.from.unwrap_or(0);
    let mut parts = Vec::new();
    if from < c.parts {
        let mut t = st.view.begin(None).await?;
        let end = keys::end_of(&keys::share_parts(fs, &c.session).finish());
        let (got, _) = crate::kv::read_capped(
            &mut t,
            &keys::share_part(fs, &c.session, from),
            &end,
            (c.parts - from) as usize,
            false,
            st.cfg.limits.max_range_bytes as usize,
            false,
        )
        .await?;
        parts = got.into_iter().map(|(_, v)| ByteBuf::from(v)).collect();
        if parts.is_empty()
            && let Some(v) = t
                .snapshot_get(&keys::share_part(fs, &c.session, from))
                .await?
        {
            parts.push(ByteBuf::from(v));
        }
        if parts.is_empty() {
            return Err(not_found("the share's parts are gone"));
        }
    }
    Ok(Cbor(Share {
        fs,
        live: c.live.is_some(),
        n: c.parts,
        expires_unix: c.expires_unix,
        parts,
    }))
}

/// What a live link's nodes list now: their current versions' chunks and
/// pages.
async fn live_lists(
    t: &mut Box<dyn Txn>,
    fs: u32,
    tree: &Id,
    nodes: &[Id],
) -> ApiResult<(HashSet<Id>, HashSet<Id>)> {
    let (mut chunks, mut pages) = (HashSet::new(), HashSet::new());
    for n in nodes {
        let pfx = keys::versions(fs, tree, n).finish();
        for (_, v) in t
            .snapshot_get_range(&pfx, &keys::end_of(&pfx), 10_000, false)
            .await?
        {
            match decode_version(&v)?.1 {
                Content::Chunks(c) => chunks.extend(c),
                Content::Pages(p) => pages.extend(p),
            }
        }
    }
    Ok((chunks, pages))
}

async fn pinned(t: &mut Box<dyn Txn>, c: &ShareCap, kind: u8, id: &Id) -> ApiResult<bool> {
    Ok(
        t.snapshot_get(&keys::upload_ref(c.fs, &c.session, kind, id))
            .await?
            .is_some(),
    )
}

/// `fs/file/get` by a share link: its live nodes only.
pub fn check_file(caller: &Caller, fs: u32, tree: &Id, node: &Id) -> ApiResult<()> {
    match &cap(caller, fs)?.live {
        Some((t, nodes)) if t == tree && nodes.contains(node) => Ok(()),
        _ => Err(forbidden("not a node of this share")),
    }
}

/// `fs/pages/get` by a share link: pinned pages (snapshot), or pages a
/// current version of its nodes lists (live).
pub async fn check_pages(
    t: &mut Box<dyn Txn>,
    caller: &Caller,
    fs: u32,
    ids: &[Id],
) -> ApiResult<()> {
    let c = cap(caller, fs)?;
    let deny = || forbidden("a page outside this share");
    match &c.live {
        None => {
            for id in ids {
                if !pinned(t, c, KIND_PAGE, id).await? {
                    return Err(deny());
                }
            }
        }
        Some((tree, nodes)) => {
            let (_, pages) = live_lists(t, fs, tree, nodes).await?;
            if !ids.iter().all(|id| pages.contains(id)) {
                return Err(deny());
            }
        }
    }
    Ok(())
}

/// `fs/chunks/get` by a share link: chunks pinned directly (snapshot) or
/// listed by a current inline version (live), or, with `page`, listed in
/// a page the share may read.
pub async fn check_chunks(
    t: &mut Box<dyn Txn>,
    caller: &Caller,
    fs: u32,
    ids: &[Id],
    page: Option<&[u8]>,
) -> ApiResult<()> {
    let c = cap(caller, fs)?;
    let deny = || forbidden("a chunk outside this share");
    if let Some(p) = page {
        let p = id16(p, "page")?;
        check_pages(t, caller, fs, &[p]).await?;
        let data = t
            .snapshot_get(&keys::page(fs, &p))
            .await?
            .ok_or_else(deny)?;
        let listed: HashSet<Id> = zfs::decode_any_page(&data)
            .map_err(|_| internal("bad stored page"))?
            .ids
            .into_iter()
            .collect();
        return if ids.iter().all(|id| listed.contains(id)) {
            Ok(())
        } else {
            Err(deny())
        };
    }
    match &c.live {
        None => {
            for id in ids {
                if !pinned(t, c, KIND_CHUNK, id).await? {
                    return Err(deny());
                }
            }
        }
        Some((tree, nodes)) => {
            let (chunks, _) = live_lists(t, fs, tree, nodes).await?;
            if !ids.iter().all(|id| chunks.contains(id)) {
                return Err(deny());
            }
        }
    }
    Ok(())
}
