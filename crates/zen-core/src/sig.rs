//! Hybrid signatures (Ed25519 + ML-DSA-65), identities and device certificates
//! (spec/formats.md §6–§7, GAPS G1).
//!
//! A message is signed as `SM = "zen/v1/sig" || 0x00 || lp(purpose) || msg`.
//! Both halves sign `SM` deterministically. **Both** must verify.
//!
//! The trust roots ([`labels::TRUST_ROOTS`]: ACL versions and signed fs
//! headers) take a third half, SLH-DSA-SHAKE-128s over the same `SM`, and
//! all three must verify (spec/formats.md §7.3). Only user identities have an
//! SLH-DSA key; a device's signing identity doesn't.

use crate::encoding::{Reader, lp};
use crate::kdf::{Key32, fingerprint, kdf};
use crate::labels;
use crate::rng::{self, Rng};
use crate::suite::{FORMAT_VERSION, Suite, check_prefix};
use crate::{Error, Result};
use ed25519_dalek::Signer as _;
use ml_dsa::signature::Keypair as _;
use ml_dsa::{EncodedSignature, EncodedVerifyingKey, MlDsa65};
use slh_dsa::Shake128s;
use std::sync::OnceLock;
use x_wing::{Decapsulator, KeyExport};
use zeroize::Zeroizing;

/// Ed25519 signature length.
pub const ED25519_SIG_LEN: usize = 64;
/// ML-DSA-65 signature length.
pub const ML_DSA_65_SIG_LEN: usize = 3309;
/// ML-DSA-65 verifying key length.
pub const ML_DSA_65_VK_LEN: usize = 1952;
/// SLH-DSA-SHAKE-128s signature length.
pub const SLH_DSA_SIG_LEN: usize = 7856;
/// SLH-DSA-SHAKE-128s public key length (`PK.seed || PK.root`).
pub const SLH_DSA_PK_LEN: usize = 32;
/// Encoded hybrid signature: `format || suite || ed25519[64] || ml-dsa-65[3309]`.
pub const SIGNATURE_LEN: usize = 2 + ED25519_SIG_LEN + ML_DSA_65_SIG_LEN;
/// Encoded trust-root signature: `hybrid signature || slh-dsa[7856]`.
pub const TRUST_ROOT_SIGNATURE_LEN: usize = SIGNATURE_LEN + SLH_DSA_SIG_LEN;
/// Encoded public identity without an SLH-DSA key (a device's signing
/// identity): `format || suite || ed25519_pk[32] || ml-dsa-65_vk[1952]`.
pub const PUBLIC_IDENTITY_LEN: usize = 2 + 32 + ML_DSA_65_VK_LEN;
/// Encoded user identity: the device form `|| slh-dsa_pk[32]`.
pub const USER_IDENTITY_LEN: usize = PUBLIC_IDENTITY_LEN + SLH_DSA_PK_LEN;
/// X-Wing encapsulation key length.
pub const XWING_EK_LEN: usize = x_wing::ENCAPSULATION_KEY_SIZE;
/// Encoded device public key: `public_identity || xwing_ek[1216] || frodo_fp[32]`.
pub const DEVICE_PUBLIC_LEN: usize = PUBLIC_IDENTITY_LEN + XWING_EK_LEN + 32;

/// The SLH-DSA seeds' length: `SK.seed || SK.prf || PK.seed`, 16 B each.
const SLH_SEED_LEN: usize = 48;

fn signed_message(purpose: &str, msg: &[u8]) -> Result<Vec<u8>> {
    if !labels::SIG_PURPOSES.contains(&purpose) {
        return Err(Error::Param);
    }
    let mut sm = Vec::with_capacity(labels::SIG_DOMAIN.len() + 5 + purpose.len() + msg.len());
    sm.extend_from_slice(labels::SIG_DOMAIN.as_bytes());
    sm.push(0);
    lp(&mut sm, purpose.as_bytes());
    sm.extend_from_slice(msg);
    Ok(sm)
}

/// Whether `purpose` takes the trust-root signature.
pub fn is_trust_root(purpose: &str) -> bool {
    labels::TRUST_ROOTS.contains(&purpose)
}

/// A hybrid signing identity (a user identity, or a device's signing half),
/// derived from one 32-byte seed.
///
/// A user identity also has an SLH-DSA key for the trust roots. Its public
/// key is the root of a tree of hashes (about 0.1 s natively), so the key,
/// and the public identity, are made when first needed and kept.
pub struct SigningIdentity {
    ed: ed25519_dalek::SigningKey,
    ml: ml_dsa::SigningKey<MlDsa65>,
    slh_seed: Option<Zeroizing<[u8; SLH_SEED_LEN]>>,
    slh: OnceLock<slh_dsa::SigningKey<Shake128s>>,
    public: OnceLock<PublicIdentity>,
    /// A user identity's seed, kept so a recovery key can seal it
    /// (spec/formats.md §7.7).
    seed: Option<Key32>,
}

impl SigningIdentity {
    /// Derive a **user** identity (a member's, or a password-derived one)
    /// from a 32-byte seed: Ed25519, ML-DSA-65 and SLH-DSA-SHAKE-128s.
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        let mut id = Self::device_from_seed(seed);
        id.slh_seed = Some(crate::kem::xof::<SLH_SEED_LEN>(labels::SIG_SLH_DSA, seed));
        id.seed = Some(Zeroizing::new(*seed));
        id
    }

    /// Derive a **device's** signing identity from a 32-byte seed: Ed25519
    /// and ML-DSA-65 only, since devices never sign trust roots.
    pub fn device_from_seed(seed: &[u8; 32]) -> Self {
        let ed_seed = kdf(labels::SIG_ED25519, seed, &[]);
        let ml_seed = kdf(labels::SIG_ML_DSA_65, seed, &[]);
        SigningIdentity {
            ed: ed25519_dalek::SigningKey::from_bytes(&ed_seed),
            ml: ml_dsa::SigningKey::<MlDsa65>::from_seed(&(*ml_seed).into()),
            slh_seed: None,
            slh: OnceLock::new(),
            public: OnceLock::new(),
            seed: None,
        }
    }

    /// Generate a fresh user identity. Returns the seed, which must be stored securely.
    pub fn generate(rng: &mut dyn Rng) -> Result<(Self, Key32)> {
        let seed = Zeroizing::new(rng::array::<32>(rng)?);
        Ok((Self::from_seed(&seed), seed))
    }

    /// A user identity's seed (None for a device's signing identity).
    /// Secret: whoever holds it signs as the user. An app keeps it only
    /// sealed (spec/zendb.md §9.3, the vault's `identity` record).
    pub fn user_seed(&self) -> Option<&[u8; 32]> {
        self.seed.as_deref()
    }

    /// Whether this is a user identity, able to sign the trust roots.
    pub fn is_user(&self) -> bool {
        self.slh_seed.is_some()
    }

    fn slh(&self) -> Option<&slh_dsa::SigningKey<Shake128s>> {
        let s = self.slh_seed.as_ref()?;
        Some(self.slh.get_or_init(|| {
            // FIPS 205's slh_keygen_internal(SK.seed, SK.prf, PK.seed).
            slh_dsa::SigningKey::<Shake128s>::slh_keygen_internal(&s[..16], &s[16..32], &s[32..])
        }))
    }

    /// The public half (made once, then kept).
    pub fn public(&self) -> PublicIdentity {
        self.public
            .get_or_init(|| PublicIdentity {
                ed: self.ed.verifying_key(),
                ml: self.ml.verifying_key(),
                slh: self
                    .slh()
                    .map(|k| AsRef::<slh_dsa::VerifyingKey<Shake128s>>::as_ref(k).clone()),
            })
            .clone()
    }

    /// Sign `msg` for `purpose` (one of [`labels::SIG_PURPOSES`]). A trust
    /// root ([`labels::TRUST_ROOTS`]) gets the three-half signature, and
    /// needs a user identity (`Error::Param` otherwise).
    pub fn sign(&self, purpose: &str, msg: &[u8]) -> Result<Vec<u8>> {
        let sm = signed_message(purpose, msg)?;
        let slh = if is_trust_root(purpose) {
            Some(self.slh().ok_or(Error::Param)?)
        } else {
            None
        };
        let ed = self.ed.sign(&sm);
        let ml = self
            .ml
            .expanded_key()
            .sign_deterministic(&sm, &[])
            .map_err(|_| Error::Param)?;
        let mut out = Vec::with_capacity(TRUST_ROOT_SIGNATURE_LEN);
        out.extend_from_slice(&[FORMAT_VERSION, Suite::Modern as u8]);
        out.extend_from_slice(&ed.to_bytes());
        out.extend_from_slice(&ml.encode());
        if let Some(slh) = slh {
            // FIPS 205's pure, external SLH-DSA.Sign with an empty context,
            // deterministic (opt_rand = PK.seed).
            let sig = slh
                .try_sign_with_context(&sm, &[], None)
                .map_err(|_| Error::Param)?;
            out.extend_from_slice(&sig.to_bytes());
        }
        Ok(out)
    }
}

/// The public half of a [`SigningIdentity`].
#[derive(Clone, Debug, PartialEq)]
pub struct PublicIdentity {
    ed: ed25519_dalek::VerifyingKey,
    ml: ml_dsa::VerifyingKey<MlDsa65>,
    slh: Option<slh_dsa::VerifyingKey<Shake128s>>,
}

impl PublicIdentity {
    /// Encode as `format || suite || ed25519_pk || ml-dsa-65_vk [|| slh-dsa_pk]`:
    /// 2,018 B for a user identity, 1,986 B for a device's.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(USER_IDENTITY_LEN);
        out.extend_from_slice(&[FORMAT_VERSION, Suite::Modern as u8]);
        out.extend_from_slice(self.ed.as_bytes());
        out.extend_from_slice(&self.ml.encode());
        if let Some(slh) = &self.slh {
            out.extend_from_slice(&slh.to_bytes());
        }
        out
    }

    /// Decode an encoded public identity of either form, told apart by its
    /// length.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        check_prefix(bytes)?;
        let mut r = Reader::new(&bytes[2..]);
        let ed = ed25519_dalek::VerifyingKey::from_bytes(&r.array()?).map_err(|_| Error::Format)?;
        let vk = EncodedVerifyingKey::<MlDsa65>::try_from(r.take(ML_DSA_65_VK_LEN)?)
            .map_err(|_| Error::Format)?;
        let slh = match bytes.len() {
            PUBLIC_IDENTITY_LEN => None,
            USER_IDENTITY_LEN => Some(
                slh_dsa::VerifyingKey::<Shake128s>::try_from(r.take(SLH_DSA_PK_LEN)?)
                    .map_err(|_| Error::Format)?,
            ),
            _ => return Err(Error::Format),
        };
        r.finish()?;
        Ok(PublicIdentity {
            ed,
            ml: ml_dsa::VerifyingKey::decode(&vk),
            slh,
        })
    }

    /// Decode a **user** identity (2,018 B), where one is expected: the
    /// ACL's members, a certificate's signer, a password account. The
    /// device form is refused.
    pub fn decode_user(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != USER_IDENTITY_LEN {
            return Err(Error::Format);
        }
        Self::decode(bytes)
    }

    /// Whether this is a user identity (it has an SLH-DSA key).
    pub fn is_user(&self) -> bool {
        self.slh.is_some()
    }

    /// `FP(encode())`.
    pub fn fingerprint(&self) -> [u8; 32] {
        fingerprint(&self.encode())
    }

    /// Verify a signature for `purpose`. Fails unless **every** half verifies:
    /// two for most purposes, three for a trust root ([`labels::TRUST_ROOTS`]),
    /// which also needs a user identity.
    pub fn verify(&self, purpose: &str, msg: &[u8], signature: &[u8]) -> Result<()> {
        check_prefix(signature).map_err(|_| Error::Signature)?;
        let trust_root = is_trust_root(purpose);
        let want = if trust_root {
            TRUST_ROOT_SIGNATURE_LEN
        } else {
            SIGNATURE_LEN
        };
        if signature.len() != want {
            return Err(Error::Signature);
        }
        let sm = signed_message(purpose, msg)?;
        let (hybrid, slh_bytes) = signature[2..].split_at(SIGNATURE_LEN - 2);
        let (ed_bytes, ml_bytes) = hybrid.split_at(ED25519_SIG_LEN);
        let ed_sig =
            ed25519_dalek::Signature::from_slice(ed_bytes).map_err(|_| Error::Signature)?;
        let ed_ok = self.ed.verify_strict(&sm, &ed_sig).is_ok();
        let ml_ok = EncodedSignature::<MlDsa65>::try_from(ml_bytes)
            .ok()
            .and_then(|enc| ml_dsa::Signature::<MlDsa65>::decode(&enc))
            .is_some_and(|sig| self.ml.verify_with_context(&sm, &[], &sig));
        let slh_ok = !trust_root
            || self.slh.as_ref().is_some_and(|vk| {
                slh_dsa::Signature::<Shake128s>::try_from(slh_bytes)
                    .is_ok_and(|sig| vk.try_verify_with_context(&sm, &[], &sig).is_ok())
            });
        if ed_ok && ml_ok && slh_ok {
            Ok(())
        } else {
            Err(Error::Signature)
        }
    }
}

/// A device's secret keys: a signing identity, an X-Wing decapsulation key and
/// a FrodoKEM key pair, all derived from one 32-byte device secret
/// (spec/formats.md §7.1). The FrodoKEM pair is made when first needed, since
/// signing doesn't need it and making it takes milliseconds.
pub struct DeviceSecret {
    sig: SigningIdentity,
    kem: x_wing::DecapsulationKey,
    frodo_seed: Zeroizing<[u8; crate::kem::FRODO_SEED_LEN]>,
    frodo: std::sync::OnceLock<crate::kem::FrodoKeys>,
}

impl DeviceSecret {
    /// Derive from a 32-byte device secret.
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        let sig_seed = kdf(labels::DEVICE_SIG, seed, &[]);
        let kem_seed = kdf(labels::DEVICE_KEM, seed, &[]);
        DeviceSecret {
            sig: SigningIdentity::device_from_seed(&sig_seed),
            kem: x_wing::DecapsulationKey::from(*kem_seed),
            frodo_seed: crate::kem::xof88(labels::DEVICE_KEM_FRODO, seed),
            frodo: std::sync::OnceLock::new(),
        }
    }

    /// Generate a fresh device. Returns the seed, which must be stored securely.
    pub fn generate(rng: &mut dyn Rng) -> Result<(Self, Key32)> {
        let seed = Zeroizing::new(rng::array::<32>(rng)?);
        Ok((Self::from_seed(&seed), seed))
    }

    /// The device's signing identity.
    pub fn signing(&self) -> &SigningIdentity {
        &self.sig
    }

    pub(crate) fn kem(&self) -> &x_wing::DecapsulationKey {
        &self.kem
    }

    /// The device's FrodoKEM key pair.
    pub fn frodo(&self) -> &crate::kem::FrodoKeys {
        self.frodo
            .get_or_init(|| crate::kem::FrodoKeys::from_seed(&self.frodo_seed))
    }

    /// The device's FrodoKEM public key (15,632 bytes), which the device
    /// publishes beside its certificate (spec/api.md §15.2).
    pub fn frodo_public(&self) -> &[u8] {
        self.frodo().public()
    }

    /// The public half.
    pub fn public(&self) -> DevicePublic {
        DevicePublic {
            sig: self.sig.public(),
            kem: self.kem.encapsulation_key().clone(),
            frodo_fp: self.frodo().fingerprint(),
        }
    }
}

/// A device's public keys.
#[derive(Clone, Debug, PartialEq)]
pub struct DevicePublic {
    sig: PublicIdentity,
    kem: x_wing::EncapsulationKey,
    frodo_fp: [u8; 32],
}

impl DevicePublic {
    /// Encode as `public_identity || xwing_ek || frodo_fp`.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = self.sig.encode();
        out.extend_from_slice(&self.kem.to_bytes());
        out.extend_from_slice(&self.frodo_fp);
        out
    }

    /// Decode an encoded device public key.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != DEVICE_PUBLIC_LEN {
            return Err(Error::Format);
        }
        let (sig, rest) = bytes.split_at(PUBLIC_IDENTITY_LEN);
        let (kem, frodo_fp) = rest.split_at(XWING_EK_LEN);
        Ok(DevicePublic {
            sig: PublicIdentity::decode(sig)?,
            kem: x_wing::EncapsulationKey::try_from(kem).map_err(|_| Error::Format)?,
            frodo_fp: frodo_fp.try_into().map_err(|_| Error::Format)?,
        })
    }

    /// `FP(encode())`: the device id.
    pub fn fingerprint(&self) -> [u8; 32] {
        fingerprint(&self.encode())
    }

    /// The device's signature verification key.
    pub fn signing(&self) -> &PublicIdentity {
        &self.sig
    }

    pub(crate) fn kem(&self) -> &x_wing::EncapsulationKey {
        &self.kem
    }

    /// `FP` of the device's FrodoKEM public key, which its certificate names.
    pub fn frodo_fp(&self) -> [u8; 32] {
        self.frodo_fp
    }
}

/// Issue a device certificate: the user identity vouches for a device key (G1).
///
/// `body = format || suite || user_fp[32] || device_public || u64(created_unix)`;
/// the certificate is `body || hybrid_signature(SIG_DEVICE_CERT, body)`.
pub fn issue_device_cert(
    user: &SigningIdentity,
    device: &DevicePublic,
    created_unix: u64,
) -> Result<Vec<u8>> {
    if !user.is_user() {
        return Err(Error::Param);
    }
    let mut body = vec![FORMAT_VERSION, Suite::Modern as u8];
    body.extend_from_slice(&user.public().fingerprint());
    body.extend_from_slice(&device.encode());
    body.extend_from_slice(&created_unix.to_be_bytes());
    let sig = user.sign(labels::SIG_DEVICE_CERT, &body)?;
    body.extend_from_slice(&sig);
    Ok(body)
}

/// Verify a device certificate against the expected user identity.
/// Returns the certified device key and the creation time.
pub fn verify_device_cert(user: &PublicIdentity, cert: &[u8]) -> Result<(DevicePublic, u64)> {
    const BODY_LEN: usize = 2 + 32 + DEVICE_PUBLIC_LEN + 8;
    check_prefix(cert)?;
    if cert.len() != BODY_LEN + SIGNATURE_LEN {
        return Err(Error::Format);
    }
    if !user.is_user() {
        return Err(Error::Signature);
    }
    let (body, sig) = cert.split_at(BODY_LEN);
    user.verify(labels::SIG_DEVICE_CERT, body, sig)?;
    let mut r = Reader::new(&body[2..]);
    if r.array::<32>()? != user.fingerprint() {
        return Err(Error::Signature);
    }
    let device = DevicePublic::decode(r.take(DEVICE_PUBLIC_LEN)?)?;
    let created = r.u64()?;
    r.finish()?;
    Ok((device, created))
}
