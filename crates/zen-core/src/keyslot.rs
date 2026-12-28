//! Keyslots: the fs key bundle wrapped many times, as in LUKS (spec/formats.md §8).
//!
//! ```text
//! off  len   field
//!   0    1   format_version (= 1)
//!   1    1   suite          (= 1)
//!   2    1   slot_type      (1 = passphrase, 2 = recovery key, 3 = device,
//!                             4 = WebAuthn PRF, 5 = OPAQUE export key)
//!   3    1   reserved       (= 0)
//!   4   16   slot_id        (random)
//!  20    …   type params:
//!              passphrase: u32 m_cost_kib || u32 t_cost || u32 p_cost || salt[32]
//!              recovery:   (none)
//!              device:     recipient_fp[32] || xwing_ciphertext[1120] || frodo_ct_fp[32]
//!              prf:        credential_id[32] || prf_salt[32]
//!              opaque:     credential_id[32]
//!   …   24   nonce
//!   …   88   AEAD(KEK, bundle[72]) incl. 16-byte tag
//! ```
//!
//! AAD = `"zen/v1/aad/keyslot" || 0x00 || everything before the nonce`.
//! KEK = `KDF("zen/v1/keyslot-kek", secret, slot_id)` where `secret` is the
//! Argon2id output, the recovery key, the combined X-Wing + FrodoKEM secret
//! (formats.md §7.6), the WebAuthn PRF output, or
//! `BLAKE3.derive_key("zen/v1/opaque-keyslot", export_key)` of an OPAQUE
//! export key.
//!
//! A device slot's FrodoKEM ciphertext is its **extra**, stored beside the
//! header (formats.md §12.2). In memory a device slot may carry it appended:
//! a **full** device slot is `slot || extra`. Only a full one opens, and the
//! header encodes the slot alone ([`compact`]).

use crate::encoding::Reader;
use crate::kdf::{Key32, fingerprint, kdf};
use crate::kem;
use crate::keys::{BUNDLE_LEN, FsKeys};
use crate::labels;
use crate::rng::{self, Rng};
use crate::sig::{DevicePublic, DeviceSecret};
use crate::suite::{FORMAT_VERSION, Suite, check_prefix};
use crate::{Error, Result};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use zeroize::Zeroizing;

const TYPE_PASSPHRASE: u8 = 1;
const TYPE_RECOVERY: u8 = 2;
const TYPE_DEVICE: u8 = 3;
const TYPE_WEBAUTHN_PRF: u8 = 4;
const TYPE_OPAQUE_EXPORT: u8 = 5;

/// Length of an OPAQUE export key (spec/auth.md §8): the output of SHA-512.
pub const OPAQUE_EXPORT_KEY_LEN: usize = 64;

/// Argon2id parameters stored in a passphrase keyslot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Argon2Params {
    /// Memory cost in KiB.
    pub m_cost_kib: u32,
    /// Iterations.
    pub t_cost: u32,
    /// Parallelism (lanes).
    pub p_cost: u32,
}

impl Argon2Params {
    /// Minimum memory accepted when creating a slot (G25): 64 MiB.
    pub const MIN_M_COST_KIB: u32 = 64 * 1024;

    /// Recommended native parameters: 1 GiB, 4 passes.
    pub const NATIVE: Argon2Params = Argon2Params {
        m_cost_kib: 1024 * 1024,
        t_cost: 4,
        p_cost: 1,
    };
    /// Recommended browser parameters: 256 MiB, 3 passes.
    pub const BROWSER: Argon2Params = Argon2Params {
        m_cost_kib: 256 * 1024,
        t_cost: 3,
        p_cost: 1,
    };

    /// Maximum memory accepted when opening a slot: 4 GiB. Stored parameters are
    /// server-supplied bytes, so without a ceiling a malicious server could make
    /// unlocking hang or exhaust memory.
    pub const MAX_M_COST_KIB: u32 = 4 * 1024 * 1024;
    /// Maximum iterations accepted when opening a slot.
    pub const MAX_T_COST: u32 = 16;
    /// Maximum lanes accepted when creating or opening a slot.
    pub const MAX_P_COST: u32 = 4;

    /// Check the opening ceilings: m ≤ 4 GiB, 1 ≤ t ≤ 16, 1 ≤ p ≤ 4.
    pub fn validate_for_open(&self) -> Result<()> {
        if self.m_cost_kib > Self::MAX_M_COST_KIB
            || !(1..=Self::MAX_T_COST).contains(&self.t_cost)
            || !(1..=Self::MAX_P_COST).contains(&self.p_cost)
        {
            return Err(Error::Param);
        }
        Ok(())
    }

    /// Check the creation floors (m ≥ 64 MiB) as well as the ceilings.
    pub fn validate_for_create(&self) -> Result<()> {
        self.validate_for_open()?;
        if self.m_cost_kib < Self::MIN_M_COST_KIB {
            return Err(Error::Param);
        }
        Ok(())
    }

    pub(crate) fn derive(&self, passphrase: &[u8], salt: &[u8; 32]) -> Result<Key32> {
        let params = argon2::Params::new(self.m_cost_kib, self.t_cost, self.p_cost, Some(32))
            .map_err(|_| Error::Param)?;
        let a = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
        let mut out = Zeroizing::new([0u8; 32]);
        a.hash_password_into(passphrase, salt, out.as_mut())
            .map_err(|_| Error::Param)?;
        Ok(out)
    }
}

/// A 32-byte recovery key, shown to the user once.
pub type RecoveryKey = Key32;

/// How to unlock a keyslot.
pub enum Unlock<'a> {
    /// A passphrase.
    Passphrase(&'a [u8]),
    /// A recovery key.
    Recovery(&'a [u8; 32]),
    /// A device's X-Wing key.
    Device(&'a DeviceSecret),
    /// The 32-byte output of a passkey's WebAuthn PRF extension for the
    /// slot's salt ([`webauthn_prf_params`]).
    WebAuthnPrf(&'a [u8; 32]),
    /// The 64-byte export key of an OPAQUE sign-in or registration
    /// (spec/auth.md §8) with the slot's credential.
    OpaqueExport(&'a [u8; OPAQUE_EXPORT_KEY_LEN]),
}

fn slot_prefix(slot_type: u8, slot_id: &[u8; 16]) -> Vec<u8> {
    let mut out = vec![FORMAT_VERSION, Suite::Modern as u8, slot_type, 0];
    out.extend_from_slice(slot_id);
    out
}

fn wrap(
    mut slot: Vec<u8>,
    secret: &[u8; 32],
    slot_id: &[u8; 16],
    fs: &FsKeys,
    rng: &mut dyn Rng,
) -> Result<Vec<u8>> {
    let kek = kdf(labels::KEYSLOT_KEK, secret, slot_id);
    let nonce: [u8; 24] = rng::array(rng)?;
    let aad = keyslot_aad(&slot);
    let ct = XChaCha20Poly1305::new(&Key::from(*kek))
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: &fs.to_bundle(),
                aad: &aad,
            },
        )
        .map_err(|_| Error::Param)?;
    slot.extend_from_slice(&nonce);
    slot.extend_from_slice(&ct);
    Ok(slot)
}

fn keyslot_aad(prefix: &[u8]) -> Vec<u8> {
    let mut aad = labels::AAD_KEYSLOT.as_bytes().to_vec();
    aad.push(0);
    aad.extend_from_slice(prefix);
    aad
}

/// Create a passphrase keyslot. Rejects Argon2id parameters below the floor.
pub fn create_passphrase(
    fs: &FsKeys,
    passphrase: &[u8],
    params: Argon2Params,
    rng: &mut dyn Rng,
) -> Result<Vec<u8>> {
    params.validate_for_create()?;

    let slot_id: [u8; 16] = rng::array(rng)?;
    let salt: [u8; 32] = rng::array(rng)?;
    let mut slot = slot_prefix(TYPE_PASSPHRASE, &slot_id);
    slot.extend_from_slice(&params.m_cost_kib.to_be_bytes());
    slot.extend_from_slice(&params.t_cost.to_be_bytes());
    slot.extend_from_slice(&params.p_cost.to_be_bytes());
    slot.extend_from_slice(&salt);
    let secret = params.derive(passphrase, &salt)?;
    wrap(slot, &secret, &slot_id, fs, rng)
}

/// Create a recovery-key keyslot. Returns the slot and the new recovery key.
pub fn create_recovery(fs: &FsKeys, rng: &mut dyn Rng) -> Result<(Vec<u8>, RecoveryKey)> {
    let slot_id: [u8; 16] = rng::array(rng)?;
    let key = Zeroizing::new(rng::array::<32>(rng)?);
    let slot = wrap(
        slot_prefix(TYPE_RECOVERY, &slot_id),
        &key,
        &slot_id,
        fs,
        rng,
    )?;
    Ok((slot, key))
}

/// Length of a device keyslot as the header holds it.
pub const DEVICE_SLOT_LEN: usize = 20 + 32 + kem::XWING_CT_LEN + 32 + 24 + BUNDLE_LEN + 16;
/// Length of a device keyslot's extra: its FrodoKEM ciphertext.
pub const DEVICE_EXTRA_LEN: usize = kem::FRODO_CT_LEN;

/// Create a keyslot for a device, by encapsulation to both of its KEM keys
/// (formats.md §7.6). The device's key must already be verified (certificate
/// and fingerprint, G1), and `frodo` must be the key its `frodo_fp` names.
/// Returns the full slot: the slot with its extra appended.
pub fn create_device(
    fs: &FsKeys,
    recipient: &DevicePublic,
    frodo: &kem::FrodoPublic,
    rng: &mut dyn Rng,
) -> Result<Vec<u8>> {
    if frodo.fingerprint() != recipient.frodo_fp() {
        return Err(Error::Param);
    }
    let slot_id: [u8; 16] = rng::array(rng)?;
    let e = kem::encaps(recipient.kem(), frodo, rng)?;
    let mut slot = slot_prefix(TYPE_DEVICE, &slot_id);
    slot.extend_from_slice(&recipient.fingerprint());
    slot.extend_from_slice(&e.ct_x);
    slot.extend_from_slice(&fingerprint(&e.ct_f));
    let mut slot = wrap(slot, &e.secret, &slot_id, fs, rng)?;
    slot.extend_from_slice(&e.ct_f);
    Ok(slot)
}

fn device_parts(slot: &[u8]) -> Result<(&[u8], Option<&[u8]>)> {
    if slot_info(slot)?.slot_type != TYPE_DEVICE {
        return Err(Error::Param);
    }
    match slot.len() {
        DEVICE_SLOT_LEN => Ok((slot, None)),
        n if n == DEVICE_SLOT_LEN + DEVICE_EXTRA_LEN => {
            let (s, e) = slot.split_at(DEVICE_SLOT_LEN);
            Ok((s, Some(e)))
        }
        _ => Err(Error::Format),
    }
}

/// `frodo_ct_fp` of a device keyslot, full or not: the name of its extra.
pub fn device_extra_fp(slot: &[u8]) -> Result<[u8; 32]> {
    let (s, _) = device_parts(slot)?;
    Reader::new(&s[20 + 32 + kem::XWING_CT_LEN..]).array()
}

/// The extra a full device slot carries, if it carries one.
pub fn device_extra(slot: &[u8]) -> Result<Option<&[u8]>> {
    Ok(device_parts(slot)?.1)
}

/// The slot as the header holds it: a full device slot without its extra,
/// any other slot as is.
pub fn compact(slot: &[u8]) -> &[u8] {
    match device_parts(slot) {
        Ok((s, _)) => s,
        Err(_) => slot,
    }
}

/// A device slot with `extra` appended, if `extra` is the one it names.
pub fn join_extra(slot: &[u8], extra: &[u8]) -> Result<Vec<u8>> {
    let s = compact(slot);
    if extra.len() != DEVICE_EXTRA_LEN || fingerprint(extra) != device_extra_fp(s)? {
        return Err(Error::Format);
    }
    let mut out = s.to_vec();
    out.extend_from_slice(extra);
    Ok(out)
}

/// A passkey's credential id in the server's credential store
/// (spec/auth.md §4.1), from its WebAuthn credential id (`rawId`):
/// `BLAKE3.derive_key("zen/v1/passkey-id", rawId)`. WebAuthn PRF
/// keyslots name their passkey by it.
pub fn passkey_credential_id(webauthn_id: &[u8]) -> [u8; 32] {
    blake3::derive_key(crate::labels::PASSKEY_ID, webauthn_id)
}

/// Create a keyslot that opens with a passkey's WebAuthn PRF output
/// (spec/formats.md §6, type 4).
///
/// * `credential_id`: the passkey's 32-byte credential id in the server's
///   credential store ([`passkey_credential_id`]), so a client finds the
///   slot of the passkey it signed in with.
/// * `prf_salt`: 32 random bytes the client chose for this slot and passed
///   to the authenticator as the PRF input (`prf.eval.first`).
/// * `prf_output`: the authenticator's 32-byte PRF result for that salt.
pub fn create_webauthn_prf(
    fs: &FsKeys,
    credential_id: &[u8; 32],
    prf_salt: &[u8; 32],
    prf_output: &[u8; 32],
    rng: &mut dyn Rng,
) -> Result<Vec<u8>> {
    let slot_id: [u8; 16] = rng::array(rng)?;
    let mut slot = slot_prefix(TYPE_WEBAUTHN_PRF, &slot_id);
    slot.extend_from_slice(credential_id);
    slot.extend_from_slice(prf_salt);
    wrap(slot, prf_output, &slot_id, fs, rng)
}

/// The credential id and PRF salt of a WebAuthn PRF keyslot: what a
/// client needs to ask the authenticator for the PRF output.
pub fn webauthn_prf_params(slot: &[u8]) -> Result<([u8; 32], [u8; 32])> {
    check_prefix(slot)?;
    let mut r = Reader::new(&slot[2..]);
    if r.u8()? != TYPE_WEBAUTHN_PRF {
        return Err(Error::Param);
    }
    if r.u8()? != 0 {
        return Err(Error::Format);
    }
    let _slot_id: [u8; 16] = r.array()?;
    Ok((r.array()?, r.array()?))
}

/// The slot secret of an OPAQUE export key:
/// `BLAKE3.derive_key("zen/v1/opaque-keyslot", export_key)`. The export key
/// is 64 bytes and may serve other uses; the slot uses a 32-byte derivation
/// of its own.
fn opaque_slot_secret(export_key: &[u8; OPAQUE_EXPORT_KEY_LEN]) -> Key32 {
    Zeroizing::new(blake3::derive_key(labels::OPAQUE_KEYSLOT, export_key))
}

/// Create a keyslot that opens with an OPAQUE export key
/// (spec/formats.md §6, type 5).
///
/// * `credential_id`: the OPAQUE credential's 32-byte id in the server's
///   credential store, which is also the `device_fp` of its sessions, so
///   a client finds the slot of the credential it signed in with.
/// * `export_key`: the 64-byte export key the client got from that
///   credential's registration or from a sign-in with it. A new
///   registration (a password change) gives a new export key, so the
///   client re-wraps its slot then.
pub fn create_opaque_export(
    fs: &FsKeys,
    credential_id: &[u8; 32],
    export_key: &[u8; OPAQUE_EXPORT_KEY_LEN],
    rng: &mut dyn Rng,
) -> Result<Vec<u8>> {
    let slot_id: [u8; 16] = rng::array(rng)?;
    let mut slot = slot_prefix(TYPE_OPAQUE_EXPORT, &slot_id);
    slot.extend_from_slice(credential_id);
    wrap(slot, &opaque_slot_secret(export_key), &slot_id, fs, rng)
}

/// The credential id of an OPAQUE export-key keyslot.
pub fn opaque_export_credential(slot: &[u8]) -> Result<[u8; 32]> {
    check_prefix(slot)?;
    let mut r = Reader::new(&slot[2..]);
    if r.u8()? != TYPE_OPAQUE_EXPORT {
        return Err(Error::Param);
    }
    if r.u8()? != 0 {
        return Err(Error::Format);
    }
    let _slot_id: [u8; 16] = r.array()?;
    r.array()
}

/// Slot type: passphrase.
pub const SLOT_PASSPHRASE: u8 = TYPE_PASSPHRASE;
/// Slot type: recovery key.
pub const SLOT_RECOVERY: u8 = TYPE_RECOVERY;
/// Slot type: device (X-Wing + FrodoKEM).
pub const SLOT_DEVICE: u8 = TYPE_DEVICE;
/// Slot type: WebAuthn PRF.
pub const SLOT_WEBAUTHN_PRF: u8 = TYPE_WEBAUTHN_PRF;
/// Slot type: OPAQUE export key.
pub const SLOT_OPAQUE_EXPORT: u8 = TYPE_OPAQUE_EXPORT;

/// The public part of a keyslot's prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotInfo {
    /// `slot_type` (any value: unknown types are reported, not refused).
    pub slot_type: u8,
    /// `slot_id`.
    pub slot_id: [u8; 16],
}

/// Read a keyslot's type and id. Unknown slot types are accepted, so a
/// header can carry slots that a newer client wrote.
pub fn slot_info(slot: &[u8]) -> Result<SlotInfo> {
    check_prefix(slot)?;
    let mut r = Reader::new(&slot[2..]);
    let slot_type = r.u8()?;
    if r.u8()? != 0 {
        return Err(Error::Format);
    }
    Ok(SlotInfo {
        slot_type,
        slot_id: r.array()?,
    })
}

/// The recipient fingerprint of a device keyslot: lets a device find its slot.
pub fn device_recipient(slot: &[u8]) -> Result<[u8; 32]> {
    if slot_info(slot)?.slot_type != TYPE_DEVICE {
        return Err(Error::Param);
    }
    Reader::new(&slot[20..]).array()
}

/// Unlock a keyslot and return the fs keys it wraps.
pub fn open(slot: &[u8], unlock: Unlock<'_>) -> Result<FsKeys> {
    check_prefix(slot)?;
    // A device slot opens only with its extra (formats.md §12.2).
    let (slot, extra) = match slot_info(slot)?.slot_type {
        TYPE_DEVICE => device_parts(slot)?,
        _ => (slot, None),
    };
    let mut r = Reader::new(&slot[2..]);
    let slot_type = r.u8()?;
    if r.u8()? != 0 {
        return Err(Error::Format);
    }
    let slot_id: [u8; 16] = r.array()?;
    let secret: Key32 = match (slot_type, unlock) {
        (TYPE_PASSPHRASE, Unlock::Passphrase(pw)) => {
            let params = Argon2Params {
                m_cost_kib: r.u32()?,
                t_cost: r.u32()?,
                p_cost: r.u32()?,
            };
            params.validate_for_open()?;
            let salt: [u8; 32] = r.array()?;
            params.derive(pw, &salt)?
        }
        (TYPE_RECOVERY, Unlock::Recovery(key)) => Zeroizing::new(*key),
        (TYPE_DEVICE, Unlock::Device(dev)) => {
            let fp: [u8; 32] = r.array()?;
            if fp != dev.public().fingerprint() {
                return Err(Error::Decrypt);
            }
            let ct_x = r.take(kem::XWING_CT_LEN)?;
            let extra_fp: [u8; 32] = r.array()?;
            // Without its own extra, the slot can't open (formats.md §12.2).
            let ct_f = extra.ok_or(Error::Param)?;
            if fingerprint(ct_f) != extra_fp {
                return Err(Error::Param);
            }
            kem::decaps(dev.kem(), dev.frodo(), ct_x, ct_f)?
        }
        (TYPE_WEBAUTHN_PRF, Unlock::WebAuthnPrf(out)) => {
            let _credential_id: [u8; 32] = r.array()?;
            let _prf_salt: [u8; 32] = r.array()?;
            Zeroizing::new(*out)
        }
        (TYPE_OPAQUE_EXPORT, Unlock::OpaqueExport(key)) => {
            let _credential_id: [u8; 32] = r.array()?;
            opaque_slot_secret(key)
        }
        (
            TYPE_PASSPHRASE | TYPE_RECOVERY | TYPE_DEVICE | TYPE_WEBAUTHN_PRF | TYPE_OPAQUE_EXPORT,
            _,
        ) => {
            return Err(Error::Param);
        }
        _ => return Err(Error::Format),
    };
    let rest = r.rest();
    let prefix = &slot[..slot.len() - rest.len()];
    let mut r = Reader::new(rest);
    let nonce: [u8; 24] = r.array()?;
    let ct = r.rest();
    if ct.len() != BUNDLE_LEN + 16 {
        return Err(Error::Format);
    }
    let kek = kdf(labels::KEYSLOT_KEK, &secret, &slot_id);
    let bundle = Zeroizing::new(
        XChaCha20Poly1305::new(&Key::from(*kek))
            .decrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: ct,
                    aad: &keyslot_aad(prefix),
                },
            )
            .map_err(|_| Error::Decrypt)?,
    );
    FsKeys::from_bundle(&bundle)
}
