//! Sign-in method 8, account recovery keys (auth.md §16): setting up a key,
//! signing in with it, and returning the sealed identity.
//!
//! The recovery key derives a recovery device (formats.md §7.7), registered
//! under its member like any device, and a key sealing the member's
//! identity seed. The server stores the device's public identity and the
//! sealed seed, as a credential whose id is the device's fingerprint.

use crate::acl::Fp;
use crate::auth::{Caller, Signed, check_challenge, issue_session};
use crate::cbor::Cbor;
use crate::cred::{self, CredRecord};
use crate::error::*;
use crate::ids::unix_now;
use crate::mtls::Conn;
use crate::origin::SignedOrigin;
use crate::state::Shared;
use crate::txn::txn_loop;
use axum::extract::State;
use axum::http::HeaderMap;
use zen_core::labels;
use zen_core::pwkey::session_message;
use zen_core::recovery::SEALED_LEN;
use zen_core::sig::{PublicIdentity, verify_device_cert};
use zen_proto::{
    AuthMethod, ByteBuf, Empty, RecoveryIdentity, RecoverySessionRequest, RecoverySet,
    RecoverySetResult, Session,
};

const METHOD: AuthMethod = AuthMethod::RecoveryKey;

/// `POST /v1/auth/recovery/set`: set up or replace the caller's recovery
/// key. Registers the recovery device and stores the credential, deleting
/// the previous one, in one transaction (auth.md §16.1).
pub async fn set(
    State(st): State<Shared>,
    caller: Caller,
    Cbor(req): Cbor<RecoverySet>,
) -> ApiResult<Cbor<RecoverySetResult>> {
    st.require_method(METHOD)?;
    caller.require_interactive()?;
    if req.sealed.len() != SEALED_LEN {
        return Err(bad_request("sealed must be 72 bytes"));
    }
    let user = caller.user;
    let member = caller
        .acl
        .members
        .get(&user)
        .ok_or_else(|| forbidden("not a member"))?;
    let (device, _) = verify_device_cert(&member.identity, &req.cert)
        .map_err(|_| bad_request("the certificate doesn't verify against the caller's identity"))?;
    let dev = device.fingerprint();
    let rec = CredRecord {
        method: METHOD.id(),
        created_unix: unix_now(),
        identity: Some(ByteBuf::from(device.signing().encode())),
        sealed_identity: Some(ByteBuf::from(req.sealed.clone())),
        ..Default::default()
    };
    let (old, _) = txn_loop!(st.store, None, |t| {
        let creds = cred::list(&mut t, &user).await?;
        // One recovery credential per user: this one replaces it.
        let old: Vec<(Fp, CredRecord)> = creds
            .iter()
            .filter(|(_, r)| r.method() == Some(METHOD))
            .cloned()
            .collect();
        if creds.len() - old.len() >= cred::MAX_PER_USER {
            return Err(quota("too many credentials"));
        }
        crate::integrity::register_in(&mut t, &user, &dev, &req.cert).await?;
        for (oid, r) in &old {
            cred::delete(&mut t, &user, oid, r).await?;
        }
        cred::put(&mut t, &user, &dev, &rec);
        Ok(old.into_iter().map(|(id, _)| id).collect::<Vec<_>>())
    })?;
    for oid in old.iter().filter(|o| **o != dev) {
        cred::evict(&st, &user, oid);
    }
    let replaced = old.iter().find(|o| **o != dev).map(|o| o.to_vec());
    tracing::info!(id = %cred::hex(&dev), replaced = replaced.is_some(), "recovery key set");
    Ok(Cbor(RecoverySetResult {
        id: dev.to_vec(),
        replaced,
    }))
}

/// The limiter's key for a connection: a hash of the client's address
/// (auth.md §16.3). Without a recorded peer, every such request shares one.
fn address_key(conn: &Conn) -> [u8; 32] {
    let ip = conn.0.as_ref().map(|p| p.addr.ip().to_string());
    let mut h = blake3::Hasher::new_derive_key("zen-serve 2026 recovery limiter address");
    h.update(ip.as_deref().unwrap_or("").as_bytes());
    *h.finalize().as_bytes()
}

/// `POST /v1/auth/recovery/session`: sign in with a recovery key. Every
/// credential failure gets the same 401 and counts towards the address's
/// lock (auth.md §16.2, §16.3).
pub async fn session(
    State(st): State<Shared>,
    conn: Conn,
    headers: HeaderMap,
    Cbor(req): Cbor<RecoverySessionRequest>,
) -> ApiResult<Cbor<Session>> {
    st.require_method(METHOD)?;
    let addr = address_key(&conn);
    st.pw_limiter.check(METHOD, &addr)?;
    let challenge = check_challenge(&st, &req.challenge)?;
    let origin = SignedOrigin::new(&headers, &req.origin)?;
    // Every way of failing from here on looks the same and counts.
    let found = match <Fp>::try_from(req.device.as_slice()) {
        Ok(dev) => {
            let (found, _) = txn_loop!(st.store, None, |t| {
                Ok(match cred::owner(&mut t, &dev).await? {
                    Some(user) => cred::get(&mut t, &user, &dev)
                        .await?
                        .filter(|r| r.method() == Some(METHOD))
                        .map(|r| (user, dev, r)),
                    None => None,
                })
            })?;
            found
        }
        Err(_) => None,
    };
    let acl = st.acl();
    let msg = session_message(&challenge, &req.origin);
    let verified = found.filter(|(user, _, rec)| {
        rec.identity
            .as_deref()
            .and_then(|i| PublicIdentity::decode(i).ok())
            .is_some_and(|p| {
                p.verify(labels::SIG_RECOVERY_SESSION, &msg, &req.sig)
                    .is_ok()
            })
            && acl.members.contains_key(user)
    });
    let Some((user, dev, rec)) = verified else {
        st.pw_limiter.fail(METHOD, &addr);
        return Err(unauthorized("unknown or wrong recovery key"));
    };
    st.pw_limiter.succeed(METHOD, &addr);
    let signed = Signed {
        challenge,
        origin: &origin,
    };
    let Cbor(mut session) = issue_session(&st, user, dev, METHOD, Some(signed)).await?;
    session.sealed_identity = rec.sealed_identity.map(ByteBuf::into_vec);
    Ok(Cbor(session))
}

/// `POST /v1/auth/recovery/identity`: the caller's sealed identity seed,
/// for restoring the identity with the code in a session of another
/// method (auth.md §16.2).
pub async fn identity(
    State(st): State<Shared>,
    caller: Caller,
    Cbor(_): Cbor<Empty>,
) -> ApiResult<Cbor<RecoveryIdentity>> {
    st.require_method(METHOD)?;
    caller.require_interactive()?;
    let user = caller.user;
    let (creds, _) = txn_loop!(st.store, None, |t| { cred::list(&mut t, &user).await })?;
    creds
        .into_iter()
        .find_map(|(id, r)| {
            (r.method() == Some(METHOD)).then_some(r.sealed_identity.map(|s| RecoveryIdentity {
                device: id.to_vec(),
                sealed: s.into_vec(),
            }))?
        })
        .map(Cbor)
        .ok_or_else(|| not_found("no recovery key"))
}
