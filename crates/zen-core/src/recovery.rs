//! Account recovery keys: sign-in method 8 (spec/formats.md §7.7,
//! spec/auth.md §16).
//!
//! ```text
//! device secret   = KDF("zen/v1/recovery-device", R, "")
//! seal key        = KDF("zen/v1/recovery-seal",   R, "")
//! sealed identity = nonce[24] ‖ XChaCha20-Poly1305(seal key, seed[32])     72 B
//!   AAD = "zen/v1/aad/recovery-identity" ‖ 0x00 ‖ user_fp ‖ device_fp
//! check = BLAKE3.derive_key("zen/v1/recovery-code", R)[0..3]
//! code  = Crockford base32 of R ‖ check, 14 groups of 4 joined by "-"
//! ```

use crate::kdf::{Key32, kdf};
use crate::labels;
use crate::pwkey::session_message;
use crate::rng::{self, Rng};
use crate::sig::{DeviceSecret, SigningIdentity};
use crate::{Error, Result};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use std::sync::OnceLock;
use zeroize::Zeroizing;

/// The length of a sealed identity.
pub const SEALED_LEN: usize = 72;
/// The characters of a code, without its dashes.
pub const CODE_CHARS: usize = 56;
const CHECK_LEN: usize = 3;
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// An account recovery key R and what it derives. Secret.
pub struct RecoveryKey {
    r: Key32,
    device: DeviceSecret,
    seal: Key32,
    device_fp: OnceLock<[u8; 32]>,
}

impl RecoveryKey {
    /// A fresh key.
    pub fn generate(rng: &mut dyn Rng) -> Result<Self> {
        Ok(Self::from_bytes(&Zeroizing::new(rng::array::<32>(rng)?)))
    }

    /// The key of 32 bytes R.
    pub fn from_bytes(r: &[u8; 32]) -> Self {
        RecoveryKey {
            r: Zeroizing::new(*r),
            device: DeviceSecret::from_seed(&kdf(labels::RECOVERY_DEVICE, r, &[])),
            seal: kdf(labels::RECOVERY_SEAL, r, &[]),
            device_fp: OnceLock::new(),
        }
    }

    /// Read a code: dashes and whitespace are dropped, letters upper-cased,
    /// `I` and `L` read as `1` and `O` as `0`. Any other character, a length
    /// other than 56, or a check that doesn't match is [`Error::Format`].
    pub fn from_code(code: &str) -> Result<Self> {
        let mut bits: u32 = 0;
        let mut n = 0u32;
        let mut out = Zeroizing::new(Vec::with_capacity(32 + CHECK_LEN));
        let mut chars = 0usize;
        for c in code.chars() {
            if c == '-' || c.is_whitespace() {
                continue;
            }
            let v = match c.to_ascii_uppercase() {
                'I' | 'L' => 1,
                'O' => 0,
                u => ALPHABET
                    .iter()
                    .position(|&a| a as char == u)
                    .ok_or(Error::Format)? as u32,
            };
            chars += 1;
            if chars > CODE_CHARS {
                return Err(Error::Format);
            }
            bits = (bits << 5) | v;
            n += 5;
            if n >= 8 {
                n -= 8;
                out.push((bits >> n) as u8);
                bits &= (1 << n) - 1;
            }
        }
        if chars != CODE_CHARS {
            return Err(Error::Format);
        }
        let r: [u8; 32] = out[..32].try_into().expect("35 bytes");
        let r = Zeroizing::new(r);
        if check(&r) != out[32..] {
            return Err(Error::Format);
        }
        Ok(Self::from_bytes(&r))
    }

    /// The code: 56 characters in 14 groups of 4, joined by `-`.
    pub fn code(&self) -> String {
        let mut data = Zeroizing::new(self.r.to_vec());
        data.extend_from_slice(&check(&self.r));
        let mut s = String::with_capacity(CODE_CHARS + 13);
        let (mut bits, mut n, mut chars) = (0u32, 0u32, 0usize);
        for &b in data.iter() {
            bits = (bits << 8) | u32::from(b);
            n += 8;
            while n >= 5 {
                n -= 5;
                if chars > 0 && chars % 4 == 0 {
                    s.push('-');
                }
                s.push(ALPHABET[((bits >> n) & 31) as usize] as char);
                bits &= (1 << n) - 1;
                chars += 1;
            }
        }
        debug_assert_eq!((chars, n), (CODE_CHARS, 0));
        s
    }

    /// The recovery device.
    pub fn device(&self) -> &DeviceSecret {
        &self.device
    }

    /// A new handle on the recovery device, for a caller that keeps it
    /// apart from the key (a session's unlock material).
    pub fn new_device(&self) -> DeviceSecret {
        DeviceSecret::from_seed(&kdf(labels::RECOVERY_DEVICE, &self.r, &[]))
    }

    /// The recovery device's fingerprint: the credential id.
    pub fn device_fp(&self) -> [u8; 32] {
        *self
            .device_fp
            .get_or_init(|| self.device.public().fingerprint())
    }

    /// Seal a member's identity seed for the member `user` (a user identity;
    /// a device's signing identity is [`Error::Param`]).
    pub fn seal_identity(
        &self,
        user: &SigningIdentity,
        rng: &mut dyn Rng,
    ) -> Result<[u8; SEALED_LEN]> {
        let seed = user.user_seed().ok_or(Error::Param)?;
        let nonce: [u8; 24] = rng::array(rng)?;
        let aad = self.aad(&user.public().fingerprint());
        let ct = XChaCha20Poly1305::new(&Key::from(*self.seal))
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: seed,
                    aad: &aad,
                },
            )
            .map_err(|_| Error::Param)?;
        let mut out = [0u8; SEALED_LEN];
        out[..24].copy_from_slice(&nonce);
        out[24..].copy_from_slice(&ct);
        Ok(out)
    }

    /// Open a sealed identity of the member `user_fp`, and check that the
    /// seed derives that member's identity ([`Error::Decrypt`] otherwise).
    pub fn open_identity(&self, sealed: &[u8], user_fp: &[u8; 32]) -> Result<SigningIdentity> {
        if sealed.len() != SEALED_LEN {
            return Err(Error::Format);
        }
        let nonce: [u8; 24] = sealed[..24].try_into().expect("72 bytes");
        let seed = Zeroizing::new(
            XChaCha20Poly1305::new(&Key::from(*self.seal))
                .decrypt(
                    &XNonce::from(nonce),
                    Payload {
                        msg: &sealed[24..],
                        aad: &self.aad(user_fp),
                    },
                )
                .map_err(|_| Error::Decrypt)?,
        );
        let seed: &[u8; 32] = seed[..].try_into().map_err(|_| Error::Decrypt)?;
        let id = SigningIdentity::from_seed(seed);
        if id.public().fingerprint() != *user_fp {
            return Err(Error::Decrypt);
        }
        Ok(id)
    }

    /// The sign-in signature over `challenge` and `origin`, purpose
    /// `zen/v1/sig/recovery-session` (formats.md §10).
    pub fn sign_session(&self, challenge: &[u8], origin: &str) -> Result<Vec<u8>> {
        self.device.signing().sign(
            labels::SIG_RECOVERY_SESSION,
            &session_message(challenge, origin),
        )
    }

    fn aad(&self, user_fp: &[u8; 32]) -> Vec<u8> {
        let mut aad = Vec::with_capacity(labels::AAD_RECOVERY_IDENTITY.len() + 65);
        aad.extend_from_slice(labels::AAD_RECOVERY_IDENTITY.as_bytes());
        aad.push(0);
        aad.extend_from_slice(user_fp);
        aad.extend_from_slice(&self.device_fp());
        aad
    }
}

fn check(r: &[u8; 32]) -> [u8; CHECK_LEN] {
    blake3::derive_key(labels::RECOVERY_CODE, r)[..CHECK_LEN]
        .try_into()
        .expect("3 <= 32")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rng::DetRng;

    #[test]
    fn code_round_trips_and_reads_leniently() {
        let k = RecoveryKey::generate(&mut DetRng::new("rk")).unwrap();
        let code = k.code();
        assert_eq!(code.len(), CODE_CHARS + 13);
        assert_eq!(code.split('-').count(), 14);
        assert!(code.split('-').all(|g| g.len() == 4));
        let back = RecoveryKey::from_code(&code).unwrap();
        assert_eq!(*back.r, *k.r);
        // Lower case, spaces for dashes, and the look-alikes.
        let loose = code.to_lowercase().replace('-', " ");
        assert_eq!(*RecoveryKey::from_code(&loose).unwrap().r, *k.r);
        let alike: String = code
            .chars()
            .map(|c| match c {
                '1' => 'l',
                '0' => 'O',
                c => c,
            })
            .collect();
        assert_eq!(*RecoveryKey::from_code(&alike).unwrap().r, *k.r);
    }

    #[test]
    fn every_single_substitution_is_refused() {
        let k = RecoveryKey::generate(&mut DetRng::new("rk")).unwrap();
        let code: Vec<char> = k.code().chars().collect();
        for i in 0..code.len() {
            if code[i] == '-' {
                continue;
            }
            for &a in ALPHABET {
                if a as char == code[i] {
                    continue;
                }
                let mut c = code.clone();
                c[i] = a as char;
                let s: String = c.into_iter().collect();
                assert_eq!(RecoveryKey::from_code(&s).err(), Some(Error::Format), "{s}");
            }
        }
    }

    #[test]
    fn bad_codes_are_refused() {
        let code = RecoveryKey::generate(&mut DetRng::new("rk"))
            .unwrap()
            .code();
        for bad in [
            &code[..code.len() - 1],
            &format!("{code}0"),
            &code.replacen(|c: char| c.is_ascii_alphanumeric(), "U", 1),
            "",
        ] {
            assert_eq!(
                RecoveryKey::from_code(bad).err(),
                Some(Error::Format),
                "{bad}"
            );
        }
    }

    #[test]
    fn sealed_identity_opens_only_for_its_member_and_key() {
        let mut rng = DetRng::new("seal");
        let k = RecoveryKey::generate(&mut rng).unwrap();
        let (alice, _) = SigningIdentity::generate(&mut rng).unwrap();
        let (bob, _) = SigningIdentity::generate(&mut rng).unwrap();
        let afp = alice.public().fingerprint();
        let sealed = k.seal_identity(&alice, &mut rng).unwrap();
        let back = k.open_identity(&sealed, &afp).unwrap();
        assert_eq!(back.public(), alice.public());
        // Another member's fingerprint, another key, a changed byte.
        let bfp = bob.public().fingerprint();
        assert_eq!(k.open_identity(&sealed, &bfp).err(), Some(Error::Decrypt));
        let other = RecoveryKey::generate(&mut rng).unwrap();
        assert_eq!(
            other.open_identity(&sealed, &afp).err(),
            Some(Error::Decrypt)
        );
        for i in 0..SEALED_LEN {
            let mut t = sealed;
            t[i] ^= 1;
            assert_eq!(k.open_identity(&t, &afp).err(), Some(Error::Decrypt));
        }
        assert_eq!(
            k.open_identity(&sealed[1..], &afp).err(),
            Some(Error::Format)
        );
        // Bob's seed sealed under Alice's fingerprint opens, but isn't hers.
        let mut forged = [0u8; SEALED_LEN];
        let nonce = [9u8; 24];
        let aad = k.aad(&afp);
        let ct = XChaCha20Poly1305::new(&Key::from(*k.seal))
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: bob.user_seed().unwrap(),
                    aad: &aad,
                },
            )
            .unwrap();
        forged[..24].copy_from_slice(&nonce);
        forged[24..].copy_from_slice(&ct);
        assert_eq!(k.open_identity(&forged, &afp).err(), Some(Error::Decrypt));
        // A device's signing identity has no seed to seal.
        assert_eq!(
            k.seal_identity(k.device().signing(), &mut rng).err(),
            Some(Error::Param)
        );
    }

    #[test]
    fn session_signature_has_its_own_purpose() {
        let k = RecoveryKey::generate(&mut DetRng::new("rk")).unwrap();
        let sig = k.sign_session(b"c", "https://x").unwrap();
        let public = k.device().public();
        let msg = session_message(b"c", "https://x");
        public
            .signing()
            .verify(labels::SIG_RECOVERY_SESSION, &msg, &sig)
            .unwrap();
        assert!(
            public
                .signing()
                .verify(labels::SIG_SESSION, &msg, &sig)
                .is_err()
        );
        assert!(
            public
                .signing()
                .verify(labels::SIG_PASSWORD_SESSION, &msg, &sig)
                .is_err()
        );
    }
}
