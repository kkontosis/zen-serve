//! zen-proto: wire types of the zen-serve API (spec/api.md) and the signed
//! ACL document (spec/formats.md §9). Shared by the server and clients;
//! wasm-compatible (no I/O, no runtime).
//!
//! Bodies are CBOR. Byte fields are CBOR byte strings; optional fields are
//! omitted when absent.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

pub use ciborium::Value as CborValue;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
pub use serde_bytes::ByteBuf;

pub mod acl;

/// API version.
pub const API_VERSION: u32 = 1;
/// CBOR media type.
pub const CBOR: &str = "application/cbor";
/// Length of a commit id.
pub const COMMIT_ID_LEN: usize = 16;
/// Length of a value version (versionstamp).
pub const VERSION_LEN: usize = 10;
/// Length of an event offset.
pub const OFFSET_LEN: usize = 12;
/// Length of an event key token.
pub const KEY_TOKEN_LEN: usize = 16;
/// The offset before the first event.
pub const ZERO_OFFSET: [u8; OFFSET_LEN] = [0; OFFSET_LEN];

/// Encode a value as CBOR.
pub fn to_cbor<T: Serialize>(v: &T) -> Vec<u8> {
    let mut out = Vec::new();
    ciborium::into_writer(v, &mut out).expect("CBOR encoding to a Vec cannot fail");
    out
}

/// Decode CBOR.
pub fn from_cbor<T: DeserializeOwned>(b: &[u8]) -> Result<T, String> {
    ciborium::from_reader(b).map_err(|e| e.to_string())
}

/// An error body: `{code, message}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct ErrorBody {
    /// Machine-readable code (spec/api.md §1).
    pub code: String,
    /// Human-readable message.
    pub message: String,
    /// `retained`: the topic's `trimmed_to` (api.md §7.3).
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub trimmed_to: Option<Vec<u8>>,
}

/// An empty request or response body: `{}`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Empty {}

// ---------------------------------------------------------------- info

/// `GET /v1/info`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Info {
    /// Server name and version.
    pub server: String,
    /// API version.
    pub api: u32,
    /// Supported suite ids.
    pub suites: Vec<u8>,
    /// Supported format versions.
    pub formats: Vec<u8>,
    /// Feature names.
    pub features: Vec<String>,
    /// Whether COOP/COEP/CORP are sent.
    pub cross_origin_isolation: bool,
    /// Whether an ACL exists.
    pub claimed: bool,
    /// Server clock, unix milliseconds (HLC observation, spec/fs.md §2).
    #[serde(default)]
    pub time_ms: u64,
    /// Server limits.
    pub limits: Limits,
    /// The content origins (spec/sw.md §1, api.md §10). Absent: none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub content_origins: Vec<String>,
    /// Sign-in methods and origin policy (spec/auth.md). Absent from
    /// servers older than the multi-method sign-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub auth: Option<AuthInfo>,
}

/// `/v1/info` `auth`: what a client needs to sign in (spec/auth.md §2).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct AuthInfo {
    /// The sign-in methods this server offers: enabled and implemented
    /// ([`AuthMethod::name`]).
    pub methods: Vec<String>,
    /// The method a client offers first, if any is enabled.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub default: Option<String>,
    /// The origin policy (spec/auth.md §5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub origins: Option<OriginInfo>,
    /// The Argon2id parameters to register a password-derived key with,
    /// when that method is on (spec/auth.md §11.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub password_params: Option<Argon2Params>,
    /// What a WebAuthn client needs, when passkeys are on
    /// (spec/auth.md §7).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub passkey: Option<PasskeyInfo>,
}

/// `/v1/info` `auth.passkey` (spec/auth.md §7).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct PasskeyInfo {
    /// The WebAuthn relying-party id; absent until the server knows an
    /// origin of its own (spec/auth.md §7.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub rp_id: Option<String>,
    /// `"required"` or `"preferred"`: the `userVerification` to request.
    pub user_verification: String,
    /// Supported COSE algorithms, in order of preference
    /// (`pubKeyCredParams`).
    pub algorithms: Vec<i64>,
}

/// Argon2id parameters of a password-derived key (spec/formats.md §7.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Argon2Params {
    /// Memory, KiB.
    pub m_cost_kib: u32,
    /// Passes.
    pub t_cost: u32,
    /// Lanes.
    pub p_cost: u32,
}

/// `/v1/info` `auth.origins` (spec/auth.md §5.5).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct OriginInfo {
    /// The origins the server accepts and considers its own, canonical
    /// first. A client that sees another origin is talking to a relay, or
    /// to a server that isn't set up yet.
    pub origins: Vec<String>,
    /// First-contact pinning is in force.
    pub pinning: bool,
    /// Other origins are accepted from the request's `Host` header: the
    /// sign-in relay protection is absent right now.
    pub host_fallback: bool,
}

/// `POST /v1/admin/origins/get` response (spec/auth.md §5.6).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct OriginState {
    /// 7a: `public_origins` from the config.
    pub public_origins: Vec<String>,
    /// 7b: the pinned origins (kept even while pinning is not in force).
    pub pinned: Vec<String>,
    /// 7c: the head ACL's `origins`.
    pub acl_origins: Vec<String>,
    /// 7b is in force.
    pub pinning: bool,
    /// `origin_pinning_always` is set.
    pub pinning_always: bool,
    /// 7c (`acl_origins`) is on.
    pub acl: bool,
    /// The union in force, canonical first.
    pub accepted: Vec<String>,
    /// Other origins are accepted from the `Host` header.
    pub host_fallback: bool,
}

/// `POST /v1/admin/origins/set` request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct OriginPins {
    /// The new pinned set; empty unpins.
    pub pinned: Vec<String>,
}

/// A sign-in method (spec/auth.md §1). The discriminant is its id, stored
/// in session records and credentials.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AuthMethod {
    /// 1: a per-device hybrid key certified in the signed ACL.
    DeviceKey = 1,
    /// 2: WebAuthn passkeys.
    Passkey = 2,
    /// 3: OPAQUE password authentication.
    Opaque = 3,
    /// 4: admin-issued bearer tokens for services and bots.
    ApiToken = 4,
    /// 5: TLS client certificates.
    Mtls = 5,
    /// 6: a hybrid key derived from a password on the client.
    PasswordKey = 6,
    /// 7: share links, reading one share's content (spec/auth.md §15).
    ShareLink = 7,
    /// 8: account recovery keys (spec/auth.md §16).
    RecoveryKey = 8,
}

impl AuthMethod {
    /// Every method, by id.
    pub const ALL: [AuthMethod; 8] = [
        AuthMethod::DeviceKey,
        AuthMethod::Passkey,
        AuthMethod::Opaque,
        AuthMethod::ApiToken,
        AuthMethod::Mtls,
        AuthMethod::PasswordKey,
        AuthMethod::ShareLink,
        AuthMethod::RecoveryKey,
    ];

    /// The method's id.
    pub fn id(self) -> u8 {
        self as u8
    }

    /// The method with this id.
    pub fn from_id(id: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.id() == id)
    }

    /// The wire name, as in `/v1/info`.
    pub fn name(self) -> &'static str {
        match self {
            AuthMethod::DeviceKey => "device_key",
            AuthMethod::Passkey => "passkey",
            AuthMethod::Opaque => "opaque",
            AuthMethod::ApiToken => "api_token",
            AuthMethod::Mtls => "mtls",
            AuthMethod::PasswordKey => "password_key",
            AuthMethod::ShareLink => "share_link",
            AuthMethod::RecoveryKey => "recovery_key",
        }
    }

    /// The method with this wire name.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == name)
    }
}

/// Server limits (spec/api.md §2).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Limits {
    /// Max stored-key length.
    pub max_key_bytes: u32,
    /// Max sealed value length.
    pub max_value_bytes: u32,
    /// Max event envelope length.
    pub max_envelope_bytes: u32,
    /// Max total payload of one commit.
    pub max_commit_bytes: u32,
    /// Max number of operations in one commit.
    pub max_commit_ops: u32,
    /// Max items per range read (and per `expect_ranges` range).
    pub max_range_items: u32,
    /// Max bytes per range read.
    #[serde(default)]
    pub max_range_bytes: u64,
    /// Idempotency record lifetime.
    pub idempotency_ttl_secs: u64,
    /// Session lifetime.
    pub session_ttl_secs: u64,
    /// How far an `hlc` may be ahead of the server clock.
    #[serde(default)]
    pub crdt_max_skew_ms: u64,
    /// How far back a late filesystem operation may reach.
    #[serde(default)]
    pub crdt_horizon_secs: u64,
    /// Max logged moves one late move may undo and redo.
    #[serde(default)]
    pub crdt_max_redo: u32,
    /// Max depth of a move's new parent.
    #[serde(default)]
    pub crdt_max_depth: u32,
    /// How long an unreferenced chunk is kept.
    #[serde(default)]
    pub chunk_grace_secs: u64,
    /// `per_key` claim lifetime.
    #[serde(default)]
    pub claim_ttl_ms: u32,
    /// How long ephemeral messages stay in the cross-node ring.
    #[serde(default)]
    pub ephemeral_ttl_secs: u64,
    /// Max consumer groups per topic.
    #[serde(default)]
    pub max_groups_per_topic: u32,
    /// Ephemeral publishes per device and node: sustained bytes per second
    /// (a message costs its data plus 256 bytes); 0 = no limit.
    #[serde(default)]
    pub ephemeral_bytes_per_sec: u64,
    /// Ephemeral publishes per device and node: burst, in bytes.
    #[serde(default)]
    pub ephemeral_burst_bytes: u64,
    /// Device checkpoints kept per device and fs (api.md §15.1).
    #[serde(default)]
    pub checkpoint_keep: u32,
    /// Default upload-session lifetime (api.md §12.1).
    #[serde(default)]
    pub upload_ttl_secs: u64,
    /// Longest upload-session lifetime (api.md §12.1).
    #[serde(default)]
    pub upload_max_ttl_secs: u64,
}

// ---------------------------------------------------------------- auth

/// `POST /v1/auth/challenge` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Challenge {
    /// 32 random bytes.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub challenge: Vec<u8>,
}

/// `POST /v1/auth/session` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SessionRequest {
    /// The challenge.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub challenge: Vec<u8>,
    /// The server origin as the client sees it.
    pub origin: String,
    /// Encoded user public identity.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub user: Vec<u8>,
    /// Device certificate.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub cert: Vec<u8>,
    /// Device signature (purpose `zen/v1/sig/session`).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub sig: Vec<u8>,
}

/// `POST /v1/auth/session` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Session {
    /// Bearer token (send base64url without padding).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub token: Vec<u8>,
    /// Expiry, unix seconds.
    pub expires_unix: u64,
    /// The user's fingerprint.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub user_fp: Vec<u8>,
    /// The device's fingerprint; for methods other than `device_key`, the
    /// credential id (spec/auth.md §3).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub device_fp: Vec<u8>,
    /// The sign-in method ([`AuthMethod::name`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub method: Option<String>,
    /// Device sign-in: whether the server holds the device's FrodoKEM key
    /// (spec/api.md §3.2, §15.2). The client publishes it when false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub device_kem: Option<bool>,
    /// Recovery sign-in: the member's sealed identity seed (spec/api.md
    /// §3.18, formats.md §7.7).
    #[serde(default, skip_serializing_if = "Option::is_none", with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(optional, type = "Uint8Array"))]
    pub sealed_identity: Option<Vec<u8>>,
}

/// Max length of a normalized login name.
pub const MAX_LOGIN_LEN: usize = 128;

/// Normalize a login name (spec/auth.md §11.1): trim surrounding
/// whitespace and lowercase ASCII letters. The result must be 1–128 bytes
/// of `a-z`, `0-9` and `. _ - @ +`; anything else is `None`.
pub fn normalize_login(name: &str) -> Option<String> {
    let n = name.trim().to_ascii_lowercase();
    let ok = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-@+".contains(&b);
    (!n.is_empty() && n.len() <= MAX_LOGIN_LEN && n.bytes().all(ok)).then_some(n)
}

/// Max length of an origin.
pub const MAX_ORIGIN_LEN: usize = 255;

/// Whether `o` is a serialized origin as browsers send it (spec/auth.md
/// §5): `http://` or `https://`, a lowercase ASCII host (a name, an IPv4
/// address or a bracketed IPv6 address), an optional port 1–65535, and
/// nothing else, not even a trailing slash.
pub fn valid_origin(o: &str) -> bool {
    if o.len() > MAX_ORIGIN_LEN {
        return false;
    }
    let Some(rest) = o
        .strip_prefix("https://")
        .or_else(|| o.strip_prefix("http://"))
    else {
        return false;
    };
    let (host, port) = if let Some(v6) = rest.strip_prefix('[') {
        let Some((h, after)) = v6.split_once(']') else {
            return false;
        };
        if h.is_empty()
            || !h
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
        {
            return false;
        }
        match after {
            "" => (h, None),
            p => match p.strip_prefix(':') {
                Some(p) => (h, Some(p)),
                None => return false,
            },
        }
    } else {
        let (h, p) = match rest.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (rest, None),
        };
        let ok = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.';
        if h.is_empty() || !h.bytes().all(ok) {
            return false;
        }
        (h, p)
    };
    if host.bytes().any(|b| b.is_ascii_uppercase()) {
        return false;
    }
    match port {
        None => true,
        Some(p) => {
            !p.is_empty()
                && p.len() <= 5
                && p.bytes().all(|b| b.is_ascii_digit())
                && !p.starts_with('0')
                && p.parse::<u32>().is_ok_and(|n| (1..=65535).contains(&n))
        }
    }
}

/// The session-signature message: `lp(challenge) ‖ lp(origin)`
/// (spec/formats.md §10).
pub fn session_message(challenge: &[u8], origin: &str) -> Vec<u8> {
    let mut m = Vec::with_capacity(8 + challenge.len() + origin.len());
    m.extend_from_slice(&(challenge.len() as u32).to_be_bytes());
    m.extend_from_slice(challenge);
    m.extend_from_slice(&(origin.len() as u32).to_be_bytes());
    m.extend_from_slice(origin.as_bytes());
    m
}

/// `POST /v1/auth/password/params` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct PasswordParamsRequest {
    /// The login name, as typed.
    pub name: String,
}

/// `POST /v1/auth/password/params` response: what the client needs to
/// derive the key (spec/formats.md §7.5). Unknown names get plausible,
/// stable fakes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct PasswordParams {
    /// 32-byte salt.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub salt: Vec<u8>,
    /// Argon2id memory, KiB.
    pub m_cost_kib: u32,
    /// Argon2id passes.
    pub t_cost: u32,
    /// Argon2id lanes.
    pub p_cost: u32,
}

impl PasswordParams {
    /// The Argon2id parameters.
    pub fn params(&self) -> Argon2Params {
        Argon2Params {
            m_cost_kib: self.m_cost_kib,
            t_cost: self.t_cost,
            p_cost: self.p_cost,
        }
    }
}

/// `POST /v1/auth/password/session` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct PasswordSessionRequest {
    /// The login name, as typed.
    pub name: String,
    /// The challenge.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub challenge: Vec<u8>,
    /// The server origin as the client sees it.
    pub origin: String,
    /// Signature by the password-derived key, purpose
    /// `zen/v1/sig/password-session`.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub sig: Vec<u8>,
}

/// `POST /v1/auth/password/set` request: register or replace the caller's
/// password-derived key.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct PasswordSet {
    /// The login name, as typed.
    pub name: String,
    /// 32-byte salt the client derived the key with.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub salt: Vec<u8>,
    /// Argon2id memory, KiB.
    pub m_cost_kib: u32,
    /// Argon2id passes.
    pub t_cost: u32,
    /// Argon2id lanes.
    pub p_cost: u32,
    /// The key's public identity (spec/formats.md §7.2).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub identity: Vec<u8>,
}

/// `POST /v1/auth/recovery/set` request: set up or replace the caller's
/// recovery key (spec/api.md §3.17).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct RecoverySet {
    /// The recovery device's certificate, issued by the caller.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub cert: Vec<u8>,
    /// The member's identity seed, sealed (72 bytes, formats.md §7.7).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub sealed: Vec<u8>,
}

/// `POST /v1/auth/recovery/set` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct RecoverySetResult {
    /// The credential id: the recovery device's fingerprint.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub id: Vec<u8>,
    /// The previous recovery credential's id, now deleted.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(optional, type = "Uint8Array"))]
    pub replaced: Option<Vec<u8>>,
}

/// `POST /v1/auth/recovery/session` request (spec/api.md §3.18).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct RecoverySessionRequest {
    /// The recovery device's fingerprint.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub device: Vec<u8>,
    /// The challenge.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub challenge: Vec<u8>,
    /// The server origin as the client sees it.
    pub origin: String,
    /// The recovery device's signature, purpose `zen/v1/sig/recovery-session`.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub sig: Vec<u8>,
}

/// `POST /v1/auth/recovery/identity` response (spec/api.md §3.19).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct RecoveryIdentity {
    /// The recovery device's fingerprint.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub device: Vec<u8>,
    /// The sealed identity seed (72 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub sealed: Vec<u8>,
}

/// `POST /v1/auth/passkey/register/begin` response: the options of
/// `navigator.credentials.create` the server decides.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct PasskeyCreation {
    /// The challenge (32 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub challenge: Vec<u8>,
    /// The relying-party id.
    pub rp_id: String,
    /// The WebAuthn user handle (`user.id`): the user fingerprint.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub user_handle: Vec<u8>,
    /// Supported COSE algorithms, in order of preference.
    pub algorithms: Vec<i64>,
    /// Credential ids the user already registered (`excludeCredentials`).
    pub exclude: Vec<ByteBuf>,
    /// `"required"` or `"preferred"`.
    pub user_verification: String,
}

/// `POST /v1/auth/passkey/register/finish` request: the response of
/// `navigator.credentials.create`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct PasskeyRegister {
    /// `response.attestationObject`.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub attestation_object: Vec<u8>,
    /// `response.clientDataJSON`.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub client_data_json: Vec<u8>,
    /// A label for listings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub label: Option<String>,
}

/// `POST /v1/auth/passkey/session/begin` request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct PasskeyBegin {
    /// A user handle (user fingerprint) to list the passkeys of, for
    /// authenticators without discoverable credentials. Absent: a
    /// discoverable sign-in.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub user: Option<Vec<u8>>,
}

/// `POST /v1/auth/passkey/session/begin` response: the options of
/// `navigator.credentials.get` the server decides.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct PasskeyRequest {
    /// The challenge (32 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub challenge: Vec<u8>,
    /// The relying-party id.
    pub rp_id: String,
    /// `allowCredentials`: the user's credential ids; empty for a
    /// discoverable sign-in.
    pub allow: Vec<ByteBuf>,
    /// `"required"` or `"preferred"`.
    pub user_verification: String,
}

/// `POST /v1/auth/passkey/session` request: the response of
/// `navigator.credentials.get`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct PasskeySession {
    /// `rawId`.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub credential_id: Vec<u8>,
    /// `response.authenticatorData`.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub authenticator_data: Vec<u8>,
    /// `response.clientDataJSON`.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub client_data_json: Vec<u8>,
    /// `response.signature`.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub signature: Vec<u8>,
    /// `response.userHandle`, if the authenticator returned one.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub user_handle: Option<Vec<u8>>,
}

/// `POST /v1/auth/opaque/register/start` request (spec/auth.md §8.2).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct OpaqueRegisterStart {
    /// The login name, as typed.
    pub name: String,
    /// The OPAQUE `RegistrationRequest` (32 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub request: Vec<u8>,
}

/// `POST /v1/auth/opaque/register/start` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct OpaqueRegistration {
    /// The OPAQUE `RegistrationResponse` (64 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub response: Vec<u8>,
    /// The Argon2id memory to register with (KiB): the server's
    /// configured parameters.
    pub m_cost_kib: u32,
    /// Argon2id passes, likewise.
    pub t_cost: u32,
    /// Argon2id lanes, likewise.
    pub p_cost: u32,
}

/// `POST /v1/auth/opaque/register/finish` request: the record to store.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct OpaqueRegisterFinish {
    /// The login name, as typed: the same as in `start`.
    pub name: String,
    /// The OPAQUE `RegistrationUpload` (192 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub upload: Vec<u8>,
    /// The Argon2id memory the client stretched the password with (KiB).
    pub m_cost_kib: u32,
    /// Argon2id passes.
    pub t_cost: u32,
    /// Argon2id lanes.
    pub p_cost: u32,
}

/// `POST /v1/auth/opaque/login/start` request (spec/auth.md §8.3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct OpaqueLoginStart {
    /// The login name, as typed.
    pub name: String,
    /// The server origin as the client sees it: bound into the OPAQUE
    /// context (spec/auth.md §8.4).
    pub origin: String,
    /// The OPAQUE `CredentialRequest`, KE1 (96 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub request: Vec<u8>,
}

/// `POST /v1/auth/opaque/login/start` response. Unknown names get a fake
/// response of the same shape.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct OpaqueLoginResponse {
    /// The OPAQUE `CredentialResponse`, KE2 (320 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub response: Vec<u8>,
    /// The server's sealed login state, returned with `finish`: opaque to
    /// the client.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub state: Vec<u8>,
    /// The Argon2id memory of the credential (KiB).
    pub m_cost_kib: u32,
    /// Argon2id passes.
    pub t_cost: u32,
    /// Argon2id lanes.
    pub p_cost: u32,
}

/// `POST /v1/auth/opaque/login/finish` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct OpaqueLoginFinish {
    /// The `state` of the `start` response, unchanged.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub state: Vec<u8>,
    /// The OPAQUE `CredentialFinalization`, KE3 (64 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub finalization: Vec<u8>,
}

/// `POST /v1/auth/mtls/register` request (spec/auth.md §10.3): bind a TLS
/// client certificate to a member.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct MtlsRegister {
    /// The member (a user fingerprint); absent: the caller. Another
    /// member's needs admin.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub user: Option<Vec<u8>>,
    /// The certificate, DER or PEM; absent: the one the caller's connection
    /// presents. Uploading one needs admin.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub cert: Option<Vec<u8>>,
    /// A label, for listings (at most 128 bytes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub label: Option<String>,
}

/// A credential id, as returned when one is created.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct CredentialId {
    /// 32 bytes.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub id: Vec<u8>,
}

/// `POST /v1/auth/credentials/list` request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct CredentialsList {
    /// Whose credentials (a user fingerprint); absent: the caller's own.
    /// Another member's needs admin.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub user: Option<Vec<u8>>,
}

/// One stored credential: metadata only, never secrets or keys.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Credential {
    /// Credential id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub id: Vec<u8>,
    /// The sign-in method ([`AuthMethod::name`]).
    pub method: String,
    /// Creation time, unix seconds.
    pub created_unix: u64,
    /// Expiry, unix seconds, if it expires.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub expires_unix: Option<u64>,
    /// A label chosen at creation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub label: Option<String>,
    /// The last sign-in with it, unix seconds, where the method records
    /// it (passkeys, certificates, OPAQUE).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub last_used_unix: Option<u64>,
    /// An API token's scope, if it was issued with one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub scope: Option<TokenScope>,
    /// A share link's fs and kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub share: Option<ShareInfo>,
}

/// A share link in a credential listing (spec/api.md §3.9).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct ShareInfo {
    /// fs_id.
    pub fs: u32,
    /// Whether it is a live link.
    pub live: bool,
}

/// The bearer-text prefix of a share link's token (spec/auth.md §15).
pub const SHARE_TOKEN_PREFIX: &str = "zen_sh_";

/// What a snapshot share pins (spec/api.md §17.1).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SharePins {
    /// Chunk ids.
    #[serde(default)]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub chunks: Vec<ByteBuf>,
    /// Page ids.
    #[serde(default)]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub pages: Vec<ByteBuf>,
}

/// A live share's files (spec/api.md §17.1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct ShareLive {
    /// The tree.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub tree: Vec<u8>,
    /// The nodes.
    pub nodes: Vec<ByteBuf>,
}

/// `POST /v1/share/create` request (spec/api.md §17.1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct ShareCreate {
    /// fs_id.
    pub fs: u32,
    /// The link's token T (spec/formats.md §15).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub token: Vec<u8>,
    /// The sealed parts, in index order.
    pub parts: Vec<ByteBuf>,
    /// A snapshot's pins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub pins: Option<SharePins>,
    /// A live link's files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub live: Option<ShareLive>,
    /// Lifetime in seconds; default 7 days, capped at 365.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub ttl_secs: Option<u64>,
    /// A label, for listings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub label: Option<String>,
}

/// `POST /v1/share/create` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct ShareCreated {
    /// The credential id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub id: Vec<u8>,
    /// Expiry, unix seconds.
    pub expires_unix: u64,
}

/// `POST /v1/share/get` request (share links only).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct ShareGet {
    /// The first part to return; default 0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub from: Option<u32>,
}

/// `POST /v1/share/get` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Share {
    /// fs_id.
    pub fs: u32,
    /// Whether it is a live link.
    pub live: bool,
    /// The share's part count.
    pub n: u32,
    /// Expiry, unix seconds.
    pub expires_unix: u64,
    /// Parts from `from` on, as many as fit `max_range_bytes` (at least one).
    pub parts: Vec<ByteBuf>,
}

/// `POST /v1/auth/credentials/list` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Credentials {
    /// The user's stored credentials, by id.
    pub credentials: Vec<Credential>,
}

/// The prefix of an API token (spec/auth.md §9).
pub const API_TOKEN_PREFIX: &str = "zen_at_";

/// `POST /v1/auth/tokens/create` request (admins).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct ApiTokenCreate {
    /// The member the token acts as (user fingerprint).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub user: Vec<u8>,
    /// A label, for listings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub label: Option<String>,
    /// Expiry, unix seconds; absent: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub expires_unix: Option<u64>,
    /// What the token may do, within its member's rights; absent: all of
    /// them (spec/auth.md §9.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub scope: Option<TokenScope>,
}

/// An API token's scope (spec/auth.md §9.1): it narrows the member's
/// rights in the ACL, never widens them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct TokenScope {
    /// The grants the token may use: the ACL's grant shape, without a
    /// subject.
    pub grants: Vec<ScopeGrant>,
    /// Whether the token keeps its member's admin right.
    #[serde(default)]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub admin: bool,
}

/// One grant of a [`TokenScope`]: fs rights (`read`, `write`) without a
/// topic, topic rights (`read`, `append`, `consume`) under a topic prefix.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct ScopeGrant {
    /// fs_id.
    pub fs: u32,
    /// Topic-id prefix; absent: fs rights.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub topic: Option<Vec<u8>>,
    /// Rights.
    pub rights: Vec<String>,
}

/// `POST /v1/auth/tokens/create` response. The token is shown only here.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct ApiToken {
    /// `zen_at_` ‖ base64url(32-byte secret): send as
    /// `Authorization: Bearer <token>`, or as the stream's `auth` token
    /// (its UTF-8 bytes).
    pub token: String,
    /// The credential id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub id: Vec<u8>,
    /// Expiry, unix seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub expires_unix: Option<u64>,
}

// ---------------------------------------------------------------- ACL, fs

/// `POST /v1/acl/put` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct AclPut {
    /// CBOR-encoded [`acl::SignedAcl`].
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub acl: Vec<u8>,
    /// Claim token, for version 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub claim: Option<String>,
    /// Version 1 only: the server origin as the claiming client sees it,
    /// pinned when first-contact pinning is in force (spec/auth.md §5.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub origin: Option<String>,
}

/// `POST /v1/acl/put` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct AclVersion {
    /// The new head version.
    pub version: u64,
}

/// `POST /v1/acl/get` request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct AclGet {
    /// First version to return (default: head).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub from: Option<u64>,
}

/// `POST /v1/acl/get` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct AclEntries {
    /// Head version (0 if unclaimed).
    pub head: u64,
    /// Signed ACLs, oldest first.
    pub entries: Vec<ByteBuf>,
}

/// One fs in `POST /v1/fs/list`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct FsEntry {
    /// fs_id.
    pub id: u32,
    /// The caller's rights: `read`, `write`, `topics`, `admin`.
    pub rights: Vec<String>,
}

/// `POST /v1/fs/list` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct FsList {
    /// Accessible filesystems.
    pub fs: Vec<FsEntry>,
}

/// `POST /v1/fs/header/get` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct HeaderGet {
    /// fs_id.
    pub fs: u32,
    /// A device fingerprint: return the extras of its device slots
    /// (spec/formats.md §12.2).
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub device: Option<Vec<u8>>,
}

/// `POST /v1/fs/header/get` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Header {
    /// The opaque header, if set.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub header: Option<Vec<u8>>,
    /// Its version.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub version: Option<Vec<u8>>,
    /// The extras of the requested device's slots, in slot order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array[]", optional))]
    pub extras: Vec<ByteBuf>,
}

/// `POST /v1/fs/header/put` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct HeaderPut {
    /// fs_id.
    pub fs: u32,
    /// The opaque header.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub header: Vec<u8>,
    /// Expected current version; absent = must not exist.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub expect: Option<Vec<u8>>,
    /// Device slots' extras to store (spec/formats.md §12.2).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array[]", optional))]
    pub extras: Vec<ByteBuf>,
}

/// `POST /v1/fs/header/put` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct HeaderVersion {
    /// The new version.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub version: Vec<u8>,
}

// ---------------------------------------------------------------- KV

/// `POST /v1/grv` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct ReadVersion {
    /// The read version.
    pub read_version: u64,
}

/// `POST /v1/kv/get` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct KvGet {
    /// fs_id.
    pub fs: u32,
    /// Stored keys.
    pub keys: Vec<ByteBuf>,
    /// Snapshot to read at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub read_version: Option<u64>,
}

/// `POST /v1/kv/range` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct KvRange {
    /// fs_id.
    pub fs: u32,
    /// Inclusive start.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub begin: Vec<u8>,
    /// Exclusive end; absent = end of the fs.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub end: Option<Vec<u8>>,
    /// Max items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub limit: Option<u32>,
    /// Read backwards from `end`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub reverse: Option<bool>,
    /// Snapshot to read at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub read_version: Option<u64>,
}

/// One KV item.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct KvItem {
    /// Stored key.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub key: Vec<u8>,
    /// Sealed value, or null if absent.
    #[serde(default, with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub value: Option<Vec<u8>>,
    /// Value version, or null if absent.
    #[serde(default, with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub version: Option<Vec<u8>>,
}

/// `POST /v1/kv/get` and `/v1/kv/range` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct KvItems {
    /// The snapshot read.
    pub read_version: u64,
    /// Items.
    pub items: Vec<KvItem>,
    /// Range only: the limit cut the range short.
    #[serde(default)]
    pub more: bool,
}

// ---------------------------------------------------------------- commit

/// A key range in one fs; `end` absent = end of the fs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct FsRange {
    /// fs_id.
    pub fs: u32,
    /// Inclusive start.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub begin: Vec<u8>,
    /// Exclusive end.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub end: Option<Vec<u8>>,
}

/// Long-mode per-key expectation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Expect {
    /// fs_id.
    pub fs: u32,
    /// Stored key.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub key: Vec<u8>,
    /// Expected version; null = must be absent.
    #[serde(default, with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub version: Option<Vec<u8>>,
}

/// Long-mode range expectation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct ExpectRange {
    /// fs_id.
    pub fs: u32,
    /// Inclusive start.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub begin: Vec<u8>,
    /// Exclusive end.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub end: Option<Vec<u8>>,
    /// Range hash (zen_core::kdf::RangeHasher).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub hash: Vec<u8>,
}

/// A KV write; `value` null = delete.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Write {
    /// fs_id.
    pub fs: u32,
    /// Stored key.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub key: Vec<u8>,
    /// Sealed value.
    #[serde(default, with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub value: Option<Vec<u8>>,
}

/// An event append.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Append {
    /// fs_id.
    pub fs: u32,
    /// Topic id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub topic: Vec<u8>,
    /// Event key token.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub key_token: Option<Vec<u8>>,
    /// Sealed event.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub envelope: Vec<u8>,
}

/// A consume step (spec/api.md §8.3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Consume {
    /// fs_id.
    pub fs: u32,
    /// Group name.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub group: Vec<u8>,
    /// Partition (lease modes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub partition: Option<u32>,
    /// Key token (`per_key`).
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub key_token: Option<Vec<u8>>,
    /// Expected current cursor.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub from: Vec<u8>,
    /// Offset of the event being consumed.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub to: Vec<u8>,
    /// Lease or claim token.
    pub token: u64,
}

/// `POST /v1/commit` request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Commit {
    /// 16 random bytes.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub commit_id: Vec<u8>,
    /// Short mode read version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub read_version: Option<u64>,
    /// Short mode read conflict ranges.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub read_conflicts: Vec<FsRange>,
    /// Long mode key expectations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub expect: Vec<Expect>,
    /// Long mode range expectations.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub expect_ranges: Vec<ExpectRange>,
    /// KV writes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub writes: Vec<Write>,
    /// KV range clears.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub clear_ranges: Vec<FsRange>,
    /// Event appends.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub append: Vec<Append>,
    /// Consume steps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub consume: Vec<Consume>,
    /// Filesystem chunks (spec/fs.md §4.1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub chunks: Vec<ChunkPut>,
    /// Chunk-list pages of paged file versions (spec/fs.md §4.1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub pages: Vec<PagePut>,
    /// The upload session the commit's chunks and pages go under (api.md §12.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub upload: Option<UploadRef>,
    /// Filesystem operations (spec/fs.md §3, §4) and CRDT-row operations (api.md §13).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub crdt_ops: Vec<CrdtOp>,
    /// Relayed-service steps (api.md §14.5).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub svc: Vec<SvcStep>,
    /// Fenced leases the commit depends on (api.md §16).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub fence: Vec<Fence>,
    /// Retention holds (api.md §7.3).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub holds: Vec<Hold>,
}

/// A retention hold of a commit (spec/api.md §6, §7.3): events up to
/// `offset` may go; later ones are kept. No `offset` releases it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Hold {
    /// fs_id.
    pub fs: u32,
    /// Topic id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub topic: Vec<u8>,
    /// The hold's name (16 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub name: Vec<u8>,
    /// The offset up to which events may go; absent: release.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub offset: Option<Vec<u8>>,
}

/// A stored retention hold, as `retention/get` lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct HoldInfo {
    /// The hold's name.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub name: Vec<u8>,
    /// Its offset.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub offset: Vec<u8>,
}

/// A fence of a commit: the caller must hold the named lease with this
/// token (spec/api.md §6, §16).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Fence {
    /// fs_id.
    pub fs: u32,
    /// Lease name (1–64 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub name: Vec<u8>,
    /// Fencing token.
    pub token: u64,
}

/// `POST /v1/commit` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct CommitResult {
    /// Commit version.
    pub commit_version: u64,
    /// Commit versionstamp (10 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub versionstamp: Vec<u8>,
    /// Offsets of the appended events, in request order.
    pub appended: Vec<ByteBuf>,
    /// Dots of the versions created by `write` operations, in request order.
    #[serde(default)]
    pub dots: Vec<ByteBuf>,
    /// Dots of the set elements added by `add` operations, in request order (api.md §13).
    #[serde(default)]
    pub set_dots: Vec<ByteBuf>,
}

/// `POST /v1/log/append` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct LogAppend {
    /// 16 random bytes.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub commit_id: Vec<u8>,
    /// Appends.
    pub append: Vec<Append>,
}

// ---------------------------------------------------------------- log

/// `POST /v1/log/read` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct LogRead {
    /// fs_id.
    pub fs: u32,
    /// Topic id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub topic: Vec<u8>,
    /// Exclusive start offset.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub after: Option<Vec<u8>>,
    /// Only this key's events.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub key_token: Option<Vec<u8>>,
    /// Max events.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub limit: Option<u32>,
}

/// One stored event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Event {
    /// Offset (12 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub offset: Vec<u8>,
    /// Event key token.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub key_token: Option<Vec<u8>>,
    /// Sealed event.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub envelope: Vec<u8>,
}

/// `POST /v1/log/read` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct LogEvents {
    /// Events, in offset order.
    pub events: Vec<Event>,
    /// More events follow.
    pub more: bool,
    /// The topic's `trimmed_to`: it reached at least this offset (api.md §7.3).
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub trimmed_to: Option<Vec<u8>>,
}

/// A retention rule (api.md §7.3): `{max_age_secs?, max_bytes?}`; an absent
/// limit is none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct RetentionPolicy {
    /// Keep events at most this long (on the commit-version clock).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub max_age_secs: Option<u64>,
    /// Keep at most this many bytes of the topic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub max_bytes: Option<u64>,
}

/// `POST /v1/log/retention/set` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct RetentionSet {
    /// fs_id.
    pub fs: u32,
    /// Topic id; absent with `admin` for the fs-wide rule.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub topic: Option<Vec<u8>>,
    /// Set the admin rule rather than the member rule.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub admin: bool,
    /// Age limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub max_age_secs: Option<u64>,
    /// Size limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub max_bytes: Option<u64>,
}

/// `POST /v1/log/retention/get` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct RetentionGet {
    /// fs_id.
    pub fs: u32,
    /// Topic id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub topic: Vec<u8>,
}

/// `POST /v1/log/retention/get` response: the effective rule and its layers.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Retention {
    /// What the sweeper applies.
    pub effective: RetentionPolicy,
    /// The operator's forced caps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub forced: Option<RetentionPolicy>,
    /// The operator's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub default: Option<RetentionPolicy>,
    /// An admin's rule for the fs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub admin_fs: Option<RetentionPolicy>,
    /// An admin's rule for the topic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub admin_topic: Option<RetentionPolicy>,
    /// A member's rule for the topic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub member: Option<RetentionPolicy>,
    /// The topic's bytes.
    pub bytes: u64,
    /// The newest removed event.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub trimmed_to: Option<Vec<u8>>,
    /// The topic's retention holds.
    #[serde(default)]
    pub holds: Vec<HoldInfo>,
}

/// `POST /v1/log/trim` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Trim {
    /// fs_id.
    pub fs: u32,
    /// Topic id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub topic: Vec<u8>,
    /// Remove every event below this offset; absent: by the effective rule.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub before: Option<Vec<u8>>,
    /// Pass the consumer groups' floor.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub force: bool,
}

/// `POST /v1/log/trim` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Trimmed {
    /// Events removed.
    pub trimmed: u64,
    /// The topic's `trimmed_to` afterwards.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub trimmed_to: Option<Vec<u8>>,
    /// Groups whose undelivered events a forced trim removed.
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array[]"))]
    pub passed: Vec<ByteBuf>,
    /// Holds whose events a forced trim removed.
    #[serde(default)]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array[]"))]
    pub passed_holds: Vec<ByteBuf>,
}

// ---------------------------------------------------------------- consume

/// Consumer group mode (DESIGN-4 §1.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// No server state; every subscriber reads everything.
    Broadcast,
    /// One cursor, delivery gate.
    Sequential,
    /// N cursors, sequential per partition.
    Partitioned,
    /// Sequential per key, parallel across keys.
    PerKey,
    /// Sequential over one key.
    SingleKey,
}

impl Mode {
    /// Mode byte in the keyspace (spec/keyspace.md §3.3).
    pub fn byte(self) -> u8 {
        match self {
            Mode::Broadcast => 1,
            Mode::Sequential => 2,
            Mode::Partitioned => 3,
            Mode::PerKey => 4,
            Mode::SingleKey => 5,
        }
    }
}

/// What to do with a poison event (G7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
#[serde(rename_all = "snake_case")]
pub enum OnPoison {
    /// Dead-letter it and move on.
    Dlq,
    /// Redeliver forever.
    Block,
}

/// Where a new group starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
#[serde(rename_all = "snake_case")]
pub enum Start {
    /// From the first event.
    Earliest,
    /// After the current last event.
    Latest,
}

/// `POST /v1/consume/groups` request; also the stored group definition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct GroupDef {
    /// fs_id.
    pub fs: u32,
    /// Group name (1..=64 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub group: Vec<u8>,
    /// Topic id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub topic: Vec<u8>,
    /// Mode.
    pub mode: Mode,
    /// Partition count (`partitioned`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub partitions: Option<u32>,
    /// Key token (`single_key`).
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub key_token: Option<Vec<u8>>,
    /// Events per `next` (default 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub max_inflight: Option<u32>,
    /// Attempts before poison handling (default 5; 0 = unlimited).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub max_attempts: Option<u32>,
    /// Poison handling (default `dlq`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub on_poison: Option<OnPoison>,
    /// Starting point (default `earliest`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub start: Option<Start>,
}

/// `POST /v1/consume/groups` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct GroupCreated {
    /// False if an identical group already existed.
    pub created: bool,
}

/// Addresses one cursor of a group: a partition, or a key (`per_key`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct GroupRef {
    /// fs_id.
    pub fs: u32,
    /// Group name.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub group: Vec<u8>,
    /// Partition (lease modes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub partition: Option<u32>,
    /// Key token (`per_key`).
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub key_token: Option<Vec<u8>>,
}

/// `POST /v1/consume/lease` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct LeaseRequest {
    /// fs_id.
    pub fs: u32,
    /// Group name.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub group: Vec<u8>,
    /// Partition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub partition: Option<u32>,
    /// Current token, to renew.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub token: Option<u64>,
    /// Lease lifetime (default 10 000 ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub ttl_ms: Option<u32>,
}

/// `POST /v1/consume/lease` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Lease {
    /// Fencing token.
    pub token: u64,
    /// Expiry version.
    pub expires_version: u64,
    /// Committed cursor.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub cursor: Vec<u8>,
}

/// `POST /v1/consume/release` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct LeaseRelease {
    /// fs_id.
    pub fs: u32,
    /// Group name.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub group: Vec<u8>,
    /// Partition.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub partition: Option<u32>,
    /// Lease token.
    pub token: u64,
}

/// `POST /v1/consume/next` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct NextRequest {
    /// fs_id.
    pub fs: u32,
    /// Group name.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub group: Vec<u8>,
    /// Partition (lease modes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub partition: Option<u32>,
    /// Lease token (lease modes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub token: Option<u64>,
    /// Max events.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub limit: Option<u32>,
    /// Long-poll timeout (≤ 30 000 ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub wait_ms: Option<u32>,
}

/// One delivered event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Delivery {
    /// Offset.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub offset: Vec<u8>,
    /// Event key token.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub key_token: Option<Vec<u8>>,
    /// Sealed event.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub envelope: Vec<u8>,
    /// The `from` to present in the consume step.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub from: Vec<u8>,
    /// Lease or claim token to present.
    pub token: u64,
    /// Failed attempts so far.
    pub attempts: u32,
}

/// `POST /v1/consume/next` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Deliveries {
    /// Delivered events.
    pub events: Vec<Delivery>,
}

/// `POST /v1/consume/nack` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Nack {
    /// fs_id.
    pub fs: u32,
    /// Group name.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub group: Vec<u8>,
    /// Partition (lease modes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub partition: Option<u32>,
    /// Key token (`per_key`).
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub key_token: Option<Vec<u8>>,
    /// The failed event.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub offset: Vec<u8>,
    /// Lease or claim token.
    pub token: u64,
}

/// `POST /v1/consume/nack` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct NackResult {
    /// Attempts so far.
    pub attempts: u32,
    /// The event went to the DLQ.
    pub dead_lettered: bool,
}

/// `POST /v1/consume/cursor` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Cursor {
    /// Committed cursor.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub cursor: Vec<u8>,
    /// Oldest pending offset (`per_key`).
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub low_watermark: Option<Vec<u8>>,
    /// The topic's `trimmed_to` (api.md §7.3).
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub trimmed_to: Option<Vec<u8>>,
}

/// `POST /v1/consume/dlq/list` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct DlqList {
    /// fs_id.
    pub fs: u32,
    /// Group name.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub group: Vec<u8>,
    /// Exclusive start id.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub after: Option<Vec<u8>>,
    /// Max items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub limit: Option<u32>,
}

/// One dead-lettered event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct DlqItem {
    /// DLQ entry id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub id: Vec<u8>,
    /// Original offset.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub offset: Vec<u8>,
    /// Topic id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub topic: Vec<u8>,
    /// Event key token.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub key_token: Option<Vec<u8>>,
    /// Sealed event.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub envelope: Vec<u8>,
}

/// `POST /v1/consume/dlq/list` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct DlqItems {
    /// Items, oldest first.
    pub items: Vec<DlqItem>,
}

/// `POST /v1/consume/dlq/retry` and `/drop` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct DlqOp {
    /// fs_id.
    pub fs: u32,
    /// Group name.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub group: Vec<u8>,
    /// DLQ entry id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub id: Vec<u8>,
    /// Commit id (retry only).
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub commit_id: Option<Vec<u8>>,
}

// ---------------------------------------------------------------- filesystem

/// A chunk upload in a commit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct ChunkPut {
    /// fs_id.
    pub fs: u32,
    /// Chunk id (16 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub id: Vec<u8>,
    /// Sealed chunk.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub data: Vec<u8>,
}

/// A page upload in a commit (spec/formats.md §11.6).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct PagePut {
    /// fs_id.
    pub fs: u32,
    /// Page id (16 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub id: Vec<u8>,
    /// The page: `u32 n ‖ n × chunk_id`.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub data: Vec<u8>,
}

/// The upload session of a commit (spec/api.md §6, §12.1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct UploadRef {
    /// fs_id.
    pub fs: u32,
    /// Session id (16 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub session: Vec<u8>,
}

/// `POST /v1/fs/upload/open` request (spec/api.md §12.1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct UploadOpen {
    /// fs_id.
    pub fs: u32,
    /// Lifetime (default `upload_ttl_secs`, capped at `upload_max_ttl_secs`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub ttl_secs: Option<u64>,
}

/// An open upload session: `POST /v1/fs/upload/open` response, and an
/// entry of `list`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct UploadSession {
    /// Session id (16 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub session: Vec<u8>,
    /// Expiry on the server's clock, in unix milliseconds.
    pub expires_ms: u64,
}

/// `POST /v1/fs/upload/renew` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct UploadRenew {
    /// fs_id.
    pub fs: u32,
    /// Session id (16 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub session: Vec<u8>,
    /// Lifetime from now (default `upload_ttl_secs`, capped).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub ttl_secs: Option<u64>,
}

/// `POST /v1/fs/upload/renew` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct UploadExpiry {
    /// Expiry on the server's clock, in unix milliseconds.
    pub expires_ms: u64,
}

/// `POST /v1/fs/upload/close` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct UploadClose {
    /// fs_id.
    pub fs: u32,
    /// Session id (16 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub session: Vec<u8>,
}

/// `POST /v1/fs/upload/list` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct UploadList {
    /// fs_id.
    pub fs: u32,
}

/// `POST /v1/fs/upload/list` response: the caller's open sessions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct UploadSessions {
    /// Open, unexpired sessions.
    pub sessions: Vec<UploadSession>,
}

/// A filesystem or CRDT-row operation in a commit, tagged by `op` (spec/api.md §6, §13).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum CrdtOp {
    /// Create, move, rename+move, delete (to trash), restore.
    Move {
        /// fs_id.
        fs: u32,
        /// Tree id.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        tree: Vec<u8>,
        /// Node id.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        node: Vec<u8>,
        /// New parent.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        parent: Vec<u8>,
        /// Hybrid logical clock.
        hlc: u64,
        /// Sealed meta, applied with the same timestamp.
        #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
        meta: Option<Vec<u8>>,
    },
    /// Set a node's sealed meta (LWW).
    Meta {
        /// fs_id.
        fs: u32,
        /// Tree id.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        tree: Vec<u8>,
        /// Node id.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        node: Vec<u8>,
        /// Hybrid logical clock.
        hlc: u64,
        /// Sealed meta.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        meta: Vec<u8>,
    },
    /// Write a content version (multi-value register).
    Write {
        /// fs_id.
        fs: u32,
        /// Tree id.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        tree: Vec<u8>,
        /// Node id.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        node: Vec<u8>,
        /// Dots of the versions this one replaces.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[cfg_attr(feature = "ts", tsify(optional))]
        replaces: Vec<ByteBuf>,
        /// Chunk ids in file order.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[cfg_attr(feature = "ts", tsify(optional))]
        chunks: Vec<ByteBuf>,
        /// Page ids in file order, for a paged version (instead of `chunks`).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[cfg_attr(feature = "ts", tsify(optional))]
        pages: Vec<ByteBuf>,
        /// Sealed manifest.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        manifest: Vec<u8>,
    },
    /// CRDT row register: insert (`alive`) or delete (api.md §13).
    Row {
        /// fs_id.
        fs: u32,
        /// Object: the row's stored key (spec/zendb.md §19.2).
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        object: Vec<u8>,
        /// Hybrid logical clock.
        hlc: u64,
        /// Whether the row exists.
        alive: bool,
        /// Sealed kind-7 value.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        value: Vec<u8>,
    },
    /// CRDT row: set or unset an `lww` field.
    Lww {
        /// fs_id.
        fs: u32,
        /// Object: the row's stored key (spec/zendb.md §19.2).
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        object: Vec<u8>,
        /// Field token (16 bytes).
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        field: Vec<u8>,
        /// Hybrid logical clock.
        hlc: u64,
        /// Sealed value; absent unsets the field.
        #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
        value: Option<Vec<u8>>,
    },
    /// CRDT row: this installation's new counter total.
    Ctr {
        /// fs_id.
        fs: u32,
        /// Object: the row's stored key (spec/zendb.md §19.2).
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        object: Vec<u8>,
        /// Field token (16 bytes).
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        field: Vec<u8>,
        /// The writing installation (16 bytes): one entry per device and actor.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        actor: Vec<u8>,
        /// Sequence number; one not greater than the stored one is ignored.
        seq: u64,
        /// Sealed kind-7 value.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        value: Vec<u8>,
    },
    /// CRDT row: add a set element (gets a dot).
    Add {
        /// fs_id.
        fs: u32,
        /// Object: the row's stored key (spec/zendb.md §19.2).
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        object: Vec<u8>,
        /// Field token (16 bytes).
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        field: Vec<u8>,
        /// Element token (16 bytes).
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        elem: Vec<u8>,
        /// Sealed kind-7 value.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        value: Vec<u8>,
    },
    /// CRDT row: remove observed dots of a set element.
    Rem {
        /// fs_id.
        fs: u32,
        /// Object: the row's stored key (spec/zendb.md §19.2).
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        object: Vec<u8>,
        /// Field token (16 bytes).
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        field: Vec<u8>,
        /// Element token (16 bytes).
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        elem: Vec<u8>,
        /// Dots to remove (12 bytes each).
        dots: Vec<ByteBuf>,
    },
}

impl CrdtOp {
    /// The op's fs.
    pub fn fs(&self) -> u32 {
        match self {
            CrdtOp::Move { fs, .. }
            | CrdtOp::Meta { fs, .. }
            | CrdtOp::Write { fs, .. }
            | CrdtOp::Row { fs, .. }
            | CrdtOp::Lww { fs, .. }
            | CrdtOp::Ctr { fs, .. }
            | CrdtOp::Add { fs, .. }
            | CrdtOp::Rem { fs, .. } => *fs,
        }
    }

    /// The op's tree, for filesystem operations.
    pub fn tree(&self) -> Option<&[u8]> {
        match self {
            CrdtOp::Move { tree, .. } | CrdtOp::Meta { tree, .. } | CrdtOp::Write { tree, .. } => {
                Some(tree)
            }
            _ => None,
        }
    }
}

/// `POST /v1/crdt/get` request (api.md §13.3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct CrdtGet {
    /// fs_id.
    pub fs: u32,
    /// Objects to read.
    pub objects: Vec<ByteBuf>,
    /// Snapshot to read at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub read_version: Option<u64>,
}

/// `POST /v1/crdt/range` request (api.md §13.3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct CrdtRange {
    /// fs_id.
    pub fs: u32,
    /// First object.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub begin: Vec<u8>,
    /// End object, exclusive; absent = every object after `begin`.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub end: Option<Vec<u8>>,
    /// At most this many objects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub limit: Option<u32>,
    /// Snapshot to read at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub read_version: Option<u64>,
}

/// `POST /v1/crdt/versions` request (api.md §13.3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct CrdtVersionsReq {
    /// fs_id.
    pub fs: u32,
    /// Objects to check.
    pub objects: Vec<ByteBuf>,
    /// Snapshot to read at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub read_version: Option<u64>,
}

/// `/v1/crdt/versions` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct CrdtVersions {
    /// The snapshot read.
    pub read_version: u64,
    /// Each object's version (10 bytes), in request order; empty = no such object.
    pub versions: Vec<ByteBuf>,
}

/// A CRDT row's register.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct RowReg {
    /// Hybrid logical clock.
    pub hlc: u64,
    /// Device fingerprint.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub device: Vec<u8>,
    /// Whether the row exists.
    pub alive: bool,
    /// Sealed value.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub value: Vec<u8>,
}

/// An `lww` field register.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct LwwReg {
    /// Field token.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub field: Vec<u8>,
    /// Hybrid logical clock.
    pub hlc: u64,
    /// Device fingerprint.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub device: Vec<u8>,
    /// Sealed value; absent = unset.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub value: Option<Vec<u8>>,
}

/// A counter entry of one device and installation (actor).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct CtrEntry {
    /// Field token.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub field: Vec<u8>,
    /// Device fingerprint.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub device: Vec<u8>,
    /// The writing installation.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub actor: Vec<u8>,
    /// Sequence number.
    pub seq: u64,
    /// Sealed value: the device's total.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub value: Vec<u8>,
}

/// A dot of a set element.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SetDot {
    /// Field token.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub field: Vec<u8>,
    /// Element token.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub elem: Vec<u8>,
    /// Dot (12 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub dot: Vec<u8>,
    /// Device fingerprint.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub device: Vec<u8>,
    /// Sealed value: the element.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub value: Vec<u8>,
}

/// The state of one CRDT row (api.md §13.3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct ObjState {
    /// Object.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub object: Vec<u8>,
    /// Row register.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub row: Option<RowReg>,
    /// `lww` registers, by field.
    #[serde(default)]
    pub lww: Vec<LwwReg>,
    /// Counter entries, by field, device, then actor.
    #[serde(default)]
    pub ctr: Vec<CtrEntry>,
    /// Set dots, by field, element, dot.
    #[serde(default)]
    pub set: Vec<SetDot>,
    /// Versionstamp of the object's last change (10 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub version: Vec<u8>,
}

/// `/v1/crdt/get` and `/v1/crdt/range` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct ObjStates {
    /// The snapshot read.
    pub read_version: u64,
    /// Objects.
    pub objects: Vec<ObjState>,
    /// A limit cut the range short (`range` only).
    #[serde(default)]
    pub more: bool,
}

/// A node's state (spec/api.md §12).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct NodeState {
    /// Node id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub node: Vec<u8>,
    /// Parent; absent = invisible.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub parent: Option<Vec<u8>>,
    /// HLC of the move that set the parent.
    pub move_hlc: u64,
    /// Device of that move.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub move_device: Vec<u8>,
    /// Sealed meta.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub meta: Option<Vec<u8>>,
    /// HLC of the meta.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub meta_hlc: Option<u64>,
    /// Device of the meta.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub meta_device: Option<Vec<u8>>,
    /// Number of content versions.
    pub versions: u32,
    /// Change offset.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub changed: Vec<u8>,
}

/// `POST /v1/fs/tree/list` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct TreeList {
    /// fs_id.
    pub fs: u32,
}

/// One tree.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct TreeEntry {
    /// Tree id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub tree: Vec<u8>,
    /// Operations applied.
    pub ops: u64,
}

/// `POST /v1/fs/tree/list` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Trees {
    /// Trees of the fs.
    pub trees: Vec<TreeEntry>,
}

/// `POST /v1/fs/tree/get` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct TreeGet {
    /// fs_id.
    pub fs: u32,
    /// Tree id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub tree: Vec<u8>,
    /// Node ids.
    pub nodes: Vec<ByteBuf>,
    /// Snapshot to read at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub read_version: Option<u64>,
}

/// `POST /v1/fs/tree/children` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct TreeChildren {
    /// fs_id.
    pub fs: u32,
    /// Tree id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub tree: Vec<u8>,
    /// Parent node id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub parent: Vec<u8>,
    /// Exclusive start node id.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub after: Option<Vec<u8>>,
    /// Max nodes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub limit: Option<u32>,
    /// Snapshot to read at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub read_version: Option<u64>,
}

/// `tree/get` and `tree/children` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Nodes {
    /// The snapshot read.
    pub read_version: u64,
    /// Node states.
    pub nodes: Vec<NodeState>,
    /// `children` only: the limit cut the list short.
    #[serde(default)]
    pub more: bool,
}

/// `POST /v1/fs/tree/changes` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct TreeChanges {
    /// fs_id.
    pub fs: u32,
    /// Tree id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub tree: Vec<u8>,
    /// Exclusive start change offset; absent = full sync.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub after: Option<Vec<u8>>,
    /// Max changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub limit: Option<u32>,
    /// Long-poll up to this long when nothing changed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub wait_ms: Option<u32>,
}

/// One change.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Change {
    /// Change offset.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub offset: Vec<u8>,
    /// Node id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub node: Vec<u8>,
    /// Current state; absent = purged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub state: Option<NodeState>,
}

/// `POST /v1/fs/tree/changes` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Changes {
    /// Changes in offset order.
    pub changes: Vec<Change>,
    /// Offset of the last change returned (or the request's `after`).
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub cursor: Option<Vec<u8>>,
    /// The limit cut the list short.
    #[serde(default)]
    pub more: bool,
    /// The tree's op count at the read, when `more` is false (api.md §12).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub ops: Option<u64>,
    /// The tree's op chain at the read, when `more` is false.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub chain: Option<Vec<u8>>,
}

/// `POST /v1/fs/tree/chain` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct TreeRef {
    /// fs_id.
    pub fs: u32,
    /// Tree id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub tree: Vec<u8>,
}

/// `POST /v1/fs/tree/chain` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct TreeChain {
    /// Operations applied.
    pub ops: u64,
    /// Op chain head (spec/formats.md §11.5).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub chain: Vec<u8>,
}

/// `POST /v1/fs/file/get` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct FileGet {
    /// fs_id.
    pub fs: u32,
    /// Tree id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub tree: Vec<u8>,
    /// Node id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub node: Vec<u8>,
    /// Snapshot to read at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub read_version: Option<u64>,
}

/// One content version.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Version {
    /// Dot (12 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub dot: Vec<u8>,
    /// Writing device.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub device: Vec<u8>,
    /// Chunk ids in file order (empty for a paged version).
    pub chunks: Vec<ByteBuf>,
    /// Page ids in file order, for a paged version.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub pages: Vec<ByteBuf>,
    /// Sealed manifest.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub manifest: Vec<u8>,
}

/// `POST /v1/fs/file/get` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Versions {
    /// The snapshot read.
    pub read_version: u64,
    /// Versions in dot order (siblings when more than one).
    pub versions: Vec<Version>,
}

/// `POST /v1/fs/chunks/get` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct ChunksGet {
    /// fs_id.
    pub fs: u32,
    /// Chunk ids.
    pub ids: Vec<ByteBuf>,
    /// Share links: the page that lists `ids` (spec/api.md §17.3); other
    /// callers' is ignored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub page: Option<ByteBuf>,
}

/// One chunk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct ChunkData {
    /// Chunk id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub id: Vec<u8>,
    /// Sealed chunk; absent = unknown.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub data: Option<Vec<u8>>,
}

/// `POST /v1/fs/chunks/get` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Chunks {
    /// Chunks in request order.
    pub chunks: Vec<ChunkData>,
}

/// `POST /v1/fs/pages/get` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct PagesGet {
    /// fs_id.
    pub fs: u32,
    /// Page ids (at most 64).
    pub ids: Vec<ByteBuf>,
}

/// One page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct PageData {
    /// Page id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub id: Vec<u8>,
    /// The page; absent = unknown.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub data: Option<Vec<u8>>,
}

/// `POST /v1/fs/pages/get` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct Pages {
    /// Pages in request order.
    pub pages: Vec<PageData>,
}

// ---------------------------------------------------------------- relayed services

/// `POST /v1/svc/info` request (api.md §14.1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SvcInfoRequest {
    /// fs_id.
    pub fs: u32,
    /// Service id (a topic id).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub svc: Vec<u8>,
}

/// `POST /v1/svc/info` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SvcInfo {
    /// `"tcp"` or `"tcp-auth"`.
    pub mode: String,
    /// Unacked input bytes per connection.
    pub window: u32,
    /// Committed, unwritten output bytes per connection.
    pub out_window: u32,
    /// Output is released by key reveal (svc.md §5).
    pub resume: bool,
    /// The inbox's X-Wing public key (formats.md §13.3).
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub inbox: Option<Vec<u8>>,
    /// A connection not claimed within this time is aborted.
    pub accept_wait_ms: u32,
    /// A connection without a committed step this long is aborted.
    pub handshake_secs: u32,
    /// A connection without input or output this long is aborted (0: off).
    pub idle_secs: u32,
}

/// `POST /v1/svc/lease` request (api.md §14.2).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SvcLeaseRequest {
    /// fs_id.
    pub fs: u32,
    /// Service id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub svc: Vec<u8>,
    /// Lease id (16 bytes, chosen by the handler).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub lease: Vec<u8>,
    /// Lease lifetime (default 5,000 ms, at most 60,000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub ttl_ms: Option<u32>,
    /// End the lease now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub release: Option<bool>,
}

/// `POST /v1/svc/lease` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SvcLeaseResult {
    /// Expiry version (0 once released).
    pub expires_version: u64,
}

/// `POST /v1/svc/next` request (api.md §14.3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SvcNextRequest {
    /// fs_id.
    pub fs: u32,
    /// Service id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub svc: Vec<u8>,
    /// The caller's live lease.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub lease: Vec<u8>,
    /// Most connections to claim (default 1, at most 64).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub limit: Option<u32>,
    /// Long-poll up to this long (at most 30,000 ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub wait_ms: Option<u32>,
}

/// The remote end of a relayed connection: `addr` for `tcp`, `user` and
/// `device` for `tcp-auth`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SvcPeer {
    /// Peer address (`tcp`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub addr: Option<String>,
    /// Connector's user fingerprint (`tcp-auth`).
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub user: Option<Vec<u8>>,
    /// Connector's device (`tcp-auth`).
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub device: Option<Vec<u8>>,
}

/// A committed output record whose key is not revealed yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SvcPending {
    /// The record's output offset.
    pub off: u64,
    /// Its key escrow, sealed kind 10 (formats.md §13.1).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub escrow: Vec<u8>,
}

/// A claimed connection (api.md §14.3), also `POST /v1/svc/state`'s
/// response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SvcClaim {
    /// Connection id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub conn: Vec<u8>,
    /// Claim token.
    pub token: u64,
    /// The remote end.
    pub peer: SvcPeer,
    /// Accept time, unix milliseconds.
    pub accepted_ms: u64,
    /// Input acked by steps.
    pub in_acked: u64,
    /// Input received.
    pub in_head: u64,
    /// Output committed.
    pub out_head: u64,
    /// Output written to the socket.
    pub written_to: u64,
    /// EOF (1) | step flags << 1 (keyspace.md §3.9).
    pub flags: u8,
    /// The sealed state (kind 9).
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub state: Option<Vec<u8>>,
    /// The inbox's X-Wing ciphertext.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub inbox_ct: Option<Vec<u8>>,
    /// Committed records not yet revealed, in offset order.
    pub pending: Vec<SvcPending>,
}

/// `POST /v1/svc/next` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SvcClaims {
    /// Claimed connections.
    pub conns: Vec<SvcClaim>,
}

/// `POST /v1/svc/state` request (api.md §14.4).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SvcStateRequest {
    /// fs_id.
    pub fs: u32,
    /// Service id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub svc: Vec<u8>,
    /// Connection id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub conn: Vec<u8>,
    /// Claim token.
    pub token: u64,
}

/// `POST /v1/svc/read` request (api.md §14.6).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SvcReadRequest {
    /// fs_id.
    pub fs: u32,
    /// Service id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub svc: Vec<u8>,
    /// Connection id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub conn: Vec<u8>,
    /// Claim token.
    pub token: u64,
    /// Input offset to read from (at least `in_acked`).
    pub from: u64,
    /// Most bytes (default and cap: `max_range_bytes`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub max_bytes: Option<u32>,
    /// Long-poll up to this long (at most 30,000 ms).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub wait_ms: Option<u32>,
}

/// An input chunk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SvcChunk {
    /// Input offset of the chunk's first byte.
    pub off: u64,
    /// The bytes, or the sealed chunk (formats.md §13.3) when `sealed`.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub data: Vec<u8>,
    /// Sealed by the inbox.
    pub sealed: bool,
}

/// `POST /v1/svc/read` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SvcReadResult {
    /// Chunks in offset order.
    pub chunks: Vec<SvcChunk>,
    /// Input received.
    pub in_head: u64,
    /// Output written to the socket.
    pub written_to: u64,
    /// As in [`SvcClaim::flags`].
    pub flags: u8,
}

/// `POST /v1/svc/release` request (api.md §14.8).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SvcReleaseRequest {
    /// fs_id.
    pub fs: u32,
    /// Service id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub svc: Vec<u8>,
    /// The lease the connection is claimed under.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub lease: Vec<u8>,
    /// Connection id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub conn: Vec<u8>,
    /// Claim token.
    pub token: u64,
    /// Abort the connection instead of requeueing it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub close: Option<bool>,
}

/// A step of a relayed connection, in a commit's `svc` list (api.md §14.5).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SvcStep {
    /// fs_id.
    pub fs: u32,
    /// Service id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub svc: Vec<u8>,
    /// Connection id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub conn: Vec<u8>,
    /// Claim token.
    pub token: u64,
    /// Input acked from (`in_acked`).
    pub in_from: u64,
    /// Input acked to.
    pub in_to: u64,
    /// Output offset of the first record (`out_head`).
    pub out_from: u64,
    /// Output records (formats.md §13.1).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub out: Vec<ByteBuf>,
    /// The new state, sealed kind 9.
    #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
    pub state: Option<Vec<u8>>,
    /// Sticky: the connection may be taken over (svc.md §6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub resumable: Option<bool>,
    /// Sticky: stop sealing input (svc.md §9).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub unseal: Option<bool>,
}

/// A record key to reveal (api.md §14.7).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SvcReveal {
    /// Connection id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub conn: Vec<u8>,
    /// The record's output offset.
    pub off: u64,
    /// The record key `k_r` (32 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub key: Vec<u8>,
}

/// `POST /v1/svc/reveal` request (api.md §14.7).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SvcRevealRequest {
    /// fs_id.
    pub fs: u32,
    /// Service id.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub svc: Vec<u8>,
    /// Keys to reveal (at most 1,000).
    pub reveals: Vec<SvcReveal>,
}

/// `POST /v1/svc/reveal` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct SvcRevealResult {
    /// One code per reveal: 0 revealed, 1 already, 2 not committed, 3 bad key.
    pub results: Vec<u8>,
}

// ---------------------------------------------------------------- admin

/// `POST /v1/admin/status` (admins only).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct ClusterStatus {
    /// `"embedded"` or `"fdb"`.
    pub backend: String,
    /// The database answers reads and writes.
    pub available: bool,
    /// Fully replicated, no degraded processes.
    pub healthy: bool,
    /// FoundationDB redundancy mode (`single`, `double`, `triple`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub redundancy: Option<String>,
    /// Machines (zen-serve nodes) in the cluster.
    pub machines: u32,
    /// `fdbserver` processes.
    pub processes: u32,
    /// Coordinators.
    pub coordinators: u32,
    /// Cluster messages (warnings).
    pub messages: Vec<String>,
}

// ---------------------------------------------------------------- stream

// ---------------------------------------------------------------- integrity

/// `POST /v1/checkpoint/put` request (spec/api.md §15.1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct CheckpointPut {
    /// fs_id.
    pub fs: u32,
    /// Device fingerprint.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub device: Vec<u8>,
    /// The device's next sequence number.
    pub seq: u64,
    /// Sealed checkpoint (kind 11, formats.md §14.2).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub checkpoint: Vec<u8>,
}

/// `POST /v1/checkpoint/put` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct CheckpointVersion {
    /// Versionstamp of the put.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub version: Vec<u8>,
}

/// `POST /v1/checkpoint/heads` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct CheckpointHeads {
    /// fs_id.
    pub fs: u32,
    /// Only these devices (default: every device with checkpoints).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub devices: Option<Vec<ByteBuf>>,
}

/// A device's newest checkpoint.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct CheckpointHead {
    /// Device fingerprint.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub device: Vec<u8>,
    /// Its newest sequence number.
    pub seq: u64,
}

/// `POST /v1/checkpoint/heads` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct CheckpointHeadList {
    /// In device order.
    pub heads: Vec<CheckpointHead>,
}

/// `POST /v1/checkpoint/get` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct CheckpointGet {
    /// fs_id.
    pub fs: u32,
    /// Device fingerprint.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub device: Vec<u8>,
    /// First sequence number.
    pub from: u64,
    /// Last sequence number (default: the head).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub to: Option<u64>,
    /// Max items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub limit: Option<u32>,
}

/// A stored checkpoint.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct CheckpointItem {
    /// Sequence number.
    pub seq: u64,
    /// Sealed checkpoint.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub checkpoint: Vec<u8>,
}

/// `POST /v1/checkpoint/get` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct CheckpointList {
    /// In sequence order.
    pub items: Vec<CheckpointItem>,
    /// A limit cut the list short.
    #[serde(default)]
    pub more: bool,
}

/// `POST /v1/devices/register` request (spec/api.md §15.2).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct DeviceRegister {
    /// Device certificate (formats.md §7.4).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub cert: Vec<u8>,
}

/// `POST /v1/devices/register` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct DeviceRegistered {
    /// Device fingerprint.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub device: Vec<u8>,
}

/// `POST /v1/devices/get` request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct DevicesGet {
    /// Device fingerprints (at most 1,000).
    pub devices: Vec<ByteBuf>,
}

/// A registered device.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct DeviceInfo {
    /// Device fingerprint.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub device: Vec<u8>,
    /// Its user's fingerprint.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub user: Vec<u8>,
    /// Device certificate.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub cert: Vec<u8>,
}

/// `POST /v1/devices/get` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct DeviceList {
    /// Known devices, in request order.
    pub devices: Vec<DeviceInfo>,
}

/// `POST /v1/devices/kem/put` request (spec/api.md §15.2).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct DeviceKem {
    /// Device fingerprint.
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub device: Vec<u8>,
    /// Its FrodoKEM public key (spec/formats.md §7.2).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub kem: Vec<u8>,
}

/// `POST /v1/devices/kem/get` response: the stored keys, in request order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct DeviceKems {
    /// The devices that have one.
    pub kems: Vec<DeviceKem>,
}

/// `POST /v1/lease` request (spec/api.md §16).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct NamedLeasePut {
    /// fs_id.
    pub fs: u32,
    /// Lease name (1–64 bytes).
    #[serde(with = "serde_bytes")]
    #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
    pub name: Vec<u8>,
    /// The current token, to renew or release.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub token: Option<u64>,
    /// Lifetime (default 10,000, at most 600,000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub ttl_ms: Option<u32>,
    /// Give the lease up.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", tsify(optional))]
    pub release: bool,
}

/// `POST /v1/lease` response.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
pub struct NamedLease {
    /// Fencing token.
    pub token: u64,
    /// Expiry version; 0 after a release.
    pub expires_version: u64,
}

/// A WebSocket frame (spec/api.md §9), tagged by `op`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(
    feature = "ts",
    derive(tsify::Tsify),
    tsify(large_number_types_as_bigints)
)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Frame {
    /// Client: authenticate.
    Auth {
        /// Session token.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        token: Vec<u8>,
    },
    /// Client: subscribe to a topic or prefix.
    Sub {
        /// Subscription id.
        id: u32,
        /// fs_id.
        fs: u32,
        /// Topic id.
        #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
        topic: Option<Vec<u8>>,
        /// Topic-id prefix.
        #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
        prefix: Option<Vec<u8>>,
        /// Exclusive start offset; absent = live only.
        #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
        after: Option<Vec<u8>>,
    },
    /// Client: stop a subscription.
    Unsub {
        /// Subscription id.
        id: u32,
    },
    /// Client: ephemeral publish.
    Epub {
        /// fs_id.
        fs: u32,
        /// Topic id.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        topic: Vec<u8>,
        /// Opaque data.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        data: Vec<u8>,
    },
    /// Client: ephemeral subscribe.
    Esub {
        /// Subscription id.
        id: u32,
        /// fs_id.
        fs: u32,
        /// Topic id.
        #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
        topic: Option<Vec<u8>>,
        /// Topic-id prefix.
        #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
        prefix: Option<Vec<u8>>,
    },
    /// Client: push the input of the connections held under a lease
    /// (api.md §14.10).
    SvcSub {
        /// Subscription id.
        id: u32,
        /// fs_id.
        fs: u32,
        /// Service id.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        svc: Vec<u8>,
        /// Handler lease id (16 bytes).
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        lease: Vec<u8>,
    },
    /// Client: `/v1/svc/reveal` over the stream (api.md §14.7).
    SvcReveal {
        /// Request id, echoed by the answer.
        id: u32,
        /// fs_id.
        fs: u32,
        /// Service id.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        svc: Vec<u8>,
        /// Keys to reveal (at most 1,000).
        reveals: Vec<SvcReveal>,
    },
    /// Client: push `ckh` for every new checkpoint head of the fs
    /// (api.md §15.1).
    Cksub {
        /// Subscription id.
        id: u32,
        /// fs_id.
        fs: u32,
    },
    /// Server: acknowledgement.
    Ok {
        /// Subscription id, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", tsify(optional))]
        id: Option<u32>,
        /// The connection id (`/v1/svc/connect` only, api.md §14.9).
        #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
        conn: Option<Vec<u8>>,
    },
    /// Server: a stored event.
    Ev {
        /// Subscription id.
        id: u32,
        /// Topic id.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        topic: Vec<u8>,
        /// Offset.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        offset: Vec<u8>,
        /// Event key token.
        #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
        key_token: Option<Vec<u8>>,
        /// Sealed event.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        envelope: Vec<u8>,
    },
    /// Server: an ephemeral message.
    Eph {
        /// Subscription id.
        id: u32,
        /// Topic id.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        topic: Vec<u8>,
        /// Opaque data.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        data: Vec<u8>,
        /// Sending device fingerprint.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        sender: Vec<u8>,
    },
    /// Server: an error.
    Err {
        /// Subscription id, if any.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", tsify(optional))]
        id: Option<u32>,
        /// Error code.
        code: String,
        /// Message.
        message: String,
        /// `retained`: the topic's `trimmed_to` (api.md §9).
        #[serde(default, with = "serde_bytes", skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array", optional))]
        trimmed_to: Option<Vec<u8>>,
    },
    /// Server: an input chunk of a held connection (api.md §14.10).
    SvcIn {
        /// Subscription id.
        id: u32,
        /// Connection id.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        conn: Vec<u8>,
        /// The chunk's input offset.
        off: u64,
        /// The chunk (formats.md §13.3 when sealed); empty for the EOF.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        data: Vec<u8>,
        /// Sealed by the inbox.
        sealed: bool,
        /// As in `SvcClaim`.
        flags: u8,
    },
    /// Server: the service's ready queue changed.
    SvcReady {
        /// Subscription id.
        id: u32,
    },
    /// Server: the answer to `svc_reveal`.
    SvcRevealed {
        /// The request id.
        id: u32,
        /// One code per reveal, as `SvcRevealResult`.
        results: Vec<u8>,
    },
    /// Server: a device's checkpoint head moved (api.md §15.1).
    Ckh {
        /// Subscription id.
        id: u32,
        /// Device fingerprint.
        #[serde(with = "serde_bytes")]
        #[cfg_attr(feature = "ts", tsify(type = "Uint8Array"))]
        device: Vec<u8>,
        /// Its newest sequence number.
        seq: u64,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auth_methods_have_stable_ids_and_names() {
        for (i, m) in AuthMethod::ALL.into_iter().enumerate() {
            assert_eq!(m.id() as usize, i + 1);
            assert_eq!(AuthMethod::from_id(m.id()), Some(m));
            assert_eq!(AuthMethod::from_name(m.name()), Some(m));
        }
        assert_eq!(AuthMethod::from_id(0), None);
        assert_eq!(AuthMethod::from_id(9), None);
    }

    #[test]
    fn login_names_are_normalized() {
        assert_eq!(
            normalize_login("  Ada@Example.org ").as_deref(),
            Some("ada@example.org")
        );
        assert_eq!(normalize_login("bob_1+x-y").as_deref(), Some("bob_1+x-y"));
        for bad in ["", "   ", "a b", "ada/1", "ádá", "a\u{0}b"] {
            assert_eq!(normalize_login(bad), None, "{bad:?}");
        }
        assert!(normalize_login(&"a".repeat(MAX_LOGIN_LEN)).is_some());
        assert!(normalize_login(&"a".repeat(MAX_LOGIN_LEN + 1)).is_none());
    }

    #[test]
    fn origins_are_validated() {
        for ok in [
            "https://zen.example.org",
            "http://127.0.0.1:8080",
            "https://[::1]:443",
            "http://localhost",
            "https://a-b.example:65535",
        ] {
            assert!(valid_origin(ok), "{ok}");
        }
        for bad in [
            "",
            "zen.example.org",
            "ftp://zen.example.org",
            "https://",
            "https://zen.example.org/",
            "https://zen.example.org/app",
            "https://Zen.example.org",
            "HTTPS://zen.example.org",
            "https://user@zen.example.org",
            "https://zen.example.org:0",
            "https://zen.example.org:65536",
            "https://zen.example.org:080",
            "https://zen.example.org:",
            "https://zen.example.org?x",
            "https://[::1",
            "https://[::1]x",
            "https://zen example.org",
        ] {
            assert!(!valid_origin(bad), "{bad}");
        }
    }

    #[test]
    fn frames_roundtrip() {
        let frames = [
            Frame::Auth {
                token: vec![1, 2, 3],
            },
            Frame::Sub {
                id: 7,
                fs: 1,
                topic: Some(vec![0; 16]),
                prefix: None,
                after: Some(ZERO_OFFSET.to_vec()),
            },
            Frame::Ev {
                id: 7,
                topic: vec![1; 16],
                offset: vec![2; 12],
                key_token: None,
                envelope: vec![0, 0, 9],
            },
            Frame::Ok {
                id: None,
                conn: None,
            },
            Frame::SvcSub {
                id: 3,
                fs: 1,
                svc: vec![5; 16],
                lease: vec![6; 16],
            },
            Frame::SvcReveal {
                id: 4,
                fs: 1,
                svc: vec![5; 16],
                reveals: vec![SvcReveal {
                    conn: vec![7; 16],
                    off: 9,
                    key: vec![8; 32],
                }],
            },
            Frame::SvcIn {
                id: 3,
                conn: vec![7; 16],
                off: 1 << 40,
                data: b"hello".to_vec(),
                sealed: false,
                flags: 1,
            },
            Frame::SvcReady { id: 3 },
            Frame::SvcRevealed {
                id: 4,
                results: vec![0, 3],
            },
            Frame::Cksub { id: 5, fs: 1 },
            Frame::Ckh {
                id: 5,
                device: vec![6; 32],
                seq: 9,
            },
        ];
        for f in frames {
            let back: Frame = from_cbor(&to_cbor(&f)).unwrap();
            assert_eq!(back, f);
        }
    }

    #[test]
    fn crdt_ops_roundtrip() {
        let c = Commit {
            commit_id: vec![9; 16],
            chunks: vec![ChunkPut {
                fs: 1,
                id: vec![3; 16],
                data: vec![4; 60],
            }],
            pages: vec![PagePut {
                fs: 1,
                id: vec![8; 16],
                data: vec![0, 0, 0, 1, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3],
            }],
            crdt_ops: vec![
                CrdtOp::Move {
                    fs: 1,
                    tree: vec![1; 16],
                    node: vec![2; 16],
                    parent: vec![0; 16],
                    hlc: 1 << 40,
                    meta: Some(vec![5; 50]),
                },
                CrdtOp::Write {
                    fs: 1,
                    tree: vec![1; 16],
                    node: vec![2; 16],
                    replaces: vec![],
                    chunks: vec![ByteBuf::from(vec![3; 16])],
                    pages: vec![],
                    manifest: vec![6; 70],
                },
                CrdtOp::Write {
                    fs: 1,
                    tree: vec![1; 16],
                    node: vec![7; 16],
                    replaces: vec![],
                    chunks: vec![],
                    pages: vec![ByteBuf::from(vec![8; 16])],
                    manifest: vec![6; 70],
                },
            ],
            ..Default::default()
        };
        let back: Commit = from_cbor(&to_cbor(&c)).unwrap();
        assert_eq!(back, c);
        // Tagged by "op", like stream frames.
        let v: CborValue = from_cbor(&to_cbor(&c.crdt_ops[0])).unwrap();
        let op = v
            .as_map()
            .unwrap()
            .iter()
            .find(|(k, _)| k.as_text() == Some("op"))
            .map(|(_, v)| v.as_text().unwrap().to_owned());
        assert_eq!(op.as_deref(), Some("move"));
    }

    #[test]
    fn commit_roundtrip_and_bytes_are_cbor_bytes() {
        let c = Commit {
            commit_id: vec![9; 16],
            writes: vec![Write {
                fs: 1,
                key: vec![1; 16],
                value: None,
            }],
            ..Default::default()
        };
        let enc = to_cbor(&c);
        // commit_id is a CBOR byte string (major type 2, length 16 = 0x50).
        assert!(enc.windows(17).any(|w| w[0] == 0x50 && w[1..] == [9; 16]));
        assert_eq!(from_cbor::<Commit>(&enc).unwrap(), c);
    }
}
