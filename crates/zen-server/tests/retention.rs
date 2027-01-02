//! Log retention (api.md §7.3): the layered rules, the trim and what it
//! removes, the consumer groups' floor, forced trims, reads below
//! `trimmed_to`, and sweeps running at once.

mod common;

use common::*;
use std::time::Duration;
use zen_proto::*;
use zen_server::keys;
use zen_server::state::Shared;

type R<T> = Result<T, ApiErr>;

const BODY: usize = 100;
/// What one test event counts for: its envelope plus the topic id.
const COUNTED: u64 = BODY as u64 + 16;

fn code<T: std::fmt::Debug>(r: R<T>) -> (u16, String) {
    let (s, e) = r.expect_err("expected an error");
    (s, e.code)
}

struct World {
    h: Harness,
    tok: Vec<u8>,
    bob: Vec<u8>,
    doc: Vec<u8>,
}

/// An admin and bob; bob has every topic right on fs 1 but isn't an admin.
async fn world_with(f: impl FnOnce(&mut zen_server::config::Config)) -> World {
    let h = Harness::start_with(f).await;
    let admin = User::new(1);
    let bob = User::new(2);
    let doc = h.claim(&admin, &[&bob]).await;
    let tok = h.sign_in(&admin).await.unwrap();
    let bob = h.sign_in(&bob).await.unwrap();
    World { h, tok, bob, doc }
}

async fn world() -> World {
    world_with(|_| {}).await
}

/// Append `n` events to topic `t`, event `i` with body `[i; BODY]` and key
/// `keyf(i)`. Returns their offsets.
async fn publish(
    w: &World,
    t: u8,
    from: u8,
    n: u8,
    keyf: impl Fn(u8) -> Option<Vec<u8>>,
) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for i in from..from + n {
        let ap = LogAppend {
            commit_id: cid(i),
            append: vec![append(&topic(t), keyf(i).as_deref(), &[i; BODY])],
        };
        let r: CommitResult = w.h.call("/v1/log/append", Some(&w.tok), &ap).await.unwrap();
        out.push(r.appended[0].to_vec());
    }
    out
}

async fn read(w: &World, t: u8, after: Option<Vec<u8>>) -> R<LogEvents> {
    w.h.call(
        "/v1/log/read",
        Some(&w.tok),
        &LogRead {
            fs: 1,
            topic: topic(t),
            after,
            key_token: None,
            limit: None,
        },
    )
    .await
}

/// The first byte of each kept event's body.
async fn kept(w: &World, t: u8) -> Vec<u8> {
    read(w, t, None)
        .await
        .unwrap()
        .events
        .iter()
        .map(|e| e.envelope[0])
        .collect()
}

async fn set(w: &World, tok: &[u8], req: RetentionSet) -> R<Empty> {
    w.h.call("/v1/log/retention/set", Some(tok), &req).await
}

fn rule(topic_n: Option<u8>, admin: bool, age: Option<u64>, bytes: Option<u64>) -> RetentionSet {
    RetentionSet {
        fs: 1,
        topic: topic_n.map(topic),
        admin,
        max_age_secs: age,
        max_bytes: bytes,
    }
}

async fn get(w: &World, t: u8) -> Retention {
    w.h.call(
        "/v1/log/retention/get",
        Some(&w.tok),
        &RetentionGet {
            fs: 1,
            topic: topic(t),
        },
    )
    .await
    .unwrap()
}

async fn trim(w: &World, tok: &[u8], t: u8, before: Option<Vec<u8>>, force: bool) -> R<Trimmed> {
    w.h.call(
        "/v1/log/trim",
        Some(tok),
        &Trim {
            fs: 1,
            topic: topic(t),
            before,
            force,
        },
    )
    .await
}

async fn sweep(st: &Shared) -> u64 {
    let now = st.store.now_version().await.unwrap();
    zen_server::retention::sweep(st, now).await.unwrap()
}

/// Keys under `prefix`, counted.
async fn count(w: &World, prefix: Vec<u8>) -> usize {
    let mut t = w.h.server.state.store.begin(None).await.unwrap();
    t.snapshot_get_range(&prefix, &keys::end_of(&prefix), 100_000, false)
        .await
        .unwrap()
        .len()
}

async fn counter(w: &World, key: Vec<u8>) -> i64 {
    let mut t = w.h.server.state.store.begin(None).await.unwrap();
    t.snapshot_get(&key)
        .await
        .unwrap()
        .map(|v| i64::from_le_bytes(v.try_into().unwrap()))
        .unwrap_or(0)
}

fn policy(age: Option<u64>, bytes: Option<u64>) -> RetentionPolicy {
    RetentionPolicy {
        max_age_secs: age,
        max_bytes: bytes,
    }
}

const GIB: u64 = 1 << 30;

#[tokio::test(flavor = "multi_thread")]
async fn the_layers_and_who_may_set_them() {
    let w = world_with(|c| c.retention.max_bytes = Some(3 * GIB)).await;
    // The shipped default.
    let r = get(&w, 1).await;
    assert_eq!(r.effective, policy(None, Some(GIB)));
    assert_eq!(r.default, Some(policy(None, Some(GIB))));
    assert_eq!(r.forced, Some(policy(None, Some(3 * GIB))));
    // A member may be stricter …
    set(&w, &w.bob, rule(Some(1), false, Some(86_400), Some(1000)))
        .await
        .unwrap();
    assert_eq!(get(&w, 1).await.effective, policy(Some(86_400), Some(1000)));
    // … but asking for more than the default is still capped by it.
    set(&w, &w.bob, rule(Some(1), false, None, Some(2 * GIB)))
        .await
        .unwrap();
    assert_eq!(get(&w, 1).await.effective, policy(None, Some(GIB)));
    // An admin raises the default for the topic …
    set(&w, &w.tok, rule(Some(1), true, None, Some(2 * GIB + 1)))
        .await
        .unwrap();
    assert_eq!(get(&w, 1).await.effective, policy(None, Some(2 * GIB)));
    set(&w, &w.bob, rule(Some(1), false, None, None))
        .await
        .unwrap();
    let r = get(&w, 1).await;
    assert_eq!(r.member, None, "neither limit clears the rule");
    assert_eq!(r.effective, policy(None, Some(2 * GIB + 1)));
    // … but never past the forced cap.
    set(&w, &w.tok, rule(Some(1), true, None, Some(5 * GIB)))
        .await
        .unwrap();
    assert_eq!(get(&w, 1).await.effective, policy(None, Some(3 * GIB)));
    // The admin's fs rule applies where its topic rule sets nothing.
    set(
        &w,
        &w.tok,
        rule(None, true, Some(30 * 86_400), Some(2 * GIB)),
    )
    .await
    .unwrap();
    let r = get(&w, 1).await;
    assert_eq!(r.effective, policy(Some(30 * 86_400), Some(3 * GIB)));
    assert_eq!(r.admin_fs, Some(policy(Some(30 * 86_400), Some(2 * GIB))));
    assert_eq!(
        get(&w, 2).await.effective,
        policy(Some(30 * 86_400), Some(2 * GIB))
    );

    // Who may set what.
    let refused = [
        // An admin rule by a member.
        (
            set(&w, &w.bob, rule(Some(1), true, None, Some(10))).await,
            403,
        ),
        (set(&w, &w.bob, rule(None, true, None, Some(10))).await, 403),
        // A member rule needs a topic.
        (
            set(&w, &w.bob, rule(None, false, None, Some(10))).await,
            400,
        ),
        // 0 is refused.
        (
            set(&w, &w.bob, rule(Some(1), false, Some(0), None)).await,
            400,
        ),
        (set(&w, &w.tok, rule(None, true, None, Some(0))).await, 400),
    ];
    for (i, (r, status)) in refused.into_iter().enumerate() {
        assert_eq!(code(r).0, status, "case {i}");
    }
    // Without `append` on the topic.
    let carol = User::new(3);
    let h = &w.h;
    let admin = User::new(1);
    let bob = User::new(2);
    let members = [&admin, &bob, &carol];
    let mut grants = vec![];
    for u in [&admin, &bob] {
        grants.push(fs_grant(u, 1, &["read", "write"]));
        grants.push(topic_grant(u, 1, &[], &["read", "append", "consume"]));
    }
    grants.push(fs_grant(&carol, 1, &["read"]));
    grants.push(topic_grant(&carol, 1, &[], &["read"]));
    let (signed, _) = signed_acl(&admin, 2, Some(&w.doc), &[&admin], &members, grants, vec![]);
    h.put_acl(signed, None).await.unwrap();
    let carol = h.sign_in(&carol).await.unwrap();
    assert_eq!(
        code(set(&w, &carol, rule(Some(1), false, None, Some(10))).await).0,
        403
    );
    // Reading the rule needs `read`, which she has; trimming is for admins.
    let _: Retention = h
        .call(
            "/v1/log/retention/get",
            Some(&carol),
            &RetentionGet {
                fs: 1,
                topic: topic(1),
            },
        )
        .await
        .unwrap();
    assert_eq!(code(trim(&w, &w.bob, 1, None, false).await).0, 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_size_cap_trims_the_oldest_and_everything_they_indexed() {
    let w = world().await;
    let q0 = counter(&w, keys::quota(1, "bytes")).await;
    let offs = publish(&w, 1, 0, 10, |i| Some(key(1 + i % 2))).await;
    assert_eq!(
        counter(&w, keys::topic_bytes(1, &topic(1))).await,
        10 * COUNTED as i64
    );
    assert_eq!(get(&w, 1).await.bytes, 10 * COUNTED);
    // Keep at most 5 events' worth.
    set(
        &w,
        &w.bob,
        rule(Some(1), false, None, Some(5 * COUNTED + 10)),
    )
    .await
    .unwrap();
    // Another topic, under its cap, is left alone.
    publish(&w, 2, 50, 3, |_| None).await;
    assert_eq!(sweep(&w.h.server.state).await, 5);
    assert_eq!(kept(&w, 1).await, [5, 6, 7, 8, 9]);
    assert_eq!(kept(&w, 2).await, [50, 51, 52]);
    let r = get(&w, 1).await;
    assert_eq!(r.bytes, 5 * COUNTED);
    assert_eq!(r.trimmed_to.as_deref(), Some(&offs[4][..]));
    // The indexes and counters went with them.
    assert_eq!(count(&w, keys::log_prefix(1, &topic(1)).finish()).await, 5);
    assert_eq!(
        count(&w, keys::lk_prefix(1, &topic(1), &key(1)).finish()).await,
        2
    );
    assert_eq!(
        count(&w, keys::lk_prefix(1, &topic(1), &key(2)).finish()).await,
        3
    );
    assert_eq!(count(&w, keys::gl_prefix(1).finish()).await, 5 + 3);
    assert_eq!(
        counter(&w, keys::quota(1, "bytes")).await - q0,
        (5 + 3) * COUNTED as i64,
        "the fs quota counter moved down"
    );
    // Nothing more to do.
    assert_eq!(sweep(&w.h.server.state).await, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn reads_below_trimmed_to_are_told() {
    let w = world().await;
    let offs = publish(&w, 1, 0, 6, |_| None).await;
    let t = trim(&w, &w.tok, 1, Some(offs[3].clone()), false)
        .await
        .unwrap();
    assert_eq!((t.trimmed, t.passed.len()), (3, 0));
    assert_eq!(t.trimmed_to.as_deref(), Some(&offs[2][..]));
    // After an offset below trimmed_to: 410, with trimmed_to.
    let (status, e) = read(&w, 1, Some(offs[1].clone())).await.unwrap_err();
    assert_eq!((status, e.code.as_str()), (410, "retained"));
    assert_eq!(e.trimmed_to.as_deref(), Some(&offs[2][..]));
    // From trimmed_to, or from the start, nothing is missed.
    let from: Vec<u8> = read(&w, 1, Some(offs[2].clone()))
        .await
        .unwrap()
        .events
        .iter()
        .map(|e| e.envelope[0])
        .collect();
    assert_eq!(from, [3, 4, 5]);
    assert_eq!(kept(&w, 1).await, [3, 4, 5]);
    // A subscription from below it ends with `retained`.
    let mut ws = connect(&w.h, &w.tok).await;
    send(
        &mut ws,
        &Frame::Sub {
            id: 7,
            fs: 1,
            topic: Some(topic(1)),
            prefix: None,
            after: Some(offs[0].clone()),
        },
    )
    .await;
    assert_eq!(
        recv(&mut ws).await,
        Frame::Ok {
            id: Some(7),
            conn: None
        }
    );
    match recv(&mut ws).await {
        Frame::Err {
            id: Some(7),
            code,
            trimmed_to,
            ..
        } => {
            assert_eq!(code, "retained");
            assert_eq!(trimmed_to.as_deref(), Some(&offs[2][..]));
        }
        f => panic!("{f:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_age_cap_trims_by_the_version_clock() {
    let w = world().await;
    set(&w, &w.tok, rule(None, true, Some(1), None))
        .await
        .unwrap();
    publish(&w, 1, 0, 3, |_| None).await;
    // Not old yet.
    assert_eq!(sweep(&w.h.server.state).await, 0);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    publish(&w, 1, 3, 2, |_| None).await;
    assert_eq!(sweep(&w.h.server.state).await, 3);
    assert_eq!(kept(&w, 1).await, [3, 4]);
}

fn group(name: &[u8], t: u8, mode: Mode) -> GroupDef {
    GroupDef {
        fs: 1,
        group: name.to_vec(),
        topic: topic(t),
        mode,
        partitions: (mode == Mode::Partitioned).then_some(2),
        key_token: (mode == Mode::SingleKey).then(|| key(1)),
        max_inflight: None,
        max_attempts: None,
        on_poison: None,
        start: None,
    }
}

async fn create(w: &World, g: &GroupDef) {
    let _: GroupCreated =
        w.h.call("/v1/consume/groups", Some(&w.tok), g)
            .await
            .unwrap();
}

async fn next(w: &World, name: &[u8], partition: Option<u32>, token: Option<u64>) -> Deliveries {
    w.h.call(
        "/v1/consume/next",
        Some(&w.tok),
        &NextRequest {
            fs: 1,
            group: name.to_vec(),
            partition,
            token,
            limit: Some(10),
            wait_ms: None,
        },
    )
    .await
    .unwrap()
}

async fn lease(w: &World, name: &[u8], partition: Option<u32>) -> u64 {
    let l: Lease =
        w.h.call(
            "/v1/consume/lease",
            Some(&w.tok),
            &LeaseRequest {
                fs: 1,
                group: name.to_vec(),
                partition,
                token: None,
                ttl_ms: None,
            },
        )
        .await
        .unwrap();
    l.token
}

async fn ack(w: &World, name: &[u8], d: &Delivery, partition: Option<u32>, per_key: bool) {
    let c = Commit {
        commit_id: cid(200),
        consume: vec![Consume {
            fs: 1,
            group: name.to_vec(),
            partition,
            key_token: if per_key { d.key_token.clone() } else { None },
            from: d.from.clone(),
            to: d.offset.clone(),
            token: d.token,
        }],
        ..Default::default()
    };
    let _: CommitResult = w.h.call("/v1/commit", Some(&w.tok), &c).await.unwrap();
}

/// Consume `n` events of a lease-mode group (one partition).
async fn consume(w: &World, name: &[u8], partition: Option<u32>, n: usize) -> Vec<u8> {
    let token = lease(w, name, partition).await;
    let mut got = Vec::new();
    for _ in 0..n {
        let d = next(w, name, partition, Some(token)).await;
        let e = &d.events[0];
        got.push(e.envelope[0]);
        ack(w, name, e, partition, false).await;
    }
    got
}

/// Everything goes but what a group still needs.
fn trim_all() -> RetentionSet {
    rule(Some(1), false, None, Some(1))
}

#[tokio::test(flavor = "multi_thread")]
async fn lagging_groups_hold_the_floor() {
    // sequential: the first event after its cursor.
    let w = world().await;
    create(&w, &group(b"seq", 1, Mode::Sequential)).await;
    publish(&w, 1, 0, 8, |_| None).await;
    assert_eq!(consume(&w, b"seq", None, 3).await, [0, 1, 2]);
    set(&w, &w.bob, trim_all()).await.unwrap();
    assert_eq!(sweep(&w.h.server.state).await, 3);
    assert_eq!(kept(&w, 1).await, [3, 4, 5, 6, 7]);

    // single_key: only its key's events count.
    let w = world().await;
    create(&w, &group(b"one", 1, Mode::SingleKey)).await;
    // 0, 1 key 2; 2, 3 key 1; 4 key 2; 5 key 1.
    publish(&w, 1, 0, 6, |i| {
        Some(key(if [2, 3, 5].contains(&i) { 1 } else { 2 }))
    })
    .await;
    assert_eq!(consume(&w, b"one", None, 1).await, [2]);
    set(&w, &w.bob, trim_all()).await.unwrap();
    sweep(&w.h.server.state).await;
    assert_eq!(kept(&w, 1).await, [3, 4, 5]);

    // per_key: the oldest entry of its ready list.
    let w = world().await;
    create(&w, &group(b"pk", 1, Mode::PerKey)).await;
    // Even events key 1, odd ones key 2.
    publish(&w, 1, 0, 8, |i| Some(key(1 + i % 2))).await;
    let d = next(&w, b"pk", None, None).await;
    assert_eq!(
        d.events.iter().map(|e| e.envelope[0]).collect::<Vec<_>>(),
        [0, 1]
    );
    for e in &d.events {
        ack(&w, b"pk", e, None, true).await;
    }
    // Key 1's next is 2, key 2's is 3.
    set(&w, &w.bob, trim_all()).await.unwrap();
    assert_eq!(sweep(&w.h.server.state).await, 2);
    assert_eq!(kept(&w, 1).await, [2, 3, 4, 5, 6, 7]);

    // partitioned: each partition's next event; an idle partition holds
    // nothing back, before and after the group's partition index starts.
    let w = world().await;
    // Key 2 is partition 0 of 2; partition 1 gets nothing.
    publish(&w, 1, 0, 4, |_| Some(key(2))).await;
    create(&w, &group(b"parts", 1, Mode::Partitioned)).await;
    publish(&w, 1, 4, 4, |_| Some(key(2))).await;
    assert_eq!(consume(&w, b"parts", Some(0), 6).await, [0, 1, 2, 3, 4, 5]);
    set(&w, &w.bob, trim_all()).await.unwrap();
    assert_eq!(sweep(&w.h.server.state).await, 6);
    assert_eq!(kept(&w, 1).await, [6, 7]);
    let lp = keys::partition_index(1, b"parts", 0).finish();
    assert_eq!(count(&w, lp).await, 2, "the partition index went with them");

    // broadcast: keeps no cursor, holds nothing.
    let w = world().await;
    create(&w, &group(b"all", 1, Mode::Broadcast)).await;
    publish(&w, 1, 0, 4, |_| None).await;
    set(&w, &w.bob, trim_all()).await.unwrap();
    assert_eq!(sweep(&w.h.server.state).await, 4);
    assert_eq!(kept(&w, 1).await, Vec::<u8>::new());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forced_trim_passes_the_floor_and_the_groups_continue() {
    let w = world().await;
    for (name, mode) in [
        (&b"seq"[..], Mode::Sequential),
        (b"pk", Mode::PerKey),
        (b"parts", Mode::Partitioned),
    ] {
        create(&w, &group(name, 1, mode)).await;
    }
    // Even events key 1 (partition 1), odd ones key 2 (partition 0).
    let offs = publish(&w, 1, 0, 6, |i| Some(key(1 + i % 2))).await;
    // Per_key has two claims out.
    let claimed = next(&w, b"pk", None, None).await;
    assert_eq!(claimed.events.len(), 2);
    let q0 = counter(&w, keys::quota(1, "bytes")).await;
    // Without force, the floor stops it at once.
    let t = trim(&w, &w.tok, 1, Some(offs[3].clone()), false)
        .await
        .unwrap();
    assert_eq!((t.trimmed, t.trimmed_to), (0, None));
    // With force, it passes every group.
    let t = trim(&w, &w.tok, 1, Some(offs[3].clone()), true)
        .await
        .unwrap();
    assert_eq!(t.trimmed, 3);
    assert_eq!(t.trimmed_to.as_deref(), Some(&offs[2][..]));
    let mut passed: Vec<Vec<u8>> = t.passed.into_iter().map(|b| b.into_vec()).collect();
    passed.sort();
    assert_eq!(passed, [b"parts".to_vec(), b"pk".to_vec(), b"seq".to_vec()]);
    assert_eq!(kept(&w, 1).await, [3, 4, 5]);
    assert_eq!(
        counter(&w, keys::quota(1, "bytes")).await - q0,
        -3 * COUNTED as i64
    );
    assert_eq!(
        counter(&w, keys::topic_bytes(1, &topic(1))).await,
        3 * COUNTED as i64
    );
    for p in [0, 1] {
        let lp = keys::partition_index(1, b"parts", p).finish();
        assert_eq!(
            count(&w, lp).await,
            if p == 0 { 2 } else { 1 },
            "partition {p}"
        );
    }
    assert_eq!(count(&w, keys::gl_prefix(1).finish()).await, 3);
    // The cursor reports it.
    let cur: Cursor =
        w.h.call(
            "/v1/consume/cursor",
            Some(&w.tok),
            &GroupRef {
                fs: 1,
                group: b"seq".to_vec(),
                partition: None,
                key_token: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(cur.trimmed_to.as_deref(), Some(&offs[2][..]));
    // Each group continues from the oldest kept event.
    assert_eq!(consume(&w, b"seq", None, 3).await, [3, 4, 5]);
    assert_eq!(consume(&w, b"parts", Some(1), 1).await, [4]);
    assert_eq!(consume(&w, b"parts", Some(0), 2).await, [3, 5]);
    // The old claims were dropped; each key moved to its next kept event.
    let d = next(&w, b"pk", None, None).await;
    assert_eq!(
        d.events.iter().map(|e| e.envelope[0]).collect::<Vec<_>>(),
        [3, 4]
    );
    for e in &d.events {
        ack(&w, b"pk", e, None, true).await;
    }
    let d = next(&w, b"pk", None, None).await;
    assert_eq!(
        d.events.iter().map(|e| e.envelope[0]).collect::<Vec<_>>(),
        [5]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn sweeps_at_once_remove_each_event_once() {
    let w = world().await;
    publish(&w, 1, 0, 40, |i| Some(key(1 + i % 2))).await;
    let q0 = counter(&w, keys::quota(1, "bytes")).await;
    set(&w, &w.bob, rule(Some(1), false, None, Some(10 * COUNTED)))
        .await
        .unwrap();
    let st = w.h.server.state.clone();
    // A second node on FoundationDB; on the embedded store, a second sweep
    // on the same one.
    let peer = if on_fdb() {
        Some(w.h.peer().await)
    } else {
        None
    };
    let other = peer.as_ref().map_or(st.clone(), |p| p.server.state.clone());
    let (a, b, c) = tokio::join!(sweep(&st), sweep(&other), sweep(&st));
    assert_eq!(a + b + c, 30, "each event removed once");
    assert_eq!(kept(&w, 1).await, (30..40).collect::<Vec<u8>>());
    assert_eq!(
        counter(&w, keys::topic_bytes(1, &topic(1))).await,
        10 * COUNTED as i64
    );
    assert_eq!(
        counter(&w, keys::quota(1, "bytes")).await - q0,
        -30 * COUNTED as i64
    );
    assert_eq!(count(&w, keys::gl_prefix(1).finish()).await, 10);
}

/// Set, raise or release (no offset) hold `name` on topic `t`, in a commit.
async fn hold(
    w: &World,
    tok: &[u8],
    t: u8,
    name: u8,
    offset: Option<Vec<u8>>,
    id: u8,
) -> R<CommitResult> {
    let c = Commit {
        commit_id: cid(200u8.wrapping_add(id)),
        holds: vec![Hold {
            fs: 1,
            topic: topic(t),
            name: vec![name; 16],
            offset,
        }],
        ..Default::default()
    };
    w.h.call("/v1/commit", Some(tok), &c).await
}

fn hold_of(r: &Retention, name: u8) -> Option<Vec<u8>> {
    r.holds
        .iter()
        .find(|h| h.name == vec![name; 16])
        .map(|h| h.offset.clone())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hold_keeps_what_follows_it_and_only_moves_forward() {
    let w = world().await;
    let at = publish(&w, 1, 0, 8, |_| None).await;
    // Held from the start: nothing goes.
    hold(&w, &w.bob, 1, 7, Some(vec![0; 12]), 0).await.unwrap();
    set(&w, &w.bob, trim_all()).await.unwrap();
    assert_eq!(sweep(&w.h.server.state).await, 0);
    assert_eq!(kept(&w, 1).await, [0, 1, 2, 3, 4, 5, 6, 7]);
    // Moved to event 2: events up to it go.
    hold(&w, &w.bob, 1, 7, Some(at[2].clone()), 1)
        .await
        .unwrap();
    assert_eq!(sweep(&w.h.server.state).await, 3);
    assert_eq!(kept(&w, 1).await, [3, 4, 5, 6, 7]);
    // Never back: an older offset leaves it at 2.
    hold(&w, &w.bob, 1, 7, Some(at[0].clone()), 2)
        .await
        .unwrap();
    assert_eq!(hold_of(&get(&w, 1).await, 7), Some(at[2].clone()));
    // A second hold at 4 and the first moved to 6: the older one counts.
    hold(&w, &w.bob, 1, 8, Some(at[4].clone()), 3)
        .await
        .unwrap();
    hold(&w, &w.bob, 1, 7, Some(at[6].clone()), 4)
        .await
        .unwrap();
    assert_eq!(sweep(&w.h.server.state).await, 2);
    assert_eq!(kept(&w, 1).await, [5, 6, 7]);
    // Released: the rule alone applies.
    hold(&w, &w.bob, 1, 8, None, 5).await.unwrap();
    assert_eq!(sweep(&w.h.server.state).await, 2);
    assert_eq!(kept(&w, 1).await, [7]);
    assert_eq!(hold_of(&get(&w, 1).await, 8), None);

    // At most 16 a topic.
    for n in 0..15u8 {
        hold(&w, &w.bob, 2, n, Some(vec![0; 12]), 10 + n)
            .await
            .unwrap();
    }
    hold(&w, &w.bob, 2, 15, Some(vec![0; 12]), 30)
        .await
        .unwrap();
    assert_eq!(
        code(hold(&w, &w.bob, 2, 16, Some(vec![0; 12]), 31).await),
        (429, "quota".into())
    );
    // Moving one it has is fine.
    hold(&w, &w.bob, 2, 3, Some(at[1].clone()), 32)
        .await
        .unwrap();
    // Bad shapes.
    let bad = Commit {
        commit_id: cid(240),
        holds: vec![Hold {
            fs: 1,
            topic: topic(2),
            name: vec![1; 15],
            offset: None,
        }],
        ..Default::default()
    };
    assert_eq!(
        code(
            w.h.call::<_, CommitResult>("/v1/commit", Some(&w.tok), &bad)
                .await
        )
        .0,
        400
    );

    // A hold needs topic `append`: carol has only `read`.
    let carol = User::new(3);
    let (admin, bob) = (User::new(1), User::new(2));
    let mut grants = vec![];
    for u in [&admin, &bob] {
        grants.push(fs_grant(u, 1, &["read", "write"]));
        grants.push(topic_grant(u, 1, &[], &["read", "append", "consume"]));
    }
    grants.push(fs_grant(&carol, 1, &["read"]));
    grants.push(topic_grant(&carol, 1, &[], &["read"]));
    let members = [&admin, &bob, &carol];
    let (signed, _) = signed_acl(&admin, 2, Some(&w.doc), &[&admin], &members, grants, vec![]);
    w.h.put_acl(signed, None).await.unwrap();
    let carol = w.h.sign_in(&carol).await.unwrap();
    assert_eq!(
        code(hold(&w, &carol, 1, 9, Some(vec![0; 12]), 41).await).0,
        403
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_forced_trim_passes_a_hold_and_names_it() {
    let w = world().await;
    let at = publish(&w, 1, 0, 6, |_| None).await;
    hold(&w, &w.bob, 1, 7, Some(at[1].clone()), 0)
        .await
        .unwrap();
    // Without force: to the hold.
    let r = trim(&w, &w.tok, 1, Some(at[4].clone()), false)
        .await
        .unwrap();
    assert_eq!((r.trimmed, r.passed_holds.len()), (2, 0));
    // Forced: past it, and named.
    let r = trim(&w, &w.tok, 1, Some(at[4].clone()), true)
        .await
        .unwrap();
    assert_eq!(r.trimmed, 2);
    assert_eq!(r.passed_holds, [ByteBuf::from(vec![7u8; 16])]);
    assert_eq!(kept(&w, 1).await, [4, 5]);
    // The hold stays where it was; readers after it are told.
    assert_eq!(hold_of(&get(&w, 1).await, 7), Some(at[1].clone()));
    let (s, e) = read(&w, 1, Some(at[1].clone())).await.unwrap_err();
    assert_eq!((s, e.code.as_str()), (410, "retained"));
}
