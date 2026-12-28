//! The combined KEM: X-Wing + HQC-128 (spec/formats.md §7.6).
//!
//! ```text
//! (ct_x, ss_x) = X-Wing.Encaps(ek_x)
//! (ct_h, ss_h) = HQC-128.Encaps(ek_h)
//! secret       = KDF("zen/v1/kem-combine", ss_x, ss_h || FP(ct_x) || FP(ct_h) || FP(ek_h))
//! ```
//!
//! HQC rests on decoding codes, not on lattices, so a weakness of the module
//! lattices under ML-KEM doesn't carry over to it. Each KEM is IND-CCA on its
//! own, and the secret hashes both ciphertexts, so the pair stays IND-CCA if
//! either holds.

use crate::kdf::{Key32, fingerprint, kdf};
use crate::labels;
use crate::rng::{self, Rng};
use crate::{Error, Result};
use hqc_kem::hqc128;
use x_wing::Decapsulate;
use zeroize::Zeroizing;

/// Length of an HQC-128 public key.
pub const HQC_EK_LEN: usize = hqc128::PUBLIC_KEY_SIZE;
/// Length of an HQC-128 ciphertext, with its salt.
pub const HQC_CT_LEN: usize = hqc128::CIPHERTEXT_SIZE;
/// Length of an HQC key pair's seed.
pub const HQC_SEED_LEN: usize = 32;
/// Length of an X-Wing ciphertext.
pub const XWING_CT_LEN: usize = x_wing::CIPHERTEXT_SIZE;
/// Length of an X-Wing public key.
pub const XWING_EK_LEN: usize = x_wing::ENCAPSULATION_KEY_SIZE;

/// The HQC seed of a 32-byte secret, under `label` (spec/formats.md §7.1,
/// §13.3): `KDF(label, secret, "")`.
pub fn hqc_seed(label: &str, secret: &[u8; 32]) -> Key32 {
    kdf(label, secret, &[])
}

/// An HQC-128 key pair, made from its seed.
pub struct HqcKeys {
    dk: hqc128::DecapsulationKey,
    ek: Vec<u8>,
    fp: [u8; 32],
}

impl HqcKeys {
    /// The key pair of a 32-byte seed (FIPS 207's key generation from a seed).
    pub fn from_seed(seed: &[u8; HQC_SEED_LEN]) -> Self {
        let (ek, dk) = hqc128::generate_key_deterministic(seed);
        let ek = ek.as_ref().to_vec();
        let fp = fingerprint(&ek);
        HqcKeys { dk, ek, fp }
    }

    /// The encoded public key (2,241 bytes).
    pub fn public(&self) -> &[u8] {
        &self.ek
    }

    /// `FP(public key)`.
    pub fn fingerprint(&self) -> [u8; 32] {
        self.fp
    }
}

/// An HQC public key, decoded.
#[derive(Clone)]
pub struct HqcPublic {
    ek: hqc128::EncapsulationKey,
    fp: [u8; 32],
}

impl HqcPublic {
    /// Decode a 2,241-byte public key.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != HQC_EK_LEN {
            return Err(Error::Format);
        }
        let ek = hqc128::EncapsulationKey::try_from(bytes).map_err(|_| Error::Format)?;
        Ok(HqcPublic {
            ek,
            fp: fingerprint(bytes),
        })
    }

    /// Decode, and check that it is the key `fp` names.
    pub fn decode_checked(bytes: &[u8], fp: &[u8; 32]) -> Result<Self> {
        let k = Self::decode(bytes)?;
        if &k.fp != fp {
            return Err(Error::Format);
        }
        Ok(k)
    }

    /// `FP(public key)`.
    pub fn fingerprint(&self) -> [u8; 32] {
        self.fp
    }
}

/// The output of an encapsulation to both KEMs.
pub struct Encapsulated {
    /// X-Wing's ciphertext (1,120 bytes).
    pub ct_x: Vec<u8>,
    /// HQC's ciphertext (4,433 bytes).
    pub ct_h: Vec<u8>,
    /// The combined secret.
    pub secret: Key32,
}

fn combine(ss_x: &[u8; 32], ss_h: &[u8], ct_x: &[u8], ct_h: &[u8], ek_h: &[u8; 32]) -> Key32 {
    let mut info = Zeroizing::new(Vec::with_capacity(ss_h.len() + 96));
    info.extend_from_slice(ss_h);
    info.extend_from_slice(&fingerprint(ct_x));
    info.extend_from_slice(&fingerprint(ct_h));
    info.extend_from_slice(ek_h);
    kdf(labels::KEM_COMBINE, ss_x, &info)
}

/// Encapsulate to an X-Wing key and an HQC key at once.
pub fn encaps(
    ek_x: &x_wing::EncapsulationKey,
    ek_h: &HqcPublic,
    rng: &mut dyn Rng,
) -> Result<Encapsulated> {
    let randomness = Zeroizing::new(rng::array::<{ x_wing::ENCAPSULATION_RANDOMNESS_SIZE }>(
        rng,
    )?);
    let (ct_x, ss_x) = ek_x.encapsulate_deterministic(&(*randomness).into());
    let ss_x = Zeroizing::new(<[u8; 32]>::from(ss_x));
    // HQC's randomness: its message and its salt (FIPS 207's Encaps).
    let m = Zeroizing::new(rng::array::<{ hqc128::MESSAGE_SIZE }>(rng)?);
    let salt = rng::array::<{ hqc128::SALT_SIZE }>(rng)?;
    let (ct_h, ss_h) = ek_h
        .ek
        .encapsulate_deterministic(&m[..], &salt)
        .map_err(|_| Error::Param)?;
    let secret = combine(&ss_x, ss_h.as_ref(), &ct_x, ct_h.as_ref(), &ek_h.fp);
    Ok(Encapsulated {
        ct_x: ct_x.to_vec(),
        ct_h: ct_h.as_ref().to_vec(),
        secret,
    })
}

/// Decapsulate both ciphertexts and combine them. A tampered ciphertext
/// gives a wrong secret (implicit rejection), never an error; a wrong length
/// is a format error.
pub fn decaps(
    dk_x: &x_wing::DecapsulationKey,
    dk_h: &HqcKeys,
    ct_x: &[u8],
    ct_h: &[u8],
) -> Result<Key32> {
    let cx = x_wing::Ciphertext::try_from(ct_x).map_err(|_| Error::Format)?;
    if ct_h.len() != HQC_CT_LEN {
        return Err(Error::Format);
    }
    let ch = hqc128::Ciphertext::try_from(ct_h).map_err(|_| Error::Format)?;
    let ss_x = Zeroizing::new(<[u8; 32]>::from(dk_x.decapsulate(&cx)));
    let ss_h = dk_h.dk.decapsulate(&ch);
    Ok(combine(&ss_x, ss_h.as_ref(), ct_x, ct_h, &dk_h.fp))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::DetRng;
    use x_wing::Decapsulator;

    fn hqc(b: u8) -> HqcKeys {
        HqcKeys::from_seed(&hqc_seed(labels::DEVICE_KEM_HQC, &[b; 32]))
    }

    fn keys() -> (x_wing::DecapsulationKey, HqcKeys) {
        (x_wing::DecapsulationKey::from([3u8; 32]), hqc(4))
    }

    #[test]
    fn sizes() {
        let (x, h) = keys();
        assert_eq!(h.public().len(), HQC_EK_LEN);
        assert_eq!((HQC_EK_LEN, HQC_CT_LEN), (2_241, 4_433));
        let p = HqcPublic::decode(h.public()).unwrap();
        let e = encaps(x.encapsulation_key(), &p, &mut DetRng::new("sizes")).unwrap();
        assert_eq!(e.ct_x.len(), XWING_CT_LEN);
        assert_eq!(e.ct_h.len(), HQC_CT_LEN);
    }

    #[test]
    fn round_trip_and_tampering() {
        let (x, h) = keys();
        let p = HqcPublic::decode(h.public()).unwrap();
        let e = encaps(x.encapsulation_key(), &p, &mut DetRng::new("rt")).unwrap();
        let s = decaps(&x, &h, &e.ct_x, &e.ct_h).unwrap();
        assert_eq!(*s, *e.secret);
        // A flipped byte in either ciphertext gives another secret.
        let mut cx = e.ct_x.clone();
        cx[5] ^= 1;
        assert_ne!(*decaps(&x, &h, &cx, &e.ct_h).unwrap(), *e.secret);
        let mut ch = e.ct_h.clone();
        ch[100] ^= 1;
        assert_ne!(*decaps(&x, &h, &e.ct_x, &ch).unwrap(), *e.secret);
        // Another HQC key gives another secret.
        assert_ne!(*decaps(&x, &hqc(5), &e.ct_x, &e.ct_h).unwrap(), *e.secret);
        // Wrong lengths are format errors.
        assert!(decaps(&x, &h, &e.ct_x[1..], &e.ct_h).is_err());
        assert!(decaps(&x, &h, &e.ct_x, &e.ct_h[1..]).is_err());
    }

    /// HQC's implicit rejection (FIPS 207): a tampered ciphertext gives a
    /// secret of its own, not an error and not the right one. The slot's
    /// extra check (`Error::Param`) relies on this being the only outcome.
    #[test]
    fn implicit_rejection() {
        let h = hqc(6);
        let p = hqc128::EncapsulationKey::try_from(h.public()).unwrap();
        let (ct, ss) = p.encapsulate_deterministic(&[7; 16], &[8; 16]).unwrap();
        assert_eq!(h.dk.decapsulate(&ct).as_ref(), ss.as_ref());
        for at in [0, 2_000, HQC_CT_LEN - 1] {
            let mut bad = ct.as_ref().to_vec();
            bad[at] ^= 1;
            let bad = hqc128::Ciphertext::try_from(&bad[..]).unwrap();
            let r = h.dk.decapsulate(&bad);
            assert_ne!(r.as_ref(), ss.as_ref());
            // Deterministic: the same tampered ciphertext, the same secret.
            assert_eq!(h.dk.decapsulate(&bad).as_ref(), r.as_ref());
        }
    }

    #[test]
    fn seeds_are_deterministic() {
        assert_eq!(hqc(9).public(), hqc(9).public());
        assert_ne!(hqc(9).public(), hqc(10).public());
        assert_ne!(
            *hqc_seed(labels::DEVICE_KEM_HQC, &[1; 32]),
            *hqc_seed(labels::SVC_INBOX_HQC, &[1; 32])
        );
    }

    #[test]
    fn checked_decode() {
        let (_, h) = keys();
        assert!(HqcPublic::decode_checked(h.public(), &h.fingerprint()).is_ok());
        assert!(HqcPublic::decode_checked(h.public(), &[0; 32]).is_err());
        assert!(HqcPublic::decode(&h.public()[1..]).is_err());
    }

    /// Each input of the combiner changes the secret: a KEM whose shared
    /// secret were left out would add nothing (formats.md §7.6).
    #[test]
    fn combine_binds_every_input() {
        let (ss_x, ss_h, ct_x, ct_h, ek_h) = ([1; 32], [2; 32], [3; 8], [4; 8], [5; 32]);
        let base = *combine(&ss_x, &ss_h, &ct_x, &ct_h, &ek_h);
        for other in [
            combine(&[9; 32], &ss_h, &ct_x, &ct_h, &ek_h),
            combine(&ss_x, &[9; 32], &ct_x, &ct_h, &ek_h),
            combine(&ss_x, &ss_h, &[9; 8], &ct_h, &ek_h),
            combine(&ss_x, &ss_h, &ct_x, &[9; 8], &ek_h),
            combine(&ss_x, &ss_h, &ct_x, &ct_h, &[9; 32]),
        ] {
            assert_ne!(*other, base);
        }
    }
}
