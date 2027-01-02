//! Sign-in method 8, account recovery keys (spec/auth.md §16, api.md
//! §3.17–3.19).

mod common;

use common::*;
use zen_core::pwkey::session_message;
use zen_core::recovery::RecoveryKey;
use zen_core::rng::OsRng;
use zen_core::sig::issue_device_cert;
use zen_proto::*;

type R<T> = Result<T, ApiErr>;

fn code<T: std::fmt::Debug>(r: R<T>) -> (u16, String) {
    let (s, e) = r.expect_err("expected an error");
    (s, e.code)
}

/// A fresh key for `u`: its device certificate and the sealed identity.
fn new_key(u: &User) -> (RecoveryKey, RecoverySet) {
    let k = RecoveryKey::generate(&mut OsRng).unwrap();
    let cert = issue_device_cert(&u.id, &k.device().public(), 1_700_000_000).unwrap();
    let sealed = k.seal_identity(&u.id, &mut OsRng).unwrap().to_vec();
    (k, RecoverySet { cert, sealed })
}

async fn set(h: &Harness, tok: &[u8], req: &RecoverySet) -> R<RecoverySetResult> {
    h.call("/v1/auth/recovery/set", Some(tok), req).await
}

/// Sign in with `k`, signing with `purpose`.
async fn sign_in_as(h: &Harness, k: &RecoveryKey, purpose: &str) -> R<Session> {
    let c: Challenge = h.call("/v1/auth/challenge", None, &Empty {}).await?;
    let origin = h.origin();
    let sig = k
        .device()
        .signing()
        .sign(purpose, &session_message(&c.challenge, &origin))
        .unwrap();
    h.call(
        "/v1/auth/recovery/session",
        None,
        &RecoverySessionRequest {
            device: k.device_fp().to_vec(),
            challenge: c.challenge,
            origin,
            sig,
        },
    )
    .await
}

async fn sign_in(h: &Harness, k: &RecoveryKey) -> R<Session> {
    sign_in_as(h, k, zen_core::labels::SIG_RECOVERY_SESSION).await
}

async fn grv(h: &Harness, tok: &[u8]) -> R<ReadVersion> {
    h.call("/v1/grv", Some(tok), &Empty {}).await
}

#[tokio::test(flavor = "multi_thread")]
async fn recover_with_the_key_alone() {
    let h = Harness::start().await;
    let (admin, bob) = (User::new(1), User::new(2));
    let doc1 = h.claim(&admin, &[&bob]).await;
    let info: Info = h.get("/v1/info").await;
    let auth = info.auth.unwrap();
    assert!(auth.methods.contains(&"recovery_key".to_string()));
    assert_ne!(auth.default.as_deref(), Some("recovery_key"));

    let bob_tok = h.sign_in(&bob).await.unwrap();
    let (k, req) = new_key(&bob);
    // Not set up yet: 401, and no sealed identity to fetch.
    assert_eq!(code(sign_in(&h, &k).await), (401, "unauthorized".into()));
    let r: R<RecoveryIdentity> = h
        .call("/v1/auth/recovery/identity", Some(&bob_tok), &Empty {})
        .await;
    assert_eq!(code(r), (404, "not_found".into()));

    let got = set(&h, &bob_tok, &req).await.unwrap();
    assert_eq!(got.id, k.device_fp().to_vec());
    assert_eq!(got.replaced, None);
    // The device is registered under bob.
    let devs: DeviceList = h
        .call(
            "/v1/devices/get",
            Some(&bob_tok),
            &DevicesGet {
                devices: vec![ByteBuf::from(k.device_fp().to_vec())],
            },
        )
        .await
        .unwrap();
    assert_eq!(devs.devices.len(), 1);
    assert_eq!(devs.devices[0].user, bob.fp());
    // Listed as a credential, with nothing secret.
    let creds: Credentials = h
        .call(
            "/v1/auth/credentials/list",
            Some(&bob_tok),
            &CredentialsList { user: None },
        )
        .await
        .unwrap();
    assert!(
        creds
            .credentials
            .iter()
            .any(|c| c.method == "recovery_key" && c.id == k.device_fp().to_vec())
    );

    // Sign in with the key alone: a session of bob, with the sealed seed.
    let s = sign_in(&h, &k).await.unwrap();
    assert_eq!(s.user_fp, bob.fp());
    assert_eq!(s.device_fp, k.device_fp().to_vec());
    assert_eq!(s.method.as_deref(), Some("recovery_key"));
    let sealed = s.sealed_identity.clone().unwrap();
    let back = k
        .open_identity(&sealed, &bob.fp().try_into().unwrap())
        .unwrap();
    assert_eq!(back.public(), bob.id.public());
    grv(&h, &s.token).await.unwrap();
    // The session is interactive: it fetches the sealed seed again.
    let again: RecoveryIdentity = h
        .call("/v1/auth/recovery/identity", Some(&s.token), &Empty {})
        .await
        .unwrap();
    assert_eq!(again.sealed, sealed);
    assert_eq!(again.device, k.device_fp().to_vec());

    // A device-session or password-session signature never verifies here.
    for p in [
        zen_core::labels::SIG_SESSION,
        zen_core::labels::SIG_PASSWORD_SESSION,
    ] {
        assert_eq!(code(sign_in_as(&h, &k, p).await).0, 401, "{p}");
    }
    // An unknown key, and a malformed device id.
    let (other, _) = new_key(&bob);
    assert_eq!(code(sign_in(&h, &other).await).0, 401);
    let c: Challenge = h.call("/v1/auth/challenge", None, &Empty {}).await.unwrap();
    let r: R<Session> = h
        .call(
            "/v1/auth/recovery/session",
            None,
            &RecoverySessionRequest {
                device: vec![1; 5],
                challenge: c.challenge,
                origin: h.origin(),
                sig: vec![],
            },
        )
        .await;
    assert_eq!(code(r).0, 401);

    // Replacing the key ends the old one and its sessions.
    let (k2, req2) = new_key(&bob);
    let got2 = set(&h, &s.token, &req2).await.unwrap();
    assert_eq!(got2.replaced, Some(k.device_fp().to_vec()));
    assert_eq!(code(grv(&h, &s.token).await).0, 401);
    assert_eq!(code(sign_in(&h, &k).await).0, 401);
    let s2 = sign_in(&h, &k2).await.unwrap();
    // Setting up the same device again replaces nothing.
    let got3 = set(&h, &s2.token, &req2).await.unwrap();
    assert_eq!(got3.replaced, None);
    grv(&h, &s2.token).await.unwrap();

    // Removing the credential ends its sessions.
    let _: Empty = h
        .call(
            "/v1/auth/credentials/remove",
            Some(&bob_tok),
            &CredentialId {
                id: k2.device_fp().to_vec(),
            },
        )
        .await
        .unwrap();
    assert_eq!(code(grv(&h, &s2.token).await).0, 401);
    assert_eq!(code(sign_in(&h, &k2).await).0, 401);

    // Leaving the ACL deletes the credential: the key no longer signs in.
    let (k3, req3) = new_key(&bob);
    set(&h, &bob_tok, &req3).await.unwrap();
    let s3 = sign_in(&h, &k3).await.unwrap();
    let (v2, _) = signed_acl(&admin, 2, Some(&doc1), &[&admin], &[&admin], vec![], vec![]);
    h.put_acl(v2, None).await.unwrap();
    assert_eq!(code(grv(&h, &s3.token).await).0, 401);
    assert_eq!(code(sign_in(&h, &k3).await).0, 401);
}

#[tokio::test(flavor = "multi_thread")]
async fn set_checks_the_certificate_and_the_caller() {
    let h = Harness::start_with(|c| c.auth.api_tokens = true).await;
    let (admin, bob) = (User::new(1), User::new(2));
    h.claim(&admin, &[&bob]).await;
    let admin_tok = h.sign_in(&admin).await.unwrap();
    let bob_tok = h.sign_in(&bob).await.unwrap();

    // A certificate from another member: even an admin can't set it up
    // for bob, nor for themselves.
    let (_, bobs) = new_key(&bob);
    assert_eq!(
        code(set(&h, &admin_tok, &bobs).await),
        (400, "bad_request".into())
    );
    // A sealed identity of the wrong size.
    let (_, mut short) = new_key(&bob);
    short.sealed.pop();
    assert_eq!(code(set(&h, &bob_tok, &short).await).0, 400);
    // A device already registered to another user.
    let (kb, reqb) = new_key(&bob);
    let cert_a = issue_device_cert(&admin.id, &kb.device().public(), 1_700_000_000).unwrap();
    set(&h, &bob_tok, &reqb).await.unwrap();
    let r = set(
        &h,
        &admin_tok,
        &RecoverySet {
            cert: cert_a,
            sealed: reqb.sealed.clone(),
        },
    )
    .await;
    assert_eq!(code(r), (409, "conflict".into()));

    // An API token is not interactive.
    let tok: ApiToken = h
        .call(
            "/v1/auth/tokens/create",
            Some(&admin_tok),
            &ApiTokenCreate {
                user: bob.fp(),
                label: None,
                expires_unix: None,
                scope: None,
            },
        )
        .await
        .unwrap();
    let url = format!("{}/v1/auth/recovery/set", h.base);
    for path in ["set", "identity"] {
        let url = url.replace("set", path);
        let body = if path == "set" {
            to_cbor(&new_key(&bob).1)
        } else {
            to_cbor(&Empty {})
        };
        let resp = h
            .http
            .post(&url)
            .header("authorization", format!("Bearer {}", tok.token))
            .header("content-type", "application/cbor")
            .body(body)
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 403, "{path}");
    }
    // No session at all.
    let r: R<RecoverySetResult> = h
        .call("/v1/auth/recovery/set", None, &new_key(&bob).1)
        .await;
    assert_eq!(code(r).0, 401);
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_recovery_sign_ins_lock_the_address() {
    let h = Harness::start_with(|c| {
        c.auth.password_max_failures = 3;
        c.auth.password_lockout_secs = 2;
    })
    .await;
    let admin = User::new(1);
    h.claim(&admin, &[]).await;
    let tok = h.sign_in(&admin).await.unwrap();
    let (k, req) = new_key(&admin);
    set(&h, &tok, &req).await.unwrap();
    let (wrong, _) = new_key(&admin);
    for _ in 0..3 {
        assert_eq!(code(sign_in(&h, &wrong).await).0, 401);
    }
    // Locked for every key from this address, the right one too.
    assert_eq!(code(sign_in(&h, &k).await), (429, "quota".into()));
    // Other methods are unaffected.
    h.sign_in(&admin).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
    sign_in(&h, &k).await.unwrap();
    // A success clears the count.
    for _ in 0..2 {
        assert_eq!(code(sign_in(&h, &wrong).await).0, 401);
    }
    sign_in(&h, &k).await.unwrap();
    for _ in 0..2 {
        assert_eq!(code(sign_in(&h, &wrong).await).0, 401);
    }
    sign_in(&h, &k).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn recovery_keys_can_be_turned_off() {
    let h = Harness::start_with(|c| c.auth.recovery_keys = false).await;
    let admin = User::new(1);
    h.claim(&admin, &[]).await;
    let tok = h.sign_in(&admin).await.unwrap();
    let off = (403, "method_disabled".to_string());
    let (k, req) = new_key(&admin);
    assert_eq!(code(set(&h, &tok, &req).await), off);
    assert_eq!(code(sign_in(&h, &k).await), off);
    let r: R<RecoveryIdentity> = h
        .call("/v1/auth/recovery/identity", Some(&tok), &Empty {})
        .await;
    assert_eq!(code(r), off);
    let auth = h.get::<Info>("/v1/info").await.auth.unwrap();
    assert!(!auth.methods.contains(&"recovery_key".to_string()));
}
