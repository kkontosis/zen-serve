//! The combined KEM: X-Wing + FrodoKEM-976-SHAKE (spec/formats.md §7.6).
//!
//! ```text
//! (ct_x, ss_x) = X-Wing.Encaps(ek_x)
//! (ct_f, ss_f) = FrodoKEM-976-SHAKE.Encaps(ek_f)
//! secret       = KDF("zen/v1/kem-combine", ss_x, ss_f || FP(ct_x) || FP(ct_f) || FP(ek_f))
//! ```
//!
//! FrodoKEM rests on plain LWE, so a weakness of the module lattices under
//! ML-KEM doesn't carry over to it. Each KEM is IND-CCA on its own, and the
//! secret hashes both ciphertexts, so the pair stays IND-CCA if either holds.

use crate::kdf::{Key32, fingerprint, kdf};
use crate::labels;
use crate::rng::{self, Rng};
use crate::{Error, Result};
use frodo_kem::{Decapsulate, Encapsulate, FrodoKem976Shake as Frodo, FromSeed, Kem, KeyExport};
use frodo_kem::{Seed, TryKeyInit};
use rand_core10::{Infallible, TryCryptoRng, TryRng};
use zeroize::Zeroizing;

/// Length of a FrodoKEM-976-SHAKE public key.
pub const FRODO_EK_LEN: usize = 15_632;
/// Length of a FrodoKEM-976-SHAKE ciphertext, with its salt.
pub const FRODO_CT_LEN: usize = 15_792;
/// Length of a FrodoKEM key pair's seed (`s || seedSE || z`).
pub const FRODO_SEED_LEN: usize = 88;
/// Length of an X-Wing ciphertext.
pub const XWING_CT_LEN: usize = x_wing::CIPHERTEXT_SIZE;
/// Length of an X-Wing public key.
pub const XWING_EK_LEN: usize = x_wing::ENCAPSULATION_KEY_SIZE;

type FrodoDk = <Frodo as Kem>::DecapsulationKey;
type FrodoEk = <Frodo as Kem>::EncapsulationKey;

/// `XOF88(label, key)`: the first 88 bytes of BLAKE3's extended output in
/// `derive_key` mode over `key` (spec/formats.md §7.1).
pub fn xof88(label: &str, key: &[u8; 32]) -> Zeroizing<[u8; FRODO_SEED_LEN]> {
    xof(label, key)
}

/// `XOF<N>(label, key)`: the first `N` bytes of BLAKE3's extended output in
/// `derive_key` mode over `key` (spec/formats.md §7.1; `XOF88`, `XOF48`).
pub fn xof<const N: usize>(label: &str, key: &[u8; 32]) -> Zeroizing<[u8; N]> {
    let mut h = blake3::Hasher::new_derive_key(label);
    h.update(key);
    let mut out = Zeroizing::new([0u8; N]);
    h.finalize_xof().fill(&mut out[..]);
    out
}

/// A FrodoKEM key pair, made from its seed.
pub struct FrodoKeys {
    dk: FrodoDk,
    ek: Vec<u8>,
    fp: [u8; 32],
}

impl FrodoKeys {
    /// The key pair of an 88-byte seed (`Frodo.KeyGen`'s randomness).
    pub fn from_seed(seed: &[u8; FRODO_SEED_LEN]) -> Self {
        let mut s = Seed::<Frodo>::default();
        s.copy_from_slice(seed);
        let (dk, ek) = Frodo::from_seed(&s);
        zeroize::Zeroize::zeroize(&mut s[..]);
        let ek = ek.to_bytes().to_vec();
        let fp = fingerprint(&ek);
        FrodoKeys { dk, ek, fp }
    }

    /// The encoded public key (15,632 bytes).
    pub fn public(&self) -> &[u8] {
        &self.ek
    }

    /// `FP(public key)`.
    pub fn fingerprint(&self) -> [u8; 32] {
        self.fp
    }
}

/// A FrodoKEM public key, decoded.
#[derive(Clone)]
pub struct FrodoPublic {
    ek: FrodoEk,
    fp: [u8; 32],
}

impl FrodoPublic {
    /// Decode a 15,632-byte public key.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() != FRODO_EK_LEN {
            return Err(Error::Format);
        }
        let ek = FrodoEk::new_from_slice(bytes).map_err(|_| Error::Format)?;
        Ok(FrodoPublic {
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
    /// FrodoKEM's ciphertext (15,792 bytes).
    pub ct_f: Vec<u8>,
    /// The combined secret.
    pub secret: Key32,
}

/// Hands frodo-kem the bytes of one of our [`Rng`]s. A failure fills zeros
/// and is remembered, and the caller then throws the result away.
struct Adapter<'a> {
    rng: &'a mut dyn Rng,
    failed: bool,
}

impl TryRng for Adapter<'_> {
    type Error = Infallible;
    fn try_next_u32(&mut self) -> core::result::Result<u32, Infallible> {
        let mut b = [0u8; 4];
        self.try_fill_bytes(&mut b)?;
        Ok(u32::from_le_bytes(b))
    }
    fn try_next_u64(&mut self) -> core::result::Result<u64, Infallible> {
        let mut b = [0u8; 8];
        self.try_fill_bytes(&mut b)?;
        Ok(u64::from_le_bytes(b))
    }
    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> core::result::Result<(), Infallible> {
        if self.rng.fill(dst).is_err() {
            dst.fill(0);
            self.failed = true;
        }
        Ok(())
    }
}

impl TryCryptoRng for Adapter<'_> {}

fn combine(ss_x: &[u8; 32], ss_f: &[u8], ct_x: &[u8], ct_f: &[u8], ek_f: &[u8; 32]) -> Key32 {
    let mut info = Zeroizing::new(Vec::with_capacity(ss_f.len() + 96));
    info.extend_from_slice(ss_f);
    info.extend_from_slice(&fingerprint(ct_x));
    info.extend_from_slice(&fingerprint(ct_f));
    info.extend_from_slice(ek_f);
    kdf(labels::KEM_COMBINE, ss_x, &info)
}

/// Encapsulate to an X-Wing key and a FrodoKEM key at once.
pub fn encaps(
    ek_x: &x_wing::EncapsulationKey,
    ek_f: &FrodoPublic,
    rng: &mut dyn Rng,
) -> Result<Encapsulated> {
    let randomness = Zeroizing::new(rng::array::<{ x_wing::ENCAPSULATION_RANDOMNESS_SIZE }>(
        rng,
    )?);
    let (ct_x, ss_x) = ek_x.encapsulate_deterministic(&(*randomness).into());
    let ss_x = Zeroizing::new(<[u8; 32]>::from(ss_x));
    let mut a = Adapter { rng, failed: false };
    let (ct_f, ss_f) = ek_f.ek.encapsulate_with_rng(&mut a);
    if a.failed {
        return Err(Error::Rng);
    }
    let ss_f = Zeroizing::new(ss_f.to_vec());
    let secret = combine(&ss_x, &ss_f, &ct_x, &ct_f, &ek_f.fp);
    Ok(Encapsulated {
        ct_x: ct_x.to_vec(),
        ct_f: ct_f.to_vec(),
        secret,
    })
}

/// Decapsulate both ciphertexts and combine them. A tampered ciphertext
/// gives a wrong secret (implicit rejection), never an error; a wrong length
/// is a format error.
pub fn decaps(
    dk_x: &x_wing::DecapsulationKey,
    dk_f: &FrodoKeys,
    ct_x: &[u8],
    ct_f: &[u8],
) -> Result<Key32> {
    let cx = x_wing::Ciphertext::try_from(ct_x).map_err(|_| Error::Format)?;
    if ct_f.len() != FRODO_CT_LEN {
        return Err(Error::Format);
    }
    let cf = frodo_kem::Ciphertext::<Frodo>::try_from(ct_f).map_err(|_| Error::Format)?;
    let ss_x = Zeroizing::new(<[u8; 32]>::from(dk_x.decapsulate(&cx)));
    let ss_f = Zeroizing::new(dk_f.dk.decapsulate(&cf).to_vec());
    Ok(combine(&ss_x, &ss_f, ct_x, ct_f, &dk_f.fp))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::DetRng;
    use x_wing::Decapsulator;

    fn keys() -> (x_wing::DecapsulationKey, FrodoKeys) {
        let x = x_wing::DecapsulationKey::from([3u8; 32]);
        let f = FrodoKeys::from_seed(&xof88(labels::DEVICE_KEM_FRODO, &[4u8; 32]));
        (x, f)
    }

    #[test]
    fn sizes() {
        let (_, f) = keys();
        assert_eq!(f.public().len(), FRODO_EK_LEN);
        let (x, f) = keys();
        let p = FrodoPublic::decode(f.public()).unwrap();
        let e = encaps(x.encapsulation_key(), &p, &mut DetRng::new("sizes")).unwrap();
        assert_eq!(e.ct_x.len(), XWING_CT_LEN);
        assert_eq!(e.ct_f.len(), FRODO_CT_LEN);
    }

    #[test]
    fn round_trip_and_tampering() {
        let (x, f) = keys();
        let p = FrodoPublic::decode(f.public()).unwrap();
        let e = encaps(x.encapsulation_key(), &p, &mut DetRng::new("rt")).unwrap();
        let s = decaps(&x, &f, &e.ct_x, &e.ct_f).unwrap();
        assert_eq!(*s, *e.secret);
        // A flipped byte in either ciphertext gives another secret.
        let mut cx = e.ct_x.clone();
        cx[5] ^= 1;
        assert_ne!(*decaps(&x, &f, &cx, &e.ct_f).unwrap(), *e.secret);
        let mut cf = e.ct_f.clone();
        cf[100] ^= 1;
        assert_ne!(*decaps(&x, &f, &e.ct_x, &cf).unwrap(), *e.secret);
        // Another FrodoKEM key gives another secret.
        let g = FrodoKeys::from_seed(&xof88(labels::DEVICE_KEM_FRODO, &[5u8; 32]));
        assert_ne!(*decaps(&x, &g, &e.ct_x, &e.ct_f).unwrap(), *e.secret);
        // Wrong lengths are format errors.
        assert!(decaps(&x, &f, &e.ct_x[1..], &e.ct_f).is_err());
        assert!(decaps(&x, &f, &e.ct_x, &e.ct_f[1..]).is_err());
    }

    #[test]
    fn seeds_are_deterministic() {
        let a = FrodoKeys::from_seed(&xof88(labels::DEVICE_KEM_FRODO, &[9u8; 32]));
        let b = FrodoKeys::from_seed(&xof88(labels::DEVICE_KEM_FRODO, &[9u8; 32]));
        assert_eq!(a.public(), b.public());
        assert_eq!(
            *xof88("l", &[1; 32]).first_chunk::<32>().unwrap(),
            *kdf("l", &[1; 32], &[])
        );
    }

    #[test]
    fn checked_decode() {
        let (_, f) = keys();
        assert!(FrodoPublic::decode_checked(f.public(), &f.fingerprint()).is_ok());
        assert!(FrodoPublic::decode_checked(f.public(), &[0; 32]).is_err());
        assert!(FrodoPublic::decode(&f.public()[1..]).is_err());
    }

    /// Each input of the combiner changes the secret: a KEM whose shared
    /// secret were left out would add nothing (formats.md §7.6).
    #[test]
    fn combine_binds_every_input() {
        let (ss_x, ss_f, ct_x, ct_f, ek_f) = ([1; 32], [2; 24], [3; 8], [4; 8], [5; 32]);
        let base = *combine(&ss_x, &ss_f, &ct_x, &ct_f, &ek_f);
        for other in [
            combine(&[9; 32], &ss_f, &ct_x, &ct_f, &ek_f),
            combine(&ss_x, &[9; 24], &ct_x, &ct_f, &ek_f),
            combine(&ss_x, &ss_f, &[9; 8], &ct_f, &ek_f),
            combine(&ss_x, &ss_f, &ct_x, &[9; 8], &ek_f),
            combine(&ss_x, &ss_f, &ct_x, &ct_f, &[9; 32]),
        ] {
            assert_ne!(*other, base);
        }
    }
}
