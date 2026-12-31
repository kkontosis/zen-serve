//! Share links (spec/auth.md §15, api.md §17): a share credential reads
//! only its own share, its pins outlive edits until it ends, and it ends
//! on revocation, expiry and the sharer's removal.

mod common;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::*;
use std::time::{Duration, Instant};
use zen_core::fs as zfs;
use zen_proto::*;

const TREE: [u8; 16] = [0x7E; 16];
const ROOT: [u8; 16] = zfs::ROOT;
type R<T> = Result<T, ApiErr>;

fn id(n: u8) -> [u8; 16] {
    [n; 16]
}

fn bb(b: &[u8]) -> ByteBuf {
    ByteBuf::from(b.to_vec())
}

fn rcid() -> Vec<u8> {
    let mut c = vec![0u8; 16];
    getrandom::fill(&mut c).unwrap();
    c
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

async fn commit(h: &Harness, tok: &[u8], c: Commit) -> CommitResult {
    h.call(
        "/v1/commit",
        Some(tok),
        &Commit {
            commit_id: rcid(),
            ..c
        },
    )
    .await
    .unwrap()
}

fn chunk(c: [u8; 16]) -> ChunkPut {
    ChunkPut {
        fs: 1,
        id: c.to_vec(),
        data: vec![c[0]; 40],
    }
}

fn write(node: [u8; 16], replaces: &[Vec<u8>], chunks: &[[u8; 16]], pages: &[[u8; 16]]) -> CrdtOp {
    CrdtOp::Write {
        fs: 1,
        tree: TREE.to_vec(),
        node: node.to_vec(),
        replaces: replaces.iter().map(|d| bb(d)).collect(),
        chunks: chunks.iter().map(|c| bb(c)).collect(),
        pages: pages.iter().map(|p| bb(p)).collect(),
        manifest: b"m".to_vec(),
    }
}

fn mv(node: [u8; 16], name: &[u8]) -> CrdtOp {
    CrdtOp::Move {
        fs: 1,
        tree: TREE.to_vec(),
        node: node.to_vec(),
        parent: ROOT.to_vec(),
        hlc: zfs::hlc(now_ms(), node[0] as u16),
        meta: Some(name.to_vec()),
    }
}

/// A link's token T and its bearer text.
fn link(n: u8) -> (Vec<u8>, String) {
    let t = [n; 32];
    (
        t.to_vec(),
        format!("{SHARE_TOKEN_PREFIX}{}", URL_SAFE_NO_PAD.encode(t)),
    )
}

fn snapshot(token: &[u8], parts: &[&[u8]], chunks: &[[u8; 16]], pages: &[[u8; 16]]) -> ShareCreate {
    ShareCreate {
        fs: 1,
        token: token.to_vec(),
        parts: parts.iter().map(|p| bb(p)).collect(),
        pins: Some(SharePins {
            chunks: chunks.iter().map(|c| bb(c)).collect(),
            pages: pages.iter().map(|p| bb(p)).collect(),
        }),
        live: None,
        ttl_secs: None,
        label: Some("for carol".into()),
    }
}

fn live(token: &[u8], nodes: &[[u8; 16]]) -> ShareCreate {
    ShareCreate {
        fs: 1,
        token: token.to_vec(),
        parts: vec![bb(b"live part")],
        pins: None,
        live: Some(ShareLive {
            tree: TREE.to_vec(),
            nodes: nodes.iter().map(|n| bb(n)).collect(),
        }),
        ttl_secs: None,
        label: None,
    }
}

async fn create(h: &Harness, tok: &[u8], req: &ShareCreate) -> R<ShareCreated> {
    h.call("/v1/share/create", Some(tok), req).await
}

/// A request with a share link's bearer text.
async fn as_link<Q: serde::Serialize, T: serde::de::DeserializeOwned>(
    h: &Harness,
    path: &str,
    bearer: &str,
    req: &Q,
) -> R<T> {
    let resp = h
        .http
        .post(format!("{}{}", h.base, path))
        .header("host", h.host_header())
        .header("content-type", CBOR)
        .header("authorization", format!("Bearer {bearer}"))
        .body(to_cbor(req))
        .send()
        .await
        .unwrap();
    let status = resp.status().as_u16();
    let body = resp.bytes().await.unwrap();
    if status == 200 {
        Ok(from_cbor(&body).unwrap())
    } else {
        Err((status, from_cbor(&body).unwrap()))
    }
}

async fn status<Q: serde::Serialize>(h: &Harness, path: &str, bearer: &str, req: &Q) -> u16 {
    match as_link::<_, serde::de::IgnoredAny>(h, path, bearer, req).await {
        Ok(_) => 200,
        Err((s, _)) => s,
    }
}

fn chunks_get(ids: &[[u8; 16]], page: Option<[u8; 16]>) -> ChunksGet {
    ChunksGet {
        fs: 1,
        ids: ids.iter().map(|c| bb(c)).collect(),
        page: page.map(|p| bb(&p)),
    }
}

fn pages_get(ids: &[[u8; 16]]) -> PagesGet {
    PagesGet {
        fs: 1,
        ids: ids.iter().map(|p| bb(p)).collect(),
    }
}

fn file_get(node: [u8; 16]) -> FileGet {
    FileGet {
        fs: 1,
        tree: TREE.to_vec(),
        node: node.to_vec(),
        read_version: None,
    }
}

async fn chunk_held(h: &Harness, tok: &[u8], c: [u8; 16]) -> bool {
    let r: Chunks = h
        .call("/v1/fs/chunks/get", Some(tok), &chunks_get(&[c], None))
        .await
        .unwrap();
    r.chunks[0].data.is_some()
}

/// How many share links the caller holds.
async fn share_count(h: &Harness, tok: &[u8]) -> usize {
    let r: Credentials = h
        .call(
            "/v1/auth/credentials/list",
            Some(tok),
            &CredentialsList { user: None },
        )
        .await
        .unwrap();
    r.credentials
        .iter()
        .filter(|c| c.method == "share_link")
        .count()
}

#[tokio::test(flavor = "multi_thread")]
async fn share_links() {
    let h = Harness::start_with(|c| {
        c.auth.share_links = true;
        c.limits.chunk_grace_secs = 1;
        c.limits.sweep_interval_secs = 3600; // swept by hand below
    })
    .await;
    let st = &h.server.state;
    let (admin, bob) = (User::new(1), User::new(2));
    let doc = h.claim(&admin, &[&bob]).await;
    let a = h.sign_in(&admin).await.unwrap();
    let b = h.sign_in(&bob).await.unwrap();

    // The world: a (inline A1 A2), its sibling s (inline S1), and a paged
    // file p (page P1 listing C1 C2), in one tree of fs 1.
    let (a1, a2, s1, c1, c2, p1) = (id(0xA1), id(0xA2), id(0x51), id(0xC1), id(0xC2), id(0x91));
    let (fa, fsib, fp) = (id(1), id(2), id(3));
    let page = zfs::encode_page(&[c1, c2]);
    let r = commit(
        &h,
        &b,
        Commit {
            chunks: [a1, a2, s1, c1, c2].map(chunk).to_vec(),
            pages: vec![PagePut {
                fs: 1,
                id: p1.to_vec(),
                data: page.clone(),
            }],
            crdt_ops: vec![
                mv(fa, b"a"),
                mv(fsib, b"s"),
                mv(fp, b"p"),
                write(fa, &[], &[a1, a2], &[]),
                write(fsib, &[], &[s1], &[]),
                write(fp, &[], &[], &[p1]),
            ],
            ..Default::default()
        },
    )
    .await;
    let dot_a = r.dots[0].to_vec();

    // ---- create: what is refused.
    let (t1, l1) = link(1);
    let bad = |f: &dyn Fn(&mut ShareCreate)| {
        let mut r = snapshot(&t1, &[b"p0"], &[a1], &[]);
        f(&mut r);
        r
    };
    for (what, req) in [
        ("no parts", bad(&|r| r.parts.clear())),
        ("a short token", bad(&|r| r.token.truncate(31))),
        ("ttl 0", bad(&|r| r.ttl_secs = Some(0))),
        (
            "an unknown pin",
            bad(&|r| r.pins.as_mut().unwrap().chunks.push(bb(&id(0xEE)))),
        ),
        ("pins and live", bad(&|r| r.live = live(&t1, &[fa]).live)),
        ("too many parts", bad(&|r| r.parts = vec![bb(b"x"); 1001])),
        ("a long label", bad(&|r| r.label = Some("x".repeat(129)))),
    ] {
        let e = create(&h, &b, &req).await.unwrap_err();
        assert_eq!(e.0, 400, "{what}: {:?}", e.1);
    }
    let mut no_nodes = live(&t1, &[]);
    assert_eq!(
        create(&h, &b, &no_nodes).await.unwrap_err().0,
        400,
        "no live nodes"
    );
    no_nodes = live(&t1, &[id(0x77)]);
    assert_eq!(
        create(&h, &b, &no_nodes).await.unwrap_err().0,
        400,
        "an unknown live node"
    );
    let mut other_fs = snapshot(&t1, &[b"p0"], &[], &[]);
    other_fs.fs = 2;
    assert_eq!(
        create(&h, &b, &other_fs).await.unwrap_err().0,
        403,
        "no read on fs 2"
    );

    // ---- a snapshot of a and p.
    let s = create(
        &h,
        &b,
        &snapshot(&t1, &[b"part 0", b"part 1"], &[a1, a2], &[p1]),
    )
    .await
    .unwrap();
    assert!(s.expires_unix > now_ms() / 1000 + 6 * 86_400);
    assert_eq!(
        create(&h, &b, &snapshot(&t1, &[b"x"], &[], &[]))
            .await
            .unwrap_err()
            .0,
        400,
        "the same token twice"
    );
    let got: Share = as_link(&h, "/v1/share/get", &l1, &ShareGet::default())
        .await
        .unwrap();
    assert_eq!((got.fs, got.live, got.n), (1, false, 2));
    assert_eq!(got.parts, vec![bb(b"part 0"), bb(b"part 1")]);
    assert_eq!(got.expires_unix, s.expires_unix);
    let from1: Share = as_link(&h, "/v1/share/get", &l1, &ShareGet { from: Some(1) })
        .await
        .unwrap();
    assert_eq!(from1.parts, vec![bb(b"part 1")]);
    let past: Share = as_link(&h, "/v1/share/get", &l1, &ShareGet { from: Some(5) })
        .await
        .unwrap();
    assert!(past.parts.is_empty());

    // Pinned chunks and pages, and the chunks of a pinned page.
    let ok: Chunks = as_link(&h, "/v1/fs/chunks/get", &l1, &chunks_get(&[a1, a2], None))
        .await
        .unwrap();
    assert!(ok.chunks.iter().all(|c| c.data.is_some()));
    let ok: Pages = as_link(&h, "/v1/fs/pages/get", &l1, &pages_get(&[p1]))
        .await
        .unwrap();
    assert_eq!(ok.pages[0].data.as_deref(), Some(&page[..]));
    let ok: Chunks = as_link(
        &h,
        "/v1/fs/chunks/get",
        &l1,
        &chunks_get(&[c1, c2], Some(p1)),
    )
    .await
    .unwrap();
    assert!(ok.chunks.iter().all(|c| c.data.is_some()));
    // The sibling, and anything else: refused.
    for (what, path, code) in [
        (
            "the sibling's chunk",
            status(&h, "/v1/fs/chunks/get", &l1, &chunks_get(&[s1], None)).await,
            403,
        ),
        (
            "a pinned and a foreign chunk",
            status(&h, "/v1/fs/chunks/get", &l1, &chunks_get(&[a1, s1], None)).await,
            403,
        ),
        (
            "a page's chunks without the page",
            status(&h, "/v1/fs/chunks/get", &l1, &chunks_get(&[c1], None)).await,
            403,
        ),
        (
            "a foreign chunk under a pinned page",
            status(
                &h,
                "/v1/fs/chunks/get",
                &l1,
                &chunks_get(&[c1, s1], Some(p1)),
            )
            .await,
            403,
        ),
        (
            "an unpinned page",
            status(&h, "/v1/fs/pages/get", &l1, &pages_get(&[id(0x92)])).await,
            403,
        ),
        (
            "file/get of a snapshot",
            status(&h, "/v1/fs/file/get", &l1, &file_get(fa)).await,
            403,
        ),
        (
            "another fs",
            status(
                &h,
                "/v1/fs/chunks/get",
                &l1,
                &ChunksGet {
                    fs: 2,
                    ids: vec![bb(&a1)],
                    page: None,
                },
            )
            .await,
            403,
        ),
        (
            "tree/get",
            status(
                &h,
                "/v1/fs/tree/get",
                &l1,
                &TreeGet {
                    fs: 1,
                    tree: TREE.to_vec(),
                    nodes: vec![bb(&fa)],
                    read_version: None,
                },
            )
            .await,
            403,
        ),
        (
            "tree/children",
            status(
                &h,
                "/v1/fs/tree/children",
                &l1,
                &TreeChildren {
                    fs: 1,
                    tree: TREE.to_vec(),
                    parent: ROOT.to_vec(),
                    after: None,
                    limit: None,
                    read_version: None,
                },
            )
            .await,
            403,
        ),
        (
            "fs/list",
            status(&h, "/v1/fs/list", &l1, &Empty {}).await,
            403,
        ),
        (
            "acl/get",
            status(&h, "/v1/acl/get", &l1, &Empty {}).await,
            403,
        ),
        (
            "kv/get",
            status(
                &h,
                "/v1/kv/get",
                &l1,
                &KvGet {
                    fs: 1,
                    keys: vec![bb(b"k")],
                    read_version: None,
                },
            )
            .await,
            403,
        ),
        (
            "credentials/list",
            status(
                &h,
                "/v1/auth/credentials/list",
                &l1,
                &CredentialsList { user: None },
            )
            .await,
            403,
        ),
        (
            "share/create",
            status(
                &h,
                "/v1/share/create",
                &l1,
                &snapshot(&link(9).0, &[b"x"], &[], &[]),
            )
            .await,
            403,
        ),
        (
            "an unknown link",
            status(&h, "/v1/share/get", &link(8).1, &ShareGet::default()).await,
            401,
        ),
    ] {
        assert_eq!(path, code, "{what}");
    }
    // A member's session can't call share/get.
    assert_eq!(
        h.call::<_, Share>("/v1/share/get", Some(&b), &ShareGet::default())
            .await
            .unwrap_err()
            .0,
        403
    );

    // ---- a live link to a, and one to p.
    let (t2, l2) = link(2);
    create(&h, &b, &live(&t2, &[fa])).await.unwrap();
    let (t3, l3) = link(3);
    create(&h, &b, &live(&t3, &[fp])).await.unwrap();
    let v: Versions = as_link(&h, "/v1/fs/file/get", &l2, &file_get(fa))
        .await
        .unwrap();
    assert_eq!(v.versions.len(), 1);
    assert_eq!(
        status(&h, "/v1/fs/file/get", &l2, &file_get(fsib)).await,
        403,
        "the sibling node"
    );
    assert_eq!(
        status(&h, "/v1/fs/chunks/get", &l2, &chunks_get(&[a1], None)).await,
        200
    );
    assert_eq!(
        status(&h, "/v1/fs/chunks/get", &l2, &chunks_get(&[s1], None)).await,
        403
    );
    assert_eq!(
        status(&h, "/v1/fs/pages/get", &l3, &pages_get(&[p1])).await,
        200
    );
    assert_eq!(
        status(
            &h,
            "/v1/fs/chunks/get",
            &l3,
            &chunks_get(&[c1, c2], Some(p1))
        )
        .await,
        200
    );
    assert_eq!(
        status(&h, "/v1/fs/chunks/get", &l3, &chunks_get(&[c1], None)).await,
        403,
        "a paged chunk without its page"
    );
    let got: Share = as_link(&h, "/v1/share/get", &l2, &ShareGet::default())
        .await
        .unwrap();
    assert!(got.live);

    // ---- an edit: a's new version lists A3; A1 and A2 are released.
    let a3 = id(0xA3);
    commit(
        &h,
        &b,
        Commit {
            chunks: vec![chunk(a3)],
            crdt_ops: vec![write(fa, &[dot_a], &[a3], &[])],
            ..Default::default()
        },
    )
    .await;
    // The live link follows the node: A3 now, A1 no more.
    assert_eq!(
        status(&h, "/v1/fs/chunks/get", &l2, &chunks_get(&[a3], None)).await,
        200
    );
    assert_eq!(
        status(&h, "/v1/fs/chunks/get", &l2, &chunks_get(&[a1], None)).await,
        403
    );
    // The snapshot keeps its pins past the grace period.
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    for _ in 0..3 {
        zen_server::sweep_once(st).await.unwrap();
    }
    assert!(
        chunk_held(&h, &b, a1).await,
        "a pinned chunk outlives the edit"
    );
    let ok: Chunks = as_link(&h, "/v1/fs/chunks/get", &l1, &chunks_get(&[a1, a2], None))
        .await
        .unwrap();
    assert!(ok.chunks.iter().all(|c| c.data.is_some()));

    // ---- listing: bob sees his links.
    let list: Credentials = h
        .call(
            "/v1/auth/credentials/list",
            Some(&b),
            &CredentialsList { user: None },
        )
        .await
        .unwrap();
    let shares: Vec<_> = list
        .credentials
        .iter()
        .filter(|c| c.method == "share_link")
        .collect();
    assert_eq!(shares.len(), 3);
    let first = shares.iter().find(|c| c.id == s.id).unwrap();
    assert_eq!(first.share, Some(ShareInfo { fs: 1, live: false }));
    assert_eq!(first.label.as_deref(), Some("for carol"));
    assert!(
        shares
            .iter()
            .any(|c| c.share == Some(ShareInfo { fs: 1, live: true }))
    );

    // ---- revocation: 401 at once, then the pins and parts go.
    let _: Empty = h
        .call(
            "/v1/auth/credentials/remove",
            Some(&b),
            &CredentialId { id: s.id.clone() },
        )
        .await
        .unwrap();
    assert_eq!(
        status(&h, "/v1/share/get", &l1, &ShareGet::default()).await,
        401
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        zen_server::sweep_once(st).await.unwrap();
        if !chunk_held(&h, &b, a1).await {
            break;
        }
        assert!(Instant::now() < deadline, "released pins are collected");
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(!chunk_held(&h, &b, a2).await);
    assert!(
        chunk_held(&h, &b, c1).await,
        "p's own version still holds its page"
    );
    let mut t = st.store.begin(None).await.unwrap();
    let sp = zen_server::keys::all_share_parts(1).finish();
    let left = t
        .snapshot_get_range(&sp, &zen_server::keys::end_of(&sp), 100, false)
        .await
        .unwrap();
    assert_eq!(left.len(), 1 + 1, "only the two live links' parts are left");

    // ---- expiry.
    let (t4, l4) = link(4);
    let mut short = live(&t4, &[fa]);
    short.ttl_secs = Some(1);
    create(&h, &b, &short).await.unwrap();
    assert_eq!(
        status(&h, "/v1/share/get", &l4, &ShareGet::default()).await,
        200
    );
    tokio::time::sleep(Duration::from_millis(2_100)).await;
    assert_eq!(
        status(&h, "/v1/share/get", &l4, &ShareGet::default()).await,
        401
    );
    // The sweeper deletes the expired credential, which ends its session.
    assert_eq!(share_count(&h, &b).await, 3);
    zen_server::sweep_once(st).await.unwrap();
    assert_eq!(share_count(&h, &b).await, 2, "the expired link is swept");

    // ---- the sharer loses read on fs 1: 403; then leaves: 401.
    let carol = User::new(3);
    let grants = vec![
        fs_grant(&admin, 1, &["read", "write"]),
        fs_grant(&carol, 1, &["read"]),
    ];
    let (signed, doc2) = signed_acl(
        &admin,
        2,
        Some(&doc),
        &[&admin],
        &[&admin, &bob, &carol],
        grants.clone(),
        vec![],
    );
    h.put_acl(signed, None).await.unwrap();
    assert_eq!(
        status(&h, "/v1/share/get", &l2, &ShareGet::default()).await,
        403
    );
    assert_eq!(status(&h, "/v1/fs/file/get", &l2, &file_get(fa)).await, 403);
    let (signed, _) = signed_acl(
        &admin,
        3,
        Some(&doc2),
        &[&admin],
        &[&admin, &carol],
        grants,
        vec![],
    );
    h.put_acl(signed, None).await.unwrap();
    // The credentials are gone with the member.
    assert_eq!(
        status(&h, "/v1/share/get", &l2, &ShareGet::default()).await,
        401
    );
    assert_eq!(
        status(&h, "/v1/share/get", &l3, &ShareGet::default()).await,
        401
    );
    let _ = a;
}

/// With the method off, creating is refused and links get 401.
#[tokio::test(flavor = "multi_thread")]
async fn share_links_off() {
    let h = Harness::start().await;
    let (admin, bob) = (User::new(1), User::new(2));
    h.claim(&admin, &[&bob]).await;
    let b = h.sign_in(&bob).await.unwrap();
    let (t, l) = link(1);
    let r = create(&h, &b, &snapshot(&t, &[b"x"], &[], &[]))
        .await
        .unwrap_err();
    assert_eq!((r.0, r.1.code.as_str()), (403, "method_disabled"));
    assert_eq!(
        status(&h, "/v1/share/get", &l, &ShareGet::default()).await,
        401
    );
}
