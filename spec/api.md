# HTTP / WebSocket API (v1)

The wire contract of zen-serve. It supersedes the draft in `docs/API.md` where the two differ. The storage layout behind it is in [keyspace.md](keyspace.md).

## 1. Conventions

* **Encoding.** Request and response bodies are **CBOR** (RFC 8949), `Content-Type: application/cbor`. Maps use text keys, with the field names below. Byte fields are CBOR byte strings. Integers are unsigned unless noted. `?` marks an optional field, which may be absent or `null`.
* **Methods.** Everything under `/v1` is `POST` with a CBOR body, except `GET /v1/info` and the WebSockets `GET /v1/stream` and `GET /v1/svc/connect` (§14.9).
* **Authentication.** Requests carry `Authorization: Bearer <session token>`, where the token is base64url without padding (§3), or `Authorization: Bearer zen_at_…`, an API token used as is (§3.8, auth.md §9). These requests don't need it: `/v1/info`, `/v1/acl/put`, and the sign-in requests `/v1/auth/challenge`, `/v1/auth/session`, `/v1/auth/password/{params,session}`, `/v1/auth/passkey/session/begin`, `/v1/auth/passkey/session`, `/v1/auth/mtls/session` and `/v1/auth/opaque/login/{start,finish}`.
* **Errors.** An error response is `{code: text, message: text}` with this status:

  | Status | `code` | Retry? |
  |---|---|---|
  | 400 | `bad_request` | no |
  | 401 | `unauthorized` (no or expired session) | after signing in again |
  | 403 | `forbidden` (ACL) | no |
  | 403 | `method_disabled` (the sign-in method is turned off on this server, auth.md §2) | no |
  | 404 | `not_found` (unknown fs, group, …) | no |
  | 409 | `conflict`, `too_old` (read version left the ~5 s window, or a transient storage error) | **yes**, the whole transaction |
  | 409 | `commit_unknown` (the storage could not tell whether the write applied) | only if idempotent: `/v1/commit` with the same `commit_id` is, and so are `/v1/checkpoint/put` and `/v1/devices/register` (§15); otherwise re-read first |
  | 409 | `clock_skew` (an `hlc` is too far ahead, fs.md §3.4) | after fixing the clock |
  | 409 | `stale_op` (an `hlc` is past the horizon or needs too deep an undo, or the operation names a purged node, fs.md §3.4; or a CRDT-row timestamp collision, §13.2) | with a fresh `hlc` (rebase); not for a purged node |
  | 409 | `resync` (a change-feed cursor is older than the kept tombstones, fs.md §5) | with a full sync |
  | 409 | `version_mismatch` (ACL / header CAS), `group_exists`, `commit_id_reused`, `name_taken` (a login name another user holds, auth.md §4.2) | no |
  | 412 | `cursor_moved`, `not_leader`, `claim_lost` | not for this event |
  | 412 | `conn_closed` (a relayed connection is closing, closed or reaped, §14) | no |
  | 412 | `upload_gone` (an upload session that is closed, expired, unknown or another user's, §12.1) | no: open a new session |
  | 410 | `retained` (a log read after an offset below the topic's `trimmed_to`: retention removed events after it, §7.3; the error carries `trimmed_to: bytes(12)`) | from `trimmed_to`, knowing events were lost |
  | 413 | `too_large` | no |
  | 429 | `quota` (a quota or rate limit: groups per topic §8.1, ephemeral publishes §9.1, failed password and recovery sign-ins §3.6, §3.16, §3.18, credentials per user §3.7, §3.8, §3.11, §3.13, §3.15, devices per user §15.2, fs quotas §6, §15.1) | later |
  | 429 | `window` (a relayed connection's unwritten output is at `out_window`, §14.5) | once the node writes; the lease doorbell rings |

* **Ids.** `fs` is the `u32` fs_id. `topic` is a topic id (16·n bytes, 1 ≤ n ≤ 16). `key_token` is 16 bytes. `version` (a value version) is a 10-byte versionstamp. `offset` is a 12-byte event offset (keyspace.md §2). `read_version` is a `u64`.

## 2. `GET /v1/info`

No authentication. Returns:

```
{ server: text, api: 1,
  suites: [1],                       // supported suite ids (spec/suites.md)
  formats: [1],
  features: [text],                  // e.g. "kv", "log", "consume", "ephemeral", "static", "fs", "crdt_rows", "fs_pages", "svc",
                                     //   "checkpoints", "signed_header", "lease", "devices" (§15, §16, §4.4),
                                     //   "fs_cdc", "upload_sessions" (§6, §12.1), "retention" (§7.3)
  cross_origin_isolation: bool,      // DESIGN-3 §4.2
  claimed: bool,                     // an ACL exists
  time_ms: u64,                      // server clock, unix ms (HLC observation, fs.md §2)
  limits: { max_key_bytes, max_value_bytes, max_envelope_bytes, max_commit_bytes,
            max_commit_ops, max_range_items, max_range_bytes,
            idempotency_ttl_secs, session_ttl_secs, claim_ttl_ms, ephemeral_ttl_secs,
            ephemeral_bytes_per_sec, ephemeral_burst_bytes,
            max_groups_per_topic,
            crdt_max_skew_ms, crdt_horizon_secs, crdt_max_redo, crdt_max_depth,
            chunk_grace_secs, checkpoint_keep, upload_ttl_secs, upload_max_ttl_secs },
  content_origins?: [text],          // the content origins (sw.md §1); absent: none
  auth?: { methods: [text], default?: text,      // sign-in methods (auth.md §2); a dormant mtls is left out (auth.md §10)
           origins?: { origins: [text], pinning: bool, host_fallback: bool },     // auth.md §5.5
           passkey?: { rp_id?: text,                    // auth.md §7.1; absent: no origin known yet
                       user_verification: text,         // "required" or "preferred" (auth.md §7.5)
                       algorithms: [int] },             // COSE algorithms, preferred first: [-8, -7, -257]
           password_params?: { m_cost_kib: u32, t_cost: u32, p_cost: u32 } } }   // auth.md §11.2
```

Defaults: `max_key_bytes` 2,048; `max_value_bytes` and `max_envelope_bytes` 90,000; `max_commit_bytes` 8,000,000; `max_commit_ops` 10,000; `max_range_items` 10,000; `max_range_bytes` 8,000,000; `idempotency_ttl_secs` and `session_ttl_secs` 86,400; `claim_ttl_ms` 30,000; `ephemeral_ttl_secs` 60; `ephemeral_bytes_per_sec` 65,536 and `ephemeral_burst_bytes` 1,048,576 (§9.1; a server that doesn't send them has no ephemeral rate limit, which clients read as 0, "no limit"); `max_groups_per_topic` 64; `crdt_max_skew_ms` 60,000; `crdt_horizon_secs` 604,800; `crdt_max_redo` 1,000; `crdt_max_depth` 1,000; `chunk_grace_secs` 86,400; `checkpoint_keep` 1,024 (§15.1); `upload_ttl_secs` 604,800 and `upload_max_ttl_secs` 2,592,000 (§12.1).

* **Range reads** (`/v1/kv/range`, `/v1/log/read`, `tree/children`, `tree/changes`, `dlq/list`, stream subscriptions) return at most `max_range_items` items **and** stop once the items returned hold about `max_range_bytes` of keys and values; either cut sets `more`. A range the server must read whole (`expect_ranges`, `clear_ranges`, a file's versions) returns 413 `too_large` past either cap.

## 3. Sessions

The sign-in methods, their configuration, the credential store and the origin policy are specified in [auth.md](auth.md). Every method ends in a session token, except API tokens, which are bearer tokens themselves (auth.md §9).

### 3.1 `POST /v1/auth/challenge`

`{}` → `{challenge: bytes(32)}`. Challenges are single-use and expire after 60 s. Any node of a cluster accepts a challenge issued by another: a challenge is `nonce(12) ‖ u32 expires_unix ‖ MAC(16)` under a cluster-wide key, and its use is recorded when the session is created. Clients treat it as opaque.

### 3.2 `POST /v1/auth/session`

Device sign-in (method 1, auth.md §6).

```
{ challenge: bytes(32), origin: text,
  user: bytes,          // user's public identity (formats.md §7.2)
  cert: bytes,          // device certificate issued by `user` (formats.md §7.4)
  sig: bytes }          // device signature, purpose zen/v1/sig/session (formats.md §10)
→ Session

Session = { token: bytes(32), expires_unix: u64, user_fp: bytes(32),
            device_fp: bytes(32),   // the device, or for other methods the credential id (auth.md §3)
            method?: text,          // the sign-in method (auth.md §1)
            device_kem?: bool,      // method 1: whether the server holds the device's FrodoKEM key (§15.2)
            sealed_identity?: bytes }   // method 8: the member's sealed identity seed (§3.18)
```

A client signing in with a device key publishes the device's FrodoKEM public key (`/v1/devices/kem/put`, §15.2) when `device_kem` is false, so admins can wrap keyslots to it.

403 `method_disabled` if device keys are off. Otherwise the server checks all of these, or returns 401:
* the challenge is live
* `origin` is one the server accepts (§3.3)
* `user` is a member of the current ACL
* `cert` verifies against `user`, and the certified device is listed under that member
* `sig` verifies with the certified device's signing key

A session is checked again on every request (auth.md §3): it stops working as soon as an ACL version removes its device, or its user for other methods, and while its method is turned off. Sessions are stored (hashed) in the keyspace, so every node of a cluster accepts them. Each node caches a session for up to 10 s.

### 3.4 `POST /v1/auth/logout`

`{}` → `{}`, authenticated. Ends the caller's session. The node that serves the request stops accepting it at once; other nodes stop within 10 s (their session cache).

### 3.3 Origin binding

`origin` is the server origin **as the client sees it**: `scheme://host[:port]`, lowercase, with no trailing slash (auth.md §5). Binding it stops a malicious server from relaying a challenge from the real one. A malformed origin returns 401. The server accepts the union of (auth.md §5.4):
* each `public_origins` entry in its config (7a);
* the **pinned** origins (7b): by default, while `public_origins` is empty, the first origin accepted after the claim is pinned, and only pinned origins are accepted after that;
* the `origins` of the head ACL, when the server's `acl_origins` setting is on (7c).

An origin outside that union is accepted only by the **`Host` fallback**, as `http://<Host>` or `https://<Host>` of the request: while pinning is in force and nothing is pinned yet (the origin is then pinned), or when pinning is off and the union is empty.

  The fallback trusts the `Host` header, which a relaying server chooses when it forwards the request, so it does **not** stop the relay attack above. Pinning narrows that to the first contact after the claim; a claim that carries `origin` (§4.1) closes it. It is for development and first set-up: a production server sets `public_origins`, and prints a multi-line warning at start-up while it is empty. `/v1/info` `auth.origins.host_fallback` says whether the fallback is open right now.

### 3.5 `POST /v1/auth/password/params`

Method 6, the password-derived key (auth.md §11). No session.

```
{ name: text } → { salt: bytes(32), m_cost_kib: u32, t_cost: u32, p_cost: u32 }
```

* `name` is normalized (auth.md §4.2); a name that doesn't normalize returns 400.
* A registered name returns its salt and parameters. An unknown name returns the configured parameters and a fake salt that is the same on every call (auth.md §4.2).
* 403 `method_disabled` if password keys are off.

### 3.6 `POST /v1/auth/password/session`

```
{ name: text, challenge: bytes(32), origin: text,
  sig: bytes }            // password-derived key, purpose zen/v1/sig/password-session (formats.md §7.5, §10)
→ Session (§3.2)
```

* 403 `method_disabled` if password keys are off. 400 for a name that doesn't normalize.
* 429 `quota` while the login name is locked for method 6 after too many failures (auth.md §11.3; method 3 counts separately).
* 401 for a dead or spent challenge, or an origin the policy refuses (§3.3).
* 401 `unauthorized` with one message, "unknown login name or wrong password", for every credential failure: unknown name, bad signature, user no longer a member. Each one counts towards the lock.
* The session's `device_fp` is the password credential's id, and `method` is `password_key`.

### 3.7 `POST /v1/auth/password/set`

Register or replace the caller's password-derived key. Needs a session of the user, not an API token (403).

```
{ name: text, salt: bytes(32), m_cost_kib: u32, t_cost: u32, p_cost: u32,
  identity: bytes }       // the key's public identity (formats.md §7.2)
→ { id: bytes(32) }       // the new credential id
```

* 400: a name that doesn't normalize, a salt that isn't 32 bytes, parameters outside the registration floor and ceilings (formats.md §7.5), or an identity that doesn't decode.
* 409 `name_taken`: another user holds the name. 429 `quota`: the user holds 100 credentials.
* The user's previous password credential, if any, is deleted with its sessions (auth.md §11.2).

### 3.8 `POST /v1/auth/tokens/create`

Method 4, API tokens (auth.md §9). Admins only, signed in interactively (403 otherwise). 403 `method_disabled` if API tokens are off.

```
{ user: bytes(32),          // the member the token acts as
  label?: text,             // at most 128 bytes
  expires_unix?: u64,       // absent: never
  scope?: { grants: [{ fs: u32, topic?: bytes, rights: [text] }],
            admin?: bool } }   // absent: the member's full rights (auth.md §9.1)
→ { token: text,            // "zen_at_" ‖ base64url(32-byte secret): shown only here
    id: bytes(32),          // the credential id
    expires_unix?: u64 }
```

* 400: `user` is not a member of the head ACL, `expires_unix` is not in the future, or the label is too long. 429 `quota`: the member holds 100 credentials.
* 400 for a bad `scope`: more than 64 grants, an fs the server doesn't serve, a right unknown for its kind (`read`, `write` without `topic`; `read`, `append`, `consume` with it), a grant with no rights, or a `topic` prefix that is not a multiple of 16 bytes or is longer than 256 bytes (an empty prefix covers every topic of the fs).
* **Scope.** A scoped token has the intersection of its member's rights in the head ACL and its scope, re-evaluated on every request (auth.md §9.1). Routes outside the scope return 403.
* **Use.** The token is sent as is, `Authorization: Bearer zen_at_…`, on every request, with no session. On the stream (§9), the `auth` frame's `token` is the UTF-8 bytes of the same text.
* A request with a token that is unknown, revoked, expired, or whose member left the ACL returns 401, as does any token while the method is off.
* Tokens are listed and revoked through §3.9. `/v1/auth/logout` with a token returns 400.

### 3.9 `POST /v1/auth/credentials/list` and `/v1/auth/credentials/remove`

The credential store (auth.md §4). Need a session, not an API token or a share link (403).

```
list:   { user?: bytes(32) }   // absent: the caller's own; another member's needs admin (403)
→ { credentials: [{ id: bytes(32), method: text, created_unix: u64,
                    expires_unix?: u64, label?: text,
                    last_used_unix?: u64,         // passkeys, certificates, OPAQUE: the last sign-in
                    scope?: { grants: [{ fs: u32, topic?: bytes, rights: [text] }],
                              admin?: bool },     // API tokens issued with a scope (§3.8)
                    share?: { fs: u32, live: bool } }] }   // share links (§17)
remove: { id: bytes(32) } → {}
```

* `list` returns metadata only, never keys, salts or secret hashes. Device keys are not in the store; they are listed in the ACL.
* `remove` deletes a credential of the caller, or as an admin of any member, and ends its sessions (auth.md §3). An id that doesn't exist, or belongs to another member when the caller isn't an admin, returns 404 `not_found`.

### 3.10 `POST /v1/admin/origins/get` and `/v1/admin/origins/set`

Admins only (403 otherwise). The origin policy (auth.md §5).

```
get: {} → { public_origins: [text],   // 7a, from the config
            pinned: [text],           // 7b, the pinned set (kept even while 7b is not in force)
            acl_origins: [text],      // 7c, the head ACL's origins
            pinning: bool,            // 7b is in force
            pinning_always: bool,     // origin_pinning_always is set
            acl: bool,                // 7c is on
            accepted: [text],         // the union in force, canonical first
            host_fallback: bool }     // other origins are accepted from the Host header
set: { pinned: [text] } → {}          // replace the pinned set; [] unpins
```

`set` takes at most 16 distinct, well-formed origins (400 otherwise). It doesn't end existing sessions.

### 3.11 `POST /v1/auth/passkey/register/begin` and `/v1/auth/passkey/register/finish`

Method 2, passkeys (auth.md §7.2): add a passkey to the caller. Need a session, not an API token (403). 403 `method_disabled` if passkeys are off.

```
begin:  {} → { challenge: bytes(32),       // a challenge as in §3.1, for clientDataJSON
               rp_id: text,                // rp.id (auth.md §7.1)
               user_handle: bytes(32),     // user.id: the caller's user fingerprint
               algorithms: [int],          // pubKeyCredParams, preferred first: [-8, -7, -257]
               exclude: [bytes],           // excludeCredentials: the caller's passkeys under rp_id
               user_verification: text }   // "required" or "preferred"
finish: { attestation_object: bytes,       // response.attestationObject
          client_data_json: bytes,         // response.clientDataJSON, as the browser wrote it
          label?: text }                   // at most 128 bytes
→ { id: bytes(32) }                        // the passkey's credential id in the store (auth.md §4.1)
```

* Both return 400 while the server has no rp id (auth.md §7.1), with a message saying how to establish an origin.
* `finish` returns 401 for a challenge that isn't live or is spent, a malformed origin, or one the origin policy refuses (§3.3). The origin may be pinned (auth.md §5.2).
* `finish` returns 400 for anything else the verification refuses (auth.md §7.2): the client data's type or challenge, the rp id hash, the flags (user verification per `passkey_require_uv`), an unsupported algorithm, malformed bytes, a label over 128 bytes, or a credential id that is already registered. The attestation statement is not verified.
* 429 `quota`: the caller holds 100 credentials. The request body may be up to 64 KiB.
* The passkey is listed and removed through §3.9.

### 3.12 `POST /v1/auth/passkey/session/begin` and `/v1/auth/passkey/session`

Method 2, passkeys (auth.md §7.3): sign in. No session. 403 `method_disabled` if passkeys are off.

```
begin:   { user?: bytes(32) }               // a user fingerprint; absent: a discoverable sign-in
→ { challenge: bytes(32),                   // for clientDataJSON
    rp_id: text,                            // rpId
    allow: [bytes],                         // allowCredentials: the user's passkeys under rp_id; [] without user
    user_verification: text }               // "required" or "preferred"
session: { credential_id: bytes,            // rawId
           authenticator_data: bytes,       // response.authenticatorData
           client_data_json: bytes,         // response.clientDataJSON
           signature: bytes,                // response.signature
           user_handle?: bytes }            // response.userHandle, if any
→ Session (§3.2)
```

* `begin` returns 400 while the server has no rp id (auth.md §7.1), and 400 for a `user` that isn't 32 bytes. A `user` who isn't a member gets an empty `allow`.
* `session` returns 401 when any check of auth.md §7.3 fails: the challenge (live, issued by this cluster, not spent), the origin (§3.3), an unknown passkey, a user no longer a member, a mismatched `user_handle`, the client data's type, the rp id hash, the flags, the signature, or a signature counter that didn't increase (a possible clone, auth.md §7.4).
* The session's `device_fp` is the passkey's credential id, and `method` is `passkey`. Any challenge from §3.1 works as well as the one `begin` returns.

### 3.13 `POST /v1/auth/mtls/register`

Method 5, TLS client certificates (auth.md §10.3): bind a certificate to a member. Needs a session, not an API token (403). 403 `method_disabled` if `mtls` is off. Works while the method is dormant.

```
{ user?: bytes(32),       // the member; absent: the caller. Another member's needs admin (403)
  cert?: bytes,           // the certificate, DER or PEM; absent: the one this connection presents.
                          // Uploading one needs admin (403)
  label?: text }          // at most 128 bytes
→ { id: bytes(32) }       // the credential id: SHA-256 of the certificate's SubjectPublicKeyInfo
```

* Without `cert`, the certificate is the request's own (auth.md §10.4, step 2): the one the native TLS handshake verified, or from a trusted proxy the forwarded one. A request from an untrusted address that carries the proxy header gets 401 (auth.md §10.2).
* 400: no certificate on the connection and none uploaded, a certificate that doesn't parse, a `user` that isn't 32 bytes or isn't a member of the head ACL, a label over 128 bytes, or a key that is already registered, to anyone.
* 429 `quota`: the member holds 100 credentials.
* The registration is listed and removed through §3.9; removing it ends its sessions.

### 3.14 `POST /v1/auth/mtls/session`

Method 5 (auth.md §10.4): sign in with the request connection's client certificate. No session.

```
{} → Session (§3.2)
```

* 403 `method_disabled` if `mtls` is off.
* 401: the method is dormant (neither native client certificates nor a trusted proxy are set up, auth.md §10); no certificate on the connection; the proxy header from an untrusted address, or one that doesn't parse; an unregistered certificate; a user no longer a member.
* Natively, a certificate that doesn't verify against `[tls] client_ca` (another CA, expired, not for client authentication, a key or signature outside auth.md §10.1, such as RSA below 2048 bits) fails the TLS handshake before any request.
* The session's `device_fp` is the credential id, and `method` is `mtls`. The token works on any connection and any node, like every session.

### 3.15 `POST /v1/auth/opaque/register/start` and `/v1/auth/opaque/register/finish`

Method 3, OPAQUE (auth.md §8.2): register or replace the caller's OPAQUE password. Need a session of the user, not an API token (403). 403 `method_disabled` if `opaque` is off.

```
start:  { name: text,
          request: bytes(32) }        // RegistrationRequest
→ { response: bytes(64),              // RegistrationResponse
    m_cost_kib: u32, t_cost: u32, p_cost: u32 }   // Argon2id parameters to register with: the configured ones
finish: { name: text,                 // the same name as in start
          upload: bytes(192),         // RegistrationUpload: the record
          m_cost_kib: u32, t_cost: u32, p_cost: u32 }   // the parameters the client used
→ { id: bytes(32) }                   // the new credential id
```

* 400: a name that doesn't normalize (auth.md §4.2), a `request` or `upload` of the wrong size or encoding, parameters outside the registration floor and ceilings (formats.md §6).
* 409 `name_taken`: another user holds the name, for either password method. 429 `quota`: the user holds 100 credentials (`finish`).
* `start` stores nothing. `finish` deletes the user's previous OPAQUE credential, if any, with its sessions (auth.md §8.2).
* The credential is listed and removed through §3.9.

### 3.16 `POST /v1/auth/opaque/login/start` and `/v1/auth/opaque/login/finish`

Method 3 (auth.md §8.3): sign in. No session. 403 `method_disabled` if `opaque` is off.

```
start:  { name: text,
          origin: text,               // the server origin as the client sees it (§3.3), in the OPAQUE context
          request: bytes(96) }        // CredentialRequest (KE1)
→ { response: bytes(320),             // CredentialResponse (KE2); a fake record's for an unknown name
    state: bytes,                     // the sealed login state, opaque to the client
    m_cost_kib: u32, t_cost: u32, p_cost: u32 }   // the credential's Argon2id parameters
finish: { state: bytes,               // from start, unchanged
          finalization: bytes(64) }   // CredentialFinalization (KE3)
→ Session (§3.2)
```

* `start`: 400 for a name that doesn't normalize or a `request` of the wrong size or encoding; 401 for a malformed origin; 429 `quota` while the login name is locked for method 3 (auth.md §8.5; method 6 counts separately). Every `start` counts as a failed attempt until a `finish` succeeds. An unknown name gets a response of the same shape, and the configured parameters.
* `finish` may go to any node of the cluster. 401 for a state that is expired (60 s), already used, altered or from another cluster; for an origin the policy refuses (§3.3), which may also pin the origin (auth.md §5.2); and, with one message, "unknown login name or wrong password", for every credential failure: an unknown name, a wrong finalization, a credential removed or replaced since `start`, a user no longer a member.
* The session's `device_fp` is the OPAQUE credential's id, and `method` is `opaque`.

### 3.17 `POST /v1/auth/recovery/set`

Method 8, recovery keys (auth.md §16.1): set up or replace the caller's recovery key. Needs an interactive session of the user: an API token or a share link gets 403. 403 `method_disabled` if `recovery_keys` is off.

```
{ cert: bytes,            // the recovery device's certificate, issued by the caller (formats.md §7.4)
  sealed: bytes(72) }     // the member's identity seed, sealed (formats.md §7.7)
→ { id: bytes(32),        // the credential id: the recovery device's fingerprint
    replaced?: bytes(32) } // the previous recovery credential's id, now deleted
```

* 400: `cert` doesn't verify against the caller's member identity in the head ACL, or `sealed` isn't 72 bytes.
* 409 `conflict`: the device is registered to another user. 429 `quota`: the user holds 100 credentials, or 64 registered devices.
* In one transaction: the device is registered (§15.2), the credential stored, and the user's previous recovery credential deleted with its sessions. Setting up the same device again replaces its sealed seed.

### 3.18 `POST /v1/auth/recovery/session`

Method 8 (auth.md §16.2): sign in with a recovery key. No session. 403 `method_disabled` if `recovery_keys` is off.

```
{ device: bytes(32),      // the recovery device's fingerprint
  challenge: bytes(32), origin: text,
  sig: bytes }            // the recovery device's signature, purpose zen/v1/sig/recovery-session (formats.md §7.7, §10)
→ Session (§3.2), with sealed_identity
```

* 429 `quota` while the client's address is locked for method 8 after too many failures (auth.md §16.3).
* 401 for a dead or spent challenge, or an origin the policy refuses (§3.3).
* 401 `unauthorized` with one message, "unknown or wrong recovery key", for every credential failure: an unknown device, a bad signature, a user no longer a member. Each one counts towards the lock.
* The session's `device_fp` is the recovery device's fingerprint, `method` is `recovery_key`, and `sealed_identity` the stored sealed seed.

### 3.19 `POST /v1/auth/recovery/identity`

Method 8 (auth.md §16.2): the caller's sealed identity seed, to restore the identity with the code in a session of another method.

```
{} → { device: bytes(32),   // the recovery device's fingerprint, in the AAD (formats.md §7.7)
       sealed: bytes(72) }
```

* Needs an interactive session of the user (403 otherwise). 403 `method_disabled` if `recovery_keys` is off. 404 `not_found` if the user has no recovery credential.

## 4. ACL and fs headers

### 4.1 `POST /v1/acl/put`

```
{ acl: bytes,            // signed ACL (formats.md §9)
  claim?: text,          // the claim token; required exactly for version 1
  origin?: text }        // version 1 only: the server origin as the claiming client sees it
→ { version: u64 }
```

* The ACL is authenticated by its own signature, so this request needs no session.
* **`origin`** is pinned with the claim when first-contact pinning is in force and nothing is pinned yet (auth.md §5.2); otherwise it is ignored. A malformed `origin` returns 400 and nothing is stored. Later versions ignore it.
* **Bootstrap.** While no ACL exists, the server keeps a random **claim token**. It prints the token at start-up and stores it in `<data_dir>/claim-token` (mode 0600). Version 1 is accepted only together with that token. Once version 1 commits, every node of the cluster forgets its token and deletes its `claim-token` file: the node that accepted it at once, every other node as soon as it sees the new ACL, and a node that was down when it next starts.
* Validation rules: formats.md §9.3.
* The version CAS failing returns 409 `version_mismatch`.

### 4.2 `POST /v1/acl/get`

`{from?: u64}` → `{head: u64, entries: [bytes]}`. Returns the signed ACLs from version `from` (default: `head`) up to `head`, in order, so clients can verify the chain (G1). Needs a session.

### 4.3 `POST /v1/fs/list`

`{}` → `{fs: [{id: u32, rights: [text]}]}`: the configured filesystems on which the caller has at least one right (fs or topic).

### 4.4 `POST /v1/fs/header/get` and `/v1/fs/header/put`

```
get: {fs, device?: bytes(32)}               → {header: bytes?, version: bytes(10)?, extras?: [bytes]}
put: {fs, header: bytes, expect: bytes(10)?, extras?: [bytes]} → {version: bytes(10)}
```

* `get` needs fs `read`, or admin. With `device`, `extras` holds the extras (formats.md §12.2) of the header's device slots whose `recipient_fp` is `device`, read with the header, in slot order.
* `put` needs admin. `expect` absent means "must not exist yet". A mismatch returns 409 `version_mismatch`.
* **Extras on `put`** (formats.md §12.2): the server lists the `frodo_ct_fp` of the new header's device slots. Each extra in `extras` must be named by one (400 otherwise), and every named one must be in `extras` or already stored (400 otherwise). In the header's transaction, it stores the extras sent and deletes the stored ones no slot names. The server learns the stored extras from the stored header's slots, so it reads none of them. A header that doesn't decode as formats.md §12 or §12.1 names no extras (clients refuse such a header anyway). The request body may hold 256 extras: its limit is 8 MiB.
* The header (keyslots and epoch chain, formats.md §12) is opaque to the server, except in its signed form (formats.md §12.1, feature `"signed_header"`): a `header` starting with `0x80` is checked by the acceptance rules of formats.md §12.1 against the stored header and the current ACL. A malformed one, a wrong `version` or `prev`, a signer who isn't an admin, a signature that doesn't verify, or an unsigned header replacing a signed one returns 400 `bad_request`, and nothing is stored.

## 5. KV

| Endpoint | Request | Response |
|---|---|---|
| `/v1/grv` | `{}` | `{read_version}` |
| `/v1/kv/get` | `{fs, keys: [bytes], read_version?}` | `{read_version, items: [{key, value: bytes?, version: bytes(10)?}]}` |
| `/v1/kv/range` | `{fs, begin: bytes, end: bytes?, limit?, reverse?, read_version?}` | `{read_version, items: [{key, value, version}], more: bool}` |

* Everything needs fs `read`.
* `keys` and range bounds are **stored keys** (formats.md §3.2). `value` is the sealed value, without the stored versionstamp; `version` is that versionstamp.
* `/v1/kv/get` returns one item per requested key, in request order, with `value` and `version` null for a missing key.
* `/v1/kv/range` reads `[begin, end)`, with `end` absent meaning the end of the fs.
  * `limit` defaults to and is capped by `max_range_items`; `max_range_bytes` caps the response as well (§2).
  * `more` means a limit cut the range short. To continue, set `begin` to the last key ‖ `0x00` (or `end` to the last key, when `reverse`).
* **Snapshots.** Reads at the same `read_version` see one consistent snapshot. If `read_version` is absent, the server takes a fresh one and returns it.
  * A `read_version` must come from `/v1/grv` or an earlier read response.
  * A read version older than about 5 s returns 409 `too_old`.

## 6. Commit: the only write path

```
POST /v1/commit
{ commit_id: bytes(16),
  read_version?: u64,                                       // short mode
  read_conflicts?: [{fs, begin: bytes, end: bytes?}],
  expect?: [{fs, key: bytes, version: bytes(10)?}],         // long mode; version null = key must be absent
  expect_ranges?: [{fs, begin: bytes, end: bytes?, hash: bytes(32)}],
  writes?: [{fs, key: bytes, value: bytes?}],               // value null = delete
  clear_ranges?: [{fs, begin: bytes, end: bytes?}],
  append?: [{fs, topic: bytes, key_token: bytes(16)?, envelope: bytes}],
  consume?: [{fs, group: bytes, partition?: u32, key_token: bytes(16)?,
              from: bytes(12), to: bytes(12), token: u64}],
  chunks?: [{fs, id: bytes(16), data: bytes}],              // filesystem chunks (fs.md §4.1)
  pages?: [{fs, id: bytes(16), data: bytes}],               // chunk-list pages (fs.md §4.1, formats.md §11.6)
  upload?: {fs, session: bytes(16)},                        // the upload session its chunks and pages go under (§12.1)
  crdt_ops?: [CrdtOp],                                      // filesystem operations (fs.md §3, §4), CRDT rows (§13)
  svc?: [SvcStep],                                          // relayed-service steps (§14.5)
  fence?: [{fs, name: bytes, token: u64}],                 // fenced leases the commit depends on (§16)
  holds?: [{fs, topic: bytes, name: bytes(16), offset?: bytes(12)}] }  // retention holds (§7.3); no offset = release
→ { commit_version: u64, versionstamp: bytes(10), appended: [bytes(12)], dots: [bytes(12)],
    set_dots: [bytes(12)] }                                  // one per `add`, in order (§13)

CrdtOp = {fs, tree: bytes(16), op: "move",  node: bytes(16), parent: bytes(16), hlc: u64, meta?: bytes}
       | {fs, tree: bytes(16), op: "meta",  node: bytes(16), hlc: u64, meta: bytes}
       | {fs, tree: bytes(16), op: "write", node: bytes(16), replaces?: [bytes(12)],
                                            chunks?: [bytes(16)], pages?: [bytes(16)], manifest: bytes}
       | {fs, op: "row", object: bytes, hlc: u64, alive: bool, value: bytes}                 // CRDT rows (§13)
       | {fs, op: "lww", object: bytes, field: bytes(16), hlc: u64, value?: bytes}
       | {fs, op: "ctr", object: bytes, field: bytes(16), actor: bytes(16), seq: u64, value: bytes}
       | {fs, op: "add", object: bytes, field: bytes(16), elem: bytes(16), value: bytes}
       | {fs, op: "rem", object: bytes, field: bytes(16), elem: bytes(16), dots: [bytes(12)]}
```

The whole commit is **one storage transaction**: all of it applies, or none of it.

1. **Idempotency.** If `commit_id` already committed, the stored result is returned and nothing is applied again. The record is kept for `idempotency_ttl_secs` (default 24 h, G13). A `commit_id` reused by a different device returns 409 `commit_id_reused`.
2. **Permissions and limits.** Writes, clears and fences need fs `write`. `expect` and `expect_ranges` need fs `read`. Appends and holds need topic `append`; consumes and `svc` steps need topic `consume`. Then sizes and quotas are checked: at most `max_commit_ops` operations, and at most `max_commit_bytes` counting every payload plus 512 bytes per operation for its keys and index entries.
3. **Short mode.** With `read_version`, the transaction runs at that version, and every `read_conflicts` range conflicts with any write committed after it. That gives full serializability, including phantoms. Anything else the server reads (cursors, leases, idempotency) is checked the same way. A conflict returns 409 `conflict`.
4. **Long mode.**
   * Each `expect` key is re-read: its version must equal `version`, or the key must be absent when `version` is null.
   * Each `expect_ranges` range is re-read, and its hash must equal `hash`, where
     `hash = H("zen/v1/range-hash", concat over the range in key order of lp(stored_key) ‖ version(10))`, with `H(label, x) = BLAKE3.derive_key(label, x)`.
   * A range with more than `max_range_items` items, or more than `max_range_bytes` of keys and values, returns 413.
   * Any mismatch returns 409 `conflict`.
5. **Clears**, then **writes**. `clear_ranges` apply first (each range at most `max_range_items` keys and `max_range_bytes`, else 413), then `writes`, where the last write to a key wins.
6. **Fences** (§16) are checked first, in order: each named lease is read normally, and must hold `token`, name the caller's device as holder, and not have expired or been released at the commit's read; otherwise 412 `claim_lost`, and nothing applies. A server without the feature `"lease"` refuses `fence` (400). **Consumes** (§8.3) are processed next, in order. Then the **`svc` steps** (§14.5), in order; each step and each of its output records count as one operation, and the records and state toward `max_commit_bytes`.
7. **Appends.** Each append gets offset `versionstamp ‖ u16(i)`, with `i` its index in `append`. Appends become visible only when the commit commits, so events published inside an aborted transaction never exist. **Holds** (§7.3) apply after them, in order, each counting as one operation; a server without the feature `"retention"` refuses `holds` (400).
8. **Chunks** are stored (each needs fs `write`, at most `max_value_bytes`).
9. **CRDT operations** apply in list order (fs.md §3, §4); each needs fs `write`. `meta` is at most `max_value_bytes`; so is a `write`'s `manifest` plus 16 bytes per entry of `chunks` or `pages` (the stored version holds both, keyspace.md §3.6). That bounds an inline file at about `max_value_bytes / 32` chunks, and a paged one at about `max_value_bytes / 64` pages (fs.md §4). A `write` carries `chunks` or `pages`, never both (400). Chunks apply before pages, and pages before the operations, so a commit can upload a file's last chunks, its last page and its `write` together. Each page counts as one operation toward `max_commit_ops`, and its data plus 48 bytes per chunk it lists (the reference counts it adds) toward `max_commit_bytes`. A server without the feature `"fs_pages"` refuses `pages` (400), and one without `"fs_cdc"` refuses pages of form 2 (formats.md §11.6, 400). With `upload` (§12.1), every chunk and page the commit puts is also referenced by that session; a server without the feature `"upload_sessions"` refuses the field (400). Each `write` gets the dot `versionstamp ‖ u16(i)`, where `i` is its index among the commit's writes, returned in `dots`. A replayed commit returns the same `dots`. The CRDT-row operations `row`, `lww`, `ctr`, `add` and `rem` follow §13.2; each `add` gets the dot `versionstamp ‖ u16(i)`, where `i` is its index among the commit's `add`s, returned in `set_dots`, and a replayed commit returns the same `set_dots`. A server without the feature `"crdt_rows"` refuses them (400).

## 7. Log

### 7.1 `POST /v1/log/append`

`{commit_id, append: [...]}`: shorthand for a commit with only `append`. Same response as §6.

### 7.2 `POST /v1/log/read`

```
{fs, topic: bytes, after?: bytes(12), key_token?: bytes(16), limit?}
→ {events: [{offset: bytes(12), key_token: bytes(16)?, envelope: bytes}], more: bool, trimmed_to?: bytes(12)}
```

* Returns events strictly after `after`, which defaults to the zero offset. With `key_token`, it returns only that key's events.
* Needs topic `read`.
* A non-zero `after` below the topic's `trimmed_to` returns 410 `retained` (§7.3): retention removed events the reader hasn't seen. The zero offset reads from the oldest kept event and never fails this way.
* `trimmed_to` is the topic's, when retention has removed events: the topic reached at least it (formats.md §14.4).

### 7.3 Retention

Events are removed oldest first, once their topic is over a byte cap or they are older than an age cap. The rules come in layers, and the stricter rule always wins; each dimension (age, bytes) is worked out separately, and an absent limit means none.

| Layer | Set by | Scope |
|---|---|---|
| forced | the operator, `[retention] max_age` / `max_bytes` (operations.md §10) | every topic; binds admins too |
| admin | an admin, this section | one topic (`ra`), or the fs (`raf`) |
| member | a member with topic `append` | one topic (`rt`) |
| default | the operator, `[retention] default_max_age` / `default_max_bytes` | every topic without an admin rule; shipped as 1 GiB of bytes |

```
admin     = admin's topic rule, else admin's fs rule     // the narrower admin rule replaces the wider one
base      = admin, else default                          // an admin may raise the default
effective = min(forced, base, member)
```

* **Age** is measured on the commit-version clock (keyspace.md §2): an event is older than `max_age_secs` once the current version passes its offset's version by `max_age_secs × 1,000,000`. No wall clock is trusted.
* **Bytes** are the topic's `tb` counter (keyspace.md §3.2): each event counts its envelope plus the topic id, as fs quotas do.
* **The floor.** Outside a forced trim, no event is removed that a consumer group on the topic hasn't delivered and committed:
  * `sequential`, `single_key`: the first event after the committed cursor.
  * `partitioned`: the first event of each partition after that partition's cursor; an idle partition holds nothing back.
  * `per_key`: the oldest entry of the ready list.
  * `broadcast` groups keep no server cursor and hold nothing back. Their readers, and subscribers, learn of a loss through 410 `retained`.
  * **A retention hold** (`rh`, keyspace.md §3.2): the first event after the hold's offset. A hold is how a client keeps events that aren't covered elsewhere yet, such as a document's updates newer than its last snapshot (zendb.md §20.5).
* **Holds** are set in a commit (`holds`, §6), which needs topic `append`:
  * `name` is a 16-byte token the client picks. A topic has at most 16 holds; a 17th returns 429 `quota`.
  * A hold only moves forward: an offset older than the stored one leaves it. So two clients moving one hold need no coordination.
  * No `offset` releases the hold.
  * The hold is read in the commit's transaction and the trim's with conflict tracking, so a hold set while a trim runs either comes first (and holds) or conflicts.
* The sweeper (every `sweep_interval_secs`, on every node) trims each topic over its effective policy down to its floor, in batches of at most 1,000 events per transaction. Each batch is idempotent, so nodes sweeping at once remove every event once.
* A trim removes the keys listed in keyspace.md §3.2, moves the fs quota counter down, and raises `trimmed_to`. DLQ entries hold copies of their events, so they are kept.
* **A consumer behind `trimmed_to`** (only after a forced trim) continues from the oldest kept event: the next `/v1/consume/next` delivers it, and a `per_key` key whose pending event was removed moves to its next kept event, losing its claim.

#### `POST /v1/log/retention/set`

```
{fs, topic?: bytes, admin?: bool, max_age_secs?: u64, max_bytes?: u64} → {}
```

* Without `admin`, sets the member rule of `topic`. Needs topic `append`. Without `topic`, 400.
* With `admin: true`, sets the admin rule of `topic`, or of the fs when `topic` is absent. Admins only (interactive sessions, as §4).
* Neither limit given clears the rule. A limit of 0 is refused (400): to keep nothing, trim.

#### `POST /v1/log/retention/get`

```
{fs, topic: bytes}
→ {effective: policy, forced?: policy, default?: policy, admin_fs?: policy, admin_topic?: policy,
   member?: policy, bytes: u64, trimmed_to?: bytes(12), holds: [{name: bytes(16), offset: bytes(12)}]}
```

`policy` is `{max_age_secs?, max_bytes?}`. Needs topic `read`.

#### `POST /v1/log/trim`

```
{fs, topic: bytes, before?: bytes(12), force?: bool}
→ {trimmed: u64, trimmed_to?: bytes(12), passed: [bytes], passed_holds: [bytes(16)]}
```

* Admins only. Trims now: every event below `before`, or what the effective policy removes when `before` is absent.
* Without `force`, stops at the floor. With `force`, passes it: `passed` names the groups whose undelivered events were removed, and `passed_holds` the holds whose events were.
* Runs in batches until done; `trimmed` counts the events removed.

## 8. Consumer groups

### 8.1 `POST /v1/consume/groups`

```
{ fs, group: bytes(1..64), topic: bytes,
  mode: "broadcast" | "sequential" | "partitioned" | "per_key" | "single_key",
  partitions?: u32,        // partitioned: 1..=256
  key_token?: bytes(16),   // single_key
  max_inflight?: u32,      // events handed out per `next`; default 1
  max_attempts?: u32,      // default 5; 0 = unlimited
  on_poison?: "dlq" | "block",   // default "dlq" (G7)
  start?: "earliest" | "latest" } // default "earliest"
→ {created: bool}
```

* A group is **immutable** (G8). Creating it again with identical parameters returns `created: false`. Different parameters return 409 `group_exists`.
* A topic holds at most `max_groups_per_topic` groups (every append pays for each one); the next creation returns 429 `quota`.
* Needs topic `consume`.
* `broadcast` stores only the definition. Its members read the log with their own cursors (§7.2, §9).
* **Partitions.** `partitioned` assigns an event to partition `u128_be(key_token) mod partitions`. Events with no key go to partition 0. Appends after the group's creation are indexed by partition (keyspace.md §3.3), so finding a partition's next event costs one read; events from before the creation are scanned once.
* A `per_key` group starting at `earliest` puts every key's first event on the ready list. A topic with more than 100,000 events returns 413; use `latest` instead.
* `per_key` and `single_key` groups only see events that have a `key_token`.

### 8.2 Leases (`sequential`, `partitioned`, `single_key`)

```
POST /v1/consume/lease    {fs, group, partition?: u32, token?: u64, ttl_ms?: u32}
→ {token: u64, expires_version: u64, cursor: bytes(12)}
POST /v1/consume/release  {fs, group, partition?, token}  → {}
```

* **Acquire or renew.** If the lease is empty, expired or released, the caller gets it with `token = previous token + 1`.
  * If the caller passes the current `token` and holds the lease, it's renewed with the same token.
  * Otherwise the response is 412 `not_leader`.
* `ttl_ms` defaults to 10,000. Expiry is measured in versions (DESIGN-3 §3.1). Expiry is never early. It can be late by a second or two: on an idle FoundationDB cluster the version clock advances in steps.

### 8.3 Delivery and the consume step

```
POST /v1/consume/next
{fs, group, partition?, token?, limit?, wait_ms?}
→ {events: [{offset, key_token?, envelope, from: bytes(12), token: u64, attempts: u32}]}
```

* **Lease modes.** `token` must be the current lease token, or the response is 412 `not_leader`. The response holds the next `min(limit, max_inflight)` events of the partition after its cursor. `from` is the cursor that the event's consume step must present.
  * For the first event, `from` is the cursor itself.
  * For each later prefetched event, `from` is the previous event's offset.
  * This is the **delivery gate**: an event is never handed out before the cursor reaches its predecessor, except as prefetch to the lease holder, and commits must still land in order.
* **`per_key`.** No lease is needed. The server takes up to `limit` keys from the front of the ready list that have no live claim, oldest pending event first. For each key it creates a claim with a fresh `token`, valid for `claim_ttl` (30 s by default), and returns the key's next event, with `from` = the key's last committed offset.
* **Long-polling.** With `wait_ms` (≤ 30,000) and nothing to deliver, the request waits for an append to the topic.
* **Consume step.** A consume entry in a commit, `{group, partition | key_token, from, to, token}`, checks four things and advances atomically with the rest of the commit:
  1. The token is current: the lease (412 `not_leader`) or the key's claim (412 `claim_lost`).
  2. The cursor equals `from` (412 `cursor_moved`).
  3. `to` is the next eligible event after `from` (412 `cursor_moved` otherwise).
  4. Then the cursor is set to `to` and the attempt counter is cleared.
  * For `per_key` it also moves the key's ready entry to the key's next event, if there is one, and releases the claim.
  * A commit with only `consume` acknowledges an event without writes.

### 8.4 Failure, poison events and the DLQ (G7)

```
POST /v1/consume/nack {fs, group, partition? | key_token?, offset: bytes(12), token} → {attempts: u32, dead_lettered: bool}
```

* **Nack** increments the event's attempt counter and, for `per_key`, releases the claim.
* When `attempts` reaches `max_attempts` and `on_poison` is `dlq`, then in the same transaction:
  * the event is copied to the group's dead-letter list
  * the cursor or key advances past it, exactly like a consume step
* With `on_poison = block`, the event is redelivered indefinitely.

```
POST /v1/consume/dlq/list  {fs, group, after?: bytes(12), limit?} → {items: [{id: bytes(12), offset, topic, key_token?, envelope}]}
POST /v1/consume/dlq/retry {fs, group, id, commit_id} → commit result (re-appends the envelope to its topic)
POST /v1/consume/dlq/drop  {fs, group, id} → {}
```

* `retry` re-appends the envelope unchanged, with a new offset. It still decrypts, because the AAD binds only the fs, topic and key token.

### 8.5 `POST /v1/consume/cursor`

`{fs, group, partition? | key_token?}` → `{cursor: bytes(12), low_watermark: bytes(12)?, trimmed_to: bytes(12)?}`

`low_watermark` is the offset of the oldest pending event in a `per_key` group's ready list. `trimmed_to` is the topic's (§7.3), when retention has removed events.

## 9. WebSocket `/v1/stream`

* Binary frames, each holding one CBOR map with an `op` field.
* The first frame must be `{op: "auth", token: bytes}`: a session token, or the UTF-8 bytes of an API token (§3.8). Nothing else is accepted before it.

**Client → server:**

| `op` | Fields | Effect |
|---|---|---|
| `auth` | `token` | authenticate the stream |
| `sub` | `id: u32, fs, topic?, prefix?, after?: bytes(12)` | Subscribe to one topic, or to every topic under a topic-id prefix (an empty prefix means the whole fs). Needs topic `read`. History after `after` is streamed from storage, then live events follow **with no gap and no reordering** (G9). With no `after`, only new events are sent. |
| `unsub` | `id` | stop a subscription |
| `epub` | `fs, topic, data: bytes` | ephemeral publish: not in the log; kept for at most about a minute (§9.1). Needs topic `append`. Rate-limited per device (§9.1): over the limit, the reply is `err` with code `quota`. |
| `esub` | `id, fs, topic?, prefix?` | ephemeral subscribe: messages published after the `ok`. Needs topic `read`. |
| `svc_sub` | `id, fs, svc, lease: bytes(16)` | push the input of the connections the caller holds under `lease`, and wake-ups of the service's ready queue (§14.10). Needs topic `consume`. |
| `svc_reveal` | `id, fs, svc, reveals` | `/v1/svc/reveal` over the stream (§14.7); answered by `svc_revealed`. |
| `cksub` | `id, fs` | push `ckh` for every new checkpoint head of the fs (§15.1). Needs any right on the fs. |

**Server → client:**

| `op` | Fields |
|---|---|
| `ok` | `id?`, `conn?` (only on `/v1/svc/connect`, §14.9) |
| `ev` | `id, topic, offset, key_token?, envelope` |
| `eph` | `id, topic, data, sender: bytes(32)` (device fp) |
| `err` | `id?, code, message` |
| `svc_in` | `id, conn: bytes(16), off: u64, data, sealed: bool, flags: u8` (an input chunk, §14.6) |
| `svc_ready` | `id` (the service's ready queue changed: call `/v1/svc/next`) |
| `svc_revealed` | `id, results: [u8]` (§14.7) |
| `ckh` | `id, device: bytes(32), seq: u64` (a device's checkpoint head moved, §15.1) |

* Consumer delivery is not pushed over the stream: `/v1/consume/next` with `wait_ms` long-polls instead (§8.3).
* Watches only wake a subscription. The data always comes from a range read after the subscription's cursor, so reconnecting with the last received `offset` loses nothing.
* A topic subscription whose cursor falls below the topic's `trimmed_to` (§7.3), at the start or while it catches up, ends with `err` code `retained` and its `trimmed_to`. Prefix subscriptions don't report retention: they skip removed events.
* Ephemeral data is sealed by the client as an event body of the topic under a reserved key token (formats.md §5), so only holders of the topic key read it. The server forwards it as opaque bytes. Receivers drop replays by its hlc (§9.2, G21).

### 9.1 Ephemeral messages across nodes

Ephemeral messages pass through a short-lived ring in storage (keyspace.md §3.5), so a subscriber on any node receives messages published on any other. Delivery is best effort: there is no history, and a subscriber that falls behind may miss messages. Entries are deleted after `limits.ephemeral_ttl_secs` (default 60 s), so they never reach the log, and appear in a backup only if it is taken within that window.

**Rate limit.** Ephemeral messages bypass the fs quotas, so each device's publishes are limited by a token bucket:
* `limits.ephemeral_bytes_per_sec` (default 65,536) sustained, with bursts of `limits.ephemeral_burst_bytes` (default 1,048,576). A message costs its `data` length plus 256 bytes. `ephemeral_bytes_per_sec = 0` turns the limit off.
* `ephemeral_burst_bytes` must be at least `max_envelope_bytes` + 256, so a message of any allowed size can be sent.
* Both values are advertised in `/v1/info` `limits` (§2), so a client can pace itself.
* A publish over the limit is refused with `quota` and not delivered. The client waits and retries, or drops the message.
* The buckets are kept in each node's memory, per device. A device that publishes through several nodes of a cluster gets the limit on each, so the cluster-wide limit is the per-node limit times the number of nodes. A node restart refills them.

### 9.2 Replays of ephemeral messages

A receiver keeps the newest hlc it accepted per `(topic, sender, stream id)`, where the stream id is the body's `causation_id` (formats.md §5: 12 random bytes per publishing stream, or empty from older clients). A message whose hlc is not newer is a replay and is dropped. Two sessions of one device have different stream ids, so neither drops the other's messages, though they share the sender and their hlcs interleave. The check holds for one subscription; a new subscription accepts any message the server still forwards, within `ephemeral_ttl_secs`.

## 10. Static files

* `GET /unencrypted/*`, the root aliases, and the SPA fallback for `GET` with `Accept: text/html` (DESIGN-3 §4.2).
* Responses carry a default `Content-Security-Policy` with `require-trusted-types-for 'script'` (G15), plus `X-Content-Type-Options: nosniff`.
* When `cross_origin_isolation = true`, **every** response, `/v1` included, also carries COOP `same-origin`, COEP `require-corp` and CORP `same-origin`.
* **Ranges** (milestone 9): files are streamed, and a single `Range` (`bytes=a-b`, `a-`, `-n`) gives 206 with `Content-Range`, an unsatisfiable one 416 with `Content-Range: bytes */len`, and `If-Range` applies it only when it equals the `ETag`. Several ranges, or malformed ones, get the whole file (200). Every file response carries `Accept-Ranges: bytes`, and HEAD the same headers with no body.
* **Sources** (`unencrypted_source`):
  * `"dir"` (the default): `unencrypted_dir` on local disk, or, when it is absent, the files bundled into the binary. `ETag` is `"<hex size>-<hex mtime ns>"` for a directory file, `"b<hex hash>"` for a bundled one.
  * `"replicated"`: the store's current generation (keyspace.md §3.11), written by `zen-serve static push` (operations.md §9), so every node serves the same files. `ETag` is `"s<hex sha256[0..16]>"` (the first 16 bytes of the file's SHA-256). A push replaces the generation whole; the one before is kept until the next push, so downloads in flight finish. Before the first push, nothing is served (404).
* **The content origin** (milestone 9, sw.md §1): a request whose `Host` is a configured content origin (`[content] origins`, its scheme ignored) gets only `/_zen/*` and `/v1/*`, and nothing from `/unencrypted`:
  * `GET /_zen/config.json`: `{"app_origins": [text]}` (JSON), the `public_origins` (sw.md §8), with `Cache-Control: no-store`.
  * `GET /_zen/<path>`: a file of `[content] dir` (the service worker, its bootstrap, enrollment and share viewer pages, their scripts and wasm), under the server's `csp`, with ranges as above. `/_zen/sw.js` also carries `Service-Worker-Allowed: /`.
  * Any other navigation (`Sec-Fetch-Mode: navigate`, or, without that header, an `Accept` naming `text/html`): `<dir>/boot.html`, the bootstrap page, under the server's `csp`, with `Cache-Control: no-store`.
  * Anything else: 503 with `Zen-Reason: starting`, a short HTML page under exactly sw.md §4's headers.
  * The content origins are accepted sign-in origins (auth.md §5, with `public_origins`).

## 11. `POST /v1/admin/status`

`{}` → storage health, admins only (operations.md §3.1):

```
{ backend: "embedded" | "fdb", available: bool, healthy: bool,
  redundancy?: text,           // FoundationDB: "single", "double", "triple"
  machines: u32, processes: u32, coordinators: u32, messages: [text] }
```

## 12. Filesystem (spec/fs.md)

All requests need fs `read`, except a share link's reads of its own share (§17). Writes go through `/v1/commit` (§6). A **node state** is:

```
NodeState = { node: bytes(16),
              parent?: bytes(16),                 // absent: invisible (fs.md §1)
              move_hlc: u64, move_device: bytes(32),
              meta?: bytes, meta_hlc?: u64, meta_device?: bytes(32),
              versions: u32,                      // number of content versions (siblings when > 1)
              changed: bytes(12) }                // change offset (fs.md §5)
```

| Request | Response |
|---|---|
| `POST /v1/fs/tree/list {fs}` | `{trees: [{tree, ops: u64}]}` |
| `POST /v1/fs/tree/get {fs, tree, nodes: [bytes(16)], read_version?}` | `{read_version, nodes: [NodeState]}`. Unknown nodes are left out. |
| `POST /v1/fs/tree/children {fs, tree, parent, after?: bytes(16), limit?, read_version?}` | `{read_version, nodes: [NodeState], more}`, in node-id order after `after` |
| `POST /v1/fs/tree/changes {fs, tree, after?: bytes(12), limit?, wait_ms?}` | `{changes: [{offset: bytes(12), node, state?: NodeState}], cursor?: bytes(12), more, ops?: u64, chain?: bytes(32)}` |
| `POST /v1/fs/tree/chain {fs, tree}` | `{ops: u64, chain: bytes(32)}` (formats.md §11.5); `ops` counts operations and purge rounds |
| `POST /v1/fs/file/get {fs, tree, node, read_version?}` | `{read_version, versions: [{dot, device, chunks: [bytes(16)], pages?: [bytes(16)], manifest}]}`. A paged version has `pages` and empty `chunks`. |
| `POST /v1/fs/chunks/get {fs, ids: [bytes(16)], page?: bytes(16)}` | `{chunks: [{id, data?}]}`. `data` is absent for unknown ids. `page` is for share links (§17): the page that lists `ids`; other callers' `page` is ignored. |
| `POST /v1/fs/pages/get {fs, ids: [bytes(16)]}` | `{pages: [{id, data?}]}`, at most 64 ids. `data` is absent for unknown ids. |

* **`changes`.**
  * It lists nodes changed after `after`, in change order; with no `after`, it lists every node.
  * A change without `state` is a purged node (tombstone).
  * `cursor` is the offset of the last change returned. Pass it as `after` next time; it is absent when nothing was returned and no `after` was given.
  * With `wait_ms` (at most 30,000), an empty result waits for the next change of the tree.
  * When `more` is false, `ops` and `chain` are the tree's op count and op chain (formats.md §11.5) read in the same transaction, so a replica that has applied every change up to `cursor` holds the tree state (fs.md §9) of exactly that `ops`. A server without the feature `"checkpoints"` leaves them out.
  * 409 `resync`: start again without `after`.
* **Limits.** `limit` defaults to 1,000 (`children`, `changes`) and is capped at `max_range_items`; `max_range_bytes` of node records also sets `more` (§2). `nodes` and `ids` take at most 1,000 and 64 entries. `file/get` returns 413 when a node's versions exceed either cap.
* **`read_version`** works as in KV reads (§5): several reads at one version see one snapshot.

### 12.1 Upload sessions

An upload session keeps the chunks and pages of a long upload past `chunk_grace_secs` (fs.md §4.1), so that it can resume days later. A server that implements it lists the feature `"upload_sessions"`.

```
POST /v1/fs/upload/open  {fs, ttl_secs?: u64}                   → {session: bytes(16), expires_ms: u64}
POST /v1/fs/upload/renew {fs, session: bytes(16), ttl_secs?}   → {expires_ms: u64}
POST /v1/fs/upload/close {fs, session: bytes(16)}              → {}
POST /v1/fs/upload/list  {fs}                                  → {sessions: [{session: bytes(16), expires_ms: u64}]}
```

* **Open** needs fs `write`. The server picks the session id. `ttl_secs` defaults to `upload_ttl_secs` (7 days) and is capped at `upload_max_ttl_secs` (30 days); a `ttl_secs` of 0 is 400. At most 64 sessions of one user may be open on one fs (429 `quota`); expired sessions don't count, even before the sweeper releases them.
* **A commit with `upload: {fs, session}`** (§6):
  * the session must be open, unexpired and the caller's user's, else 412 `upload_gone`, and nothing applies. Another user's session is treated as unknown;
  * the field may come with no puts, and then only checks the session;
  * every chunk and page the commit puts is referenced by the session, once: a put the session already references adds nothing (keyspace.md §3.6, `ur`). A commit with `upload` may put chunks and pages of that `fs` only (400 otherwise);
  * the reference counts like a version's (`cr`/`pr` + 1), so the sweeper keeps the content while the session holds it;
  * each reference counts as one key toward the fs quota (formats.md §9).
* **Renew** (the session's user, fs `write`) sets the expiry to `ttl_secs` from now, with the same cap. An expired or closed session gets 412 `upload_gone`.
* **Close** (the session's user; no fs right is needed, so a user who lost `write` can still release what their sessions hold) ends it; closing an ended, unknown or another user's session is a no-op, so the answer never tells whether a session exists. After a close or the expiry, the sweeper releases the session's references in bounded rounds (fs.md §6). Each release is an ordinary one, whose grace period starts then, so a `write` committed before the close still holds what it lists, and anything it doesn't list goes one grace period later.
* **List** (fs `read`) returns the caller's open, unexpired sessions on the fs, so a client that lost its upload state can close them instead of waiting for them to expire.
* `expires_ms` is the expiry on the server's clock, in unix milliseconds, for the client to renew in time. The server measures expiry in its own commit versions, as for leases (§8.2).
* **Leakage:** the server learns which chunks and pages belong to one upload, which the device and the timing of its commits already show.

## 13. CRDT rows (zendb.md §19)

Server-merged rows of zen-db CRDT tables. The server merges them field by field on ciphertext; the model, tokens and sealing are in zendb.md §19, the storage in keyspace.md §3.8. A server that implements this section lists the feature `"crdt_rows"` in `/v1/info`.

### 13.1 Objects

* An **object** is the stored key of a row (zendb.md §19.2): 16·n bytes, at most `max_key_bytes`. The server treats it as opaque bytes.
* An object exists from its first operation, and holds:
  * a **row register**: `(hlc, device, alive, value)`, last writer wins
  * per field token, an **`lww` register**: `(hlc, device, value?)`, last writer wins
  * per field token, device and actor, a **counter entry**: `(seq, value)`, greatest `seq` wins. The actor is a 16-byte id the client creates once per installation, so each entry has a single writer
  * per field token and element token, a set of **dots**, each with its device and value
* Timestamps are `ts = (hlc, device)`, ordered by `hlc`, then device bytes, as in fs.md §2. `device` is set by the server to the session's device fingerprint.
* Every `value` is a sealed kind-7 object (formats.md §4), stored verbatim and at most `max_value_bytes`.

### 13.2 Operations

The operations are `crdt_ops` entries of `/v1/commit` (§6). Each needs fs `write` and counts as one operation toward `max_commit_ops`, its `value` toward `max_commit_bytes`, and its stored bytes and keys toward the fs quotas.

| `op` | Effect |
|---|---|
| `row` | if `(hlc, device)` is greater than the row register's, the register becomes `(hlc, device, alive, value)` |
| `lww` | if `(hlc, device)` is greater than the field's register, the register becomes `(hlc, device, value)`; an absent `value` unsets the field |
| `ctr` | if `seq` is greater than the stored `seq` of `(field, device, actor)`, the entry becomes `(seq, value)`; otherwise it is ignored |
| `add` | adds a dot `versionstamp ‖ u16(i)` to `(field, elem)`, with the session's device and `value`; `i` numbers the commit's `add`s from 0 |
| `rem` | deletes the listed dots of `(field, elem)` that still exist; unknown dots are ignored |

* **Ties.** A `row` or `lww` operation whose `(hlc, device)` equals the stored one is compared with it whole (the flag and the value bytes):
  * identical: ignored. It is a re-send of the stored operation, for example by an offline queue after the commit's idempotency record expired.
  * different: 409 `stale_op`. Two sessions of one device issued the same timestamp; the author rebases with a fresh `hlc`, so its write lands instead of vanishing.
  
  An older operation is ignored: that is the merge.
* **Clocks.** `row` and `lww` are checked like fs operations (fs.md §3.4): an `hlc` more than `crdt_max_skew_ms` ahead of the server clock gets 409 `clock_skew`, and one older than `crdt_horizon_secs` gets 409 `stale_op`.
* **Counters.** An installation writes only its own entry `(device, actor)`, with its cumulative total and the next `seq`, in order. A `seq` not greater than the stored one is therefore a re-send of an operation already applied, and is ignored. Two sessions of one device use different actors, so they never share an entry. A replayed commit (`commit_id`, §6) returns its stored result.
* **Order.** Operations apply in list order, after the commit's writes and appends, so a commit may carry several operations on one object.
* **Isolation (G11).** The registers and entries the server reads are read at the commit's read version in short mode, and conflict like any read. In long mode the server retries its own conflicts, so these operations never fail with `conflict`.
* **Bad requests (400):** an `object` that is empty, not a multiple of 16 bytes or over `max_key_bytes`; a `field`, `elem` or `actor` that isn't 16 bytes; a dot that isn't 12 bytes; a `value` over `max_value_bytes`.

### 13.3 Reads

```
POST /v1/crdt/get   {fs, objects: [bytes], read_version?}
→ {read_version, objects: [ObjState]}
POST /v1/crdt/range {fs, begin: bytes, end?: bytes, limit?, read_version?}
→ {read_version, objects: [ObjState], more: bool}

ObjState = { object: bytes,
             row?: {hlc: u64, device: bytes(32), alive: bool, value: bytes},
             lww: [{field: bytes(16), hlc: u64, device: bytes(32), value?: bytes}],
             ctr: [{field: bytes(16), device: bytes(32), actor: bytes(16), seq: u64, value: bytes}],
             set: [{field: bytes(16), elem: bytes(16), dot: bytes(12), device: bytes(32), value: bytes}],
             version: bytes(10) }               // versionstamp of the object's last change
```

* Both need fs `read`.
* **`get`** returns one ObjState per requested object that exists, in request order; unknown objects are left out. `objects` takes at most 1,000 entries.
* **`range`** returns the objects in `[begin, end)` in byte order (`end` absent: every object after `begin`), at most `limit` (default and cap `max_range_items`) objects and about `max_range_bytes` of state. To continue, set `begin` to the last object ‖ `0x00`. The usual range is a table's prefix, `D ‖ ("t", table_id)` of zendb.md §2.1.
* **Lists** within an ObjState are in key order: `lww` by field, `ctr` by field, device, then actor, `set` by field, element, then dot.
* An object whose state alone exceeds `max_range_bytes` returns 413 `too_large`.
* **`read_version`** works as in KV reads (§5). These reads take no conflict ranges: a transaction that reads CRDT rows doesn't conflict on them (zendb.md §19.4).

```
POST /v1/crdt/versions {fs, objects: [bytes], read_version?}
→ {read_version, versions: [bytes]}
```

* **`versions`** returns each object's `version` alone, in request order: an empty entry means the object doesn't exist. A client checks a cached ObjState with it, and fetches the state again only when the version differs (zendb.md §19.4).
* It needs fs `read`, takes at most 1,000 objects, and takes no conflict ranges. It comes with the `"crdt_rows"` feature.

### 13.4 Garbage collection

* An object whose row register is `alive: false`, and whose last change is older than `crdt_horizon_secs`, is purged by the sweeper with all its entries. So is an object that has **no** row register and no change within the horizon.
* An operation naming a purged object starts it afresh. A late `row` or `lww` operation for it is older than the horizon and gets `stale_op` anyway.
* Clients therefore insert a row (a `row` operation with `alive: true`) before relying on its fields: an object made of field operations alone is purged after the horizon.

## 14. Relayed services (spec/svc.md)

A service relays TCP connections to handlers on member clients. The semantics are in [svc.md](svc.md), the keys in keyspace.md §3.9, the formats in formats.md §13.

* `svc` is the service id, a topic id; `conn` and `lease` are 16-byte ids; offsets (`off`, `in_*`, `out_*`, `written_to`) are `u64` byte offsets in the connection's input or output stream.
* Rights are topic rights on `svc`. A `svc` that is not configured for `fs` returns 404 `not_found`.
* A server with the feature `"svc"` serves these endpoints and accepts `svc` steps; one without refuses them (400).

### 14.1 `POST /v1/svc/info`

`{fs, svc}` → `{mode: "tcp" | "tcp-auth", window: u32, out_window: u32, resume: bool, inbox?: bytes, accept_wait_ms: u32, handshake_secs: u32, idle_secs: u32}`. `inbox` is the X-Wing public key (formats.md §13.3), present when the service has one (svc.md §9). Needs topic `consume` or `append`.

### 14.2 `POST /v1/svc/lease`

```
{fs, svc, lease: bytes(16), ttl_ms?: u32, release?: bool} → {expires_version: u64}
```

* **Acquire or renew.** The lease is created or renewed for the caller's device, with `ttl_ms` defaulting to 5,000 (at most 60,000). Expiry is measured in versions, as for consumer leases (§8.2). A lease id held live by another device returns 412 `not_leader`.
* **Release.** With `release`, the lease ends now; the response's `expires_version` is 0.
* **Reaping.** Every call also reaps the service's expired leases. A lease that ends (released, or expired and reaped) requeues each of its connections that is fresh or resumable and aborts the others (svc.md §6).
* Needs topic `consume`.

### 14.3 `POST /v1/svc/next`

```
{fs, svc, lease, limit?: u32, wait_ms?: u32} → {conns: [Claim]}

Claim = { conn: bytes(16), token: u64,
          peer: {addr: text} | {user: bytes(32), device: bytes(32)},    // tcp | tcp-auth
          accepted_ms: u64,
          in_acked: u64, in_head: u64, out_head: u64, written_to: u64,
          flags: u8,                     // rh EOF (1) | ra flags << 1 (keyspace.md §3.9)
          state?: bytes,                 // sealed kind 9 (formats.md §4)
          inbox_ct?: bytes,              // X-Wing ciphertext (formats.md §13.3)
          pending: [{off: u64, escrow: bytes}] }   // committed records not yet revealed
```

* Claims up to `limit` (default 1, at most 64) connections from the front of the ready queue under the caller's live `lease` (else 412 `not_leader`). Each claim's `token` is one more than the connection's last.
* `pending` holds the kind-10 escrows (formats.md §13.1) of the committed records from `written_to` whose key is not revealed, in offset order. That includes an empty record that ends the output, which sits at `out_head` itself (svc.md §4).
* **Long-polling.** With `wait_ms` (≤ 30,000) and nothing queued, the request waits for the queue doorbell, at most until the earliest expiry among the service's leases, and reaps it then (§14.2).
* Needs topic `consume`.

### 14.4 `POST /v1/svc/state`

`{fs, svc, conn, token}` → `Claim`. The current holder re-reads its connection: after `cursor_moved`, or after giving up on a commit whose outcome is unknown (svc.md §5). 412 `claim_lost` unless the caller holds the claim; 412 `conn_closed` for a reaped connection.

### 14.5 The `svc` commit step

```
SvcStep = { fs, svc, conn: bytes(16), token: u64,
            in_from: u64, in_to: u64,    // ack input [in_from, in_to)
            out_from: u64,               // the output offset of the first record
            out?: [bytes],               // output records (formats.md §13.1)
            state?: bytes,               // sealed kind 9, replaces the stored state
            resumable?: bool,            // sticky: the connection may be taken over (svc.md §6)
            unseal?: bool }              // sticky: stop sealing input (svc.md §9)
```

The checks, in order, and the effects are normative in svc.md §4. In short:
* **400** for malformed requests:
  * a bad record shape
  * a record's raw bytes over `max_value_bytes − 130`
  * sealed records on a `resume: false` service, or plain ones on a `resume: true` service
  * `resumable` on a `resume: false` service
  * a state over `max_value_bytes`
  * a step that moves a cursor of a connection with a state but carries no new state
  * two steps for one connection in a commit
* **412 `claim_lost`:** the caller doesn't hold `token`.
* **412 `cursor_moved`:** `in_from ≠ in_acked`, `out_from ≠ out_head`, or `in_to > in_head`.
* **412 `conn_closed`:** the connection is reaped, or has an abort request pending, or has closed. Records after a FIN also get it.
* **429 `window`:** the output would exceed `out_window`.

Effects: input below `in_to` is cleared, the records are stored and the cursors advanced, the state is replaced, and the owning node is woken. `unseal` stops the node sealing input from its next batch on (svc.md §9); on a service without `inbox` it changes nothing else. A replayed `commit_id` returns the stored result and applies nothing, so its records and keys are fixed (svc.md §5).

### 14.6 `POST /v1/svc/read`

```
{fs, svc, conn, token, from: u64, max_bytes?: u32, wait_ms?: u32}
→ {chunks: [{off: u64, data: bytes, sealed: bool}], in_head: u64, written_to: u64, flags: u8}
```

* Returns input chunks from the one containing `from`, in order, up to `max_bytes` (default and cap: `max_range_bytes`). A first chunk that starts before `from` is returned whole. `data` is formats.md §13.3's sealed chunk (ciphertext and tag) when `sealed`, else the raw bytes.
* Offsets, `in_head` and `max_bytes` count plaintext bytes: a sealed chunk's length is its `data` less the 16-byte tag, and the next chunk starts at `off` plus that length. The same holds for `svc_in` pushes (§14.10).
* `from < in_acked` returns 412 `cursor_moved`. 412 `claim_lost` and `conn_closed` as in §14.4.
* **Long-polling.** With `wait_ms` (≤ 30,000) and no input at or after `from`, waits for the holder's lease doorbell (svc.md §10).
* `flags` is as in `Claim`.

### 14.7 `POST /v1/svc/reveal`

```
{fs, svc, reveals: [{conn: bytes(16), off: u64, key: bytes(32)}]} → {results: [u8]}
```

Each entry is handled on its own (there is no batch atomicity); `results` has one code per entry. At most 1,000 entries per request (413 over).

| Code | Meaning |
|---|---|
| 0 | revealed: the key is stored (`rv`) and the owning node woken |
| 1 | already revealed or written, or a plain record (nothing to reveal); nothing changed |
| 2 | not committed: no record at `off`, or the connection is reaped |
| 3 | bad key: `key_hash` doesn't match, or the record's AEAD doesn't open with it (formats.md §13.2) |

A code-3 reveal from the claim holder whose `key_hash` matches but whose AEAD fails aborts the connection, since the record could never be written. Needs topic `consume`; no claim token, since revealing a committed record is always safe (svc.md §5).

### 14.8 `POST /v1/svc/release`

`{fs, svc, lease, conn, token, close?: bool}` → `{}`. The holder gives up one connection: with `close`, it is aborted; otherwise it is requeued if fresh or resumable and aborted if not (svc.md §6). 412 `claim_lost` unless the caller holds the claim.

### 14.9 `GET /v1/svc/connect?fs=<fs>&svc=<hex>` (WebSocket, `tcp-auth`)

A member reaches a `tcp-auth` service through the server's own listener. `fs` is decimal, `svc` the service id in hex.

* **Authentication**, two ways:
  * **A Bearer header** (§3). Everything below is checked before the upgrade, and a failure is an HTTP error.
  * **A first frame**, for clients that can't set headers (browsers): without a header the upgrade happens first, and the first frame must be a binary `{op: "auth", token}` as on `/v1/stream` (§9), within 10 s. A failure is a binary frame `{op: "err", code, message}`, then a close.
* **Checks, in order:**
  1. the token: 401 `unauthorized`
  2. the service: 404 `not_found` when `svc` isn't configured for `fs` or isn't `tcp-auth`
  3. topic `append` on `svc`: 403 `forbidden`
  4. admission (svc.md §3, step 1): 429 `quota` at `max_conns`, or when the token bucket of the client's address is empty
* **Accept.** The connection is accepted as svc.md §3 describes, with `peer = {user, device}` of the caller. Once the accept has committed, the server sends a binary frame `{op: "ok", conn: bytes(16)}`. If the accept fails, it sends `err` and closes.
* **Data.** After the `ok`, binary frames carry the byte stream both ways, in order. A frame holds at most 65,536 bytes, both ways; a larger client frame resets the connection (close 4000).
* **Half-close.** A text frame `"fin"` closes the sender's direction: from the client it sets the EOF flag; the server sends it when it reaches a FIN record. Other text frames from the client reset the connection.
* **Close codes.** A WebSocket close ends the connection.
  * From the server, 1000: it ended normally (a close record, or FIN both ways with all input acked). The connector should finish writing what it received, then close its side.
  * From the server, 4000: a reset (an abort record, a timeout, a reap, a node shutting down). The connector should reset its local side.
  * From the client, any close (and a lost WebSocket) is a reset, as a TCP peer's would be.
* **Rights are checked once, at connect**, as a TCP peer is admitted once. Revoking `append` or the membership later doesn't end an open connection. The handler knows the connector's user and device from the claim's `peer`, and can end the connection itself.

### 14.10 Pushed input (`svc_sub`)

* **Subscribing.** `svc_sub` needs topic `consume` (else `err` `forbidden`) and a live lease `lease` held by the caller's device (else `err` `not_leader`). It counts toward the socket's 256 subscriptions, and `unsub` ends it. Rights and the lease are checked again on every wake-up, as for `sub`: when the lease ends or changes hands, the subscription ends with `err` `not_leader`.
* A subscription pushes `svc_in` frames for the connections the caller holds under `lease`, in offset order per connection.
  * Each `svc_in` carries one input chunk, as `/v1/svc/read` returns it (§14.6); the first one pushed for a connection may start before `in_acked`. `flags` is as in `Claim`.
  * The peer's EOF is pushed once, as an `svc_in` with empty `data` at `in_head` and the EOF flag.
* **Where pushing starts.** On subscribing, for each connection the caller claims later (it calls `/v1/svc/next`), and when a connection's claim token changes under the same lease, pushing starts at the connection's `in_acked`. So a client may receive bytes it already has, and drops them by `off`. Within one subscription and one claim, no byte is pushed twice. After a reconnect, the client subscribes again, so pushing resumes at `in_acked` with no gap.
* **Flow.** The server pushes at most `window` bytes beyond `in_acked` per connection (the node stores no more than that); acked input frees room.
* **`svc_ready`** is sent once right after the `ok` if the service's ready queue isn't empty, then whenever the queue changes.
* A lost claim simply stops the pushes for that connection; the next step on it gets `claim_lost`.
* **`svc_reveal`** is `/v1/svc/reveal` over the stream, with the same checks. It is answered by `svc_revealed` with its `id`, or by `err` with its `id` (for example `too_large` over 1,000 entries). It is not a subscription.

## 15. Checkpoints and devices (formats.md §14)

A server with the feature `"checkpoints"` keeps each device's checkpoints per fs; with `"devices"`, a registry of device certificates outside the ACL.

### 15.1 Checkpoints

```
POST /v1/checkpoint/put   {fs, device: bytes(32), seq: u64, checkpoint: bytes}   → {version: bytes(10)}
POST /v1/checkpoint/heads {fs, devices?: [bytes(32)]}                             → {heads: [{device, seq}]}
POST /v1/checkpoint/get   {fs, device, from: u64, to?: u64, limit?}               → {items: [{seq, checkpoint}], more: bool}
```

* Every request needs a right on the fs (fs or topic).
* **`put`** stores a sealed checkpoint (formats.md §14.2), which the server can't read:
  * `device` must belong to the caller's user: a device certificate of the caller's member entry in the current ACL, or a device the user registered (§15.2). Otherwise 403 `forbidden`.
  * `seq` must be the device's head + 1 (1 for its first): otherwise 409 `version_mismatch`, and the client re-reads the head (formats.md §14.3).
  * A put is safe to resend after `commit_unknown` (§1): when `seq` is the head and the stored checkpoint is byte-for-byte this one, it returns the stored version.
  * `checkpoint` is at most `max_value_bytes` (413) and must be a kind-11 sealed object (400).
  * The server keeps each device's newest `checkpoint_keep` checkpoints; a put deletes the one `checkpoint_keep` below it.
  * Checkpoints count toward the fs's `bytes` and `keys` quota (formats.md §9) like KV values: a put past it returns 429 `quota`, and a pruned checkpoint gives its bytes back.
* **`heads`** returns the head of each device with checkpoints in the fs, in device order, or of the `devices` given (unknown ones left out).
* **`get`** returns a device's kept checkpoints with `from ≤ seq ≤ to` (`to` absent: up to the head), in order, at most `limit` (default and cap `max_range_items`), and `more` when cut. Checkpoints that were pruned are absent; a client that needs one gets an empty list.
* **`cksub`** on the stream (§9) pushes `ckh {id, device, seq}` whenever a device's head moves, so clients verify new checkpoints as they appear. After a reconnect, a client calls `heads`.

### 15.2 Devices

```
POST /v1/devices/register {cert: bytes}              → {device: bytes(32)}
POST /v1/devices/get      {devices: [bytes(32)]}      → {devices: [{device, user: bytes(32), cert: bytes}]}
```

* **`register`** adds a device enrolled by its user, without an admin: `cert` is a device certificate (formats.md §7.4) that verifies against the caller's member identity in the current ACL (400 otherwise). It returns the device's fingerprint. Registering a device again is a no-op, so a registration is safe to resend. A user holds at most 64 registered devices (429 `quota`).
* **`get`** returns the certificate of each known device, from the registry. Unknown devices are left out. Verifiers check every certificate against the member identity of `user` in the ACL they have verified, so the server can't introduce a device.
* Devices whose certificates are in the ACL need no registration.
* A member's recovery device (auth.md §16) is registered by `/v1/auth/recovery/set` (§3.17), under the same limit.

```
POST /v1/devices/kem/put {device: bytes(32), kem: bytes}   → {}
POST /v1/devices/kem/get {devices: [bytes(32)]}            → {kems: [{device, kem}]}
```

* **A device's FrodoKEM public key** (15,632 B, formats.md §7.2) is too large for its certificate, which names it by `frodo_fp`. Both requests need a session.
* **`kem/put`** stores `kem` for `device` when `FP(kem)` is the `frodo_fp` of the device's certificate: one in the current ACL's `members`, or one in the registry. An unknown device returns 404 `not_found`, and a key that doesn't match its certificate 400. The key is self-authenticating, so any session may put it, and a put of the stored key again is a no-op.
* **`kem/get`** returns the stored keys of the devices asked for, in request order, leaving out those without one. At most 64 devices per request (400 otherwise). Callers check each key against the `frodo_fp` of a certificate they have verified, so the server can't substitute one.

## 16. Fenced leases

```
POST /v1/lease {fs, name: bytes(1..64), token?: u64, ttl_ms?: u32, release?: bool} → {token: u64, expires_version: u64}
```

A named single-holder lease with a fencing token, for writers that need to exclude each other: a block volume's writer (milestone 6), or any app.

* Needs fs `write`. A server without the feature `"lease"` returns 404.
* **Acquire or renew**, as consume leases (§8.2): if the lease is empty, expired or released, the caller gets it with `token = previous token + 1`. If the caller passes the current `token` and holds the lease, it is renewed with the same token. Otherwise 412 `not_leader`.
* **Release.** With `release` and the current `token`, the holder gives it up at once (412 `not_leader` if it doesn't hold it); the response repeats the token, with `expires_version` 0.
* `ttl_ms` defaults to 10,000 and is at most 600,000. Expiry is measured in versions, as for consume leases.
* **Fencing.** A commit that lists `{fs, name, token}` in `fence` (§6) applies only while the caller holds that lease with that token. The lease is in the commit's read set, so a commit and a new holder's acquire can't both commit, and a writer that lost its lease can't write afterwards, even with a delayed request.

## 17. Share links (auth.md §15)

A server that lists the method `share_link` in `/v1/info` (auth.md §2) serves these. With the method off, they return 403 `method_disabled`, and share tokens get 401.

### 17.1 `POST /v1/share/create`

```
{ fs: u32,
  token: bytes(32),                  // T (formats.md §15); the server stores only its hash
  parts: [bytes],                    // sealed share parts, in index order (formats.md §15)
  pins?: { chunks?: [bytes(16)], pages?: [bytes(16)] },   // a snapshot: what the parts' manifests list
  live?: { tree: bytes(16), nodes: [bytes(16)] },          // a live link: its files
  ttl_secs?: u64,                    // default 604,800 (7 days), capped at 31,536,000 (365 days)
  label?: text }                     // at most 128 bytes
→ { id: bytes(32),                   // the credential id (auth.md §4.1)
    expires_unix: u64 }
```

* **Who.** A member with fs `read` on `fs`, signed in with any method but a share link (a scoped API token needs `read` on `fs` in its scope). 404 for an fs the server doesn't serve.
* **400:**
  * no parts, more than 1,000, a part over `max_value_bytes`, or parts over `max_commit_bytes` in all
  * a `token` that isn't 32 bytes, or whose credential already exists
  * a `ttl_secs` of 0, or a label over 128 bytes
  * both `pins` and `live`; more pins than `max_commit_ops`; a pinned chunk or page the fs doesn't hold
  * `live` with no nodes or more than 64, or a node the tree doesn't hold
* 429 `quota`: the sharer holds 100 credentials, or the pins and parts would exceed the fs quota (each pin counts one key, each part its bytes and one key).
* **The server checks nothing in the parts:** it can't open them. A client that pins too little makes a link that fails to read; one that pins too much holds content it didn't share.
* The share's pins and parts are held by an upload-session record of its own (keyspace.md §3.6), outside the sharer's 64 sessions, with the share's expiry. Revoking the link (§3.9), its expiry, or the sharer leaving the ACL closes it, and the sweeper releases the pins and deletes the parts (fs.md §6).

### 17.2 `POST /v1/share/get`

```
{ from?: u32 }                       // the first part to return, default 0
→ { fs: u32, live: bool, n: u32,     // n: the share's part count
    expires_unix: u64,
    parts: [bytes] }                 // parts from..; fewer than n − from when over max_range_bytes
```

* Share links only (403 for any other caller), and only while the sharer has fs `read` on `fs` in the head ACL (403 otherwise).
* At least one part is returned whenever `from < n`. A `from` past `n` returns no parts.

### 17.3 Reading the content

A share link reads its content with the fs routes of §12, each only within its share (auth.md §15):

* **Snapshot:** `fs/pages/get` for pinned pages, and `fs/chunks/get` for pinned chunks or, with `page`, for the ids a pinned page lists (403 for anything else). The client checks each page against the digest its part's manifest gives, as a member does.
* **Live:** `fs/file/get` for the share's nodes, then `fs/pages/get` and `fs/chunks/get` (with `page` for a paged version) for what a current version of those nodes lists. The client reads the newest version (the highest dot) and refuses one whose chunks don't open under the part's file key (`key_changed`).
* Every other route answers a share link with 403.

