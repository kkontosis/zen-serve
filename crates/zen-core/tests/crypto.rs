//! Behavioural tests: round trips, tamper detection, key separation.

use zen_core::Error;
use zen_core::keys::FsKeys;
use zen_core::keyslot::{self, Argon2Params, Unlock};
use zen_core::rng::{DetRng, OsRng};
use zen_core::seal::{self, EventBody};
use zen_core::sig::{self, DeviceSecret, SigningIdentity};
use zen_core::token::{TopicKeys, kv_key};
use zen_core::{labels, vectors};

fn fs() -> FsKeys {
    vectors::fixture_fs()
}

#[test]
fn value_round_trip_with_os_rng() {
    let fs = FsKeys::generate(3, &mut OsRng).unwrap();
    let key = kv_key(&fs, &["ns", "t", "pk"]);
    let sealed = seal::seal_value(&fs, &key, b"row", &mut OsRng).unwrap();
    assert_eq!(seal::open_value(&fs, &key, &sealed).unwrap(), b"row");
    // Fresh nonce every time: identical plaintext gives unrelated ciphertext.
    assert_ne!(
        sealed,
        seal::seal_value(&fs, &key, b"row", &mut OsRng).unwrap()
    );
}

#[test]
fn fs_id_zero_is_reserved() {
    assert_eq!(FsKeys::generate(0, &mut OsRng).err(), Some(Error::Param));
}

#[test]
fn value_tampering_is_detected() {
    let fs = fs();
    let key = kv_key(&fs, &["a", "b"]);
    let sealed = seal::seal_value(&fs, &key, b"secret", &mut DetRng::new("t")).unwrap();
    // Any flipped byte (header, nonce, ciphertext, tag) is rejected.
    for i in 0..sealed.len() {
        let mut bad = sealed.clone();
        bad[i] ^= 0x01;
        assert!(
            seal::open_value(&fs, &key, &bad).is_err(),
            "flip at {i} accepted"
        );
    }
    // Truncation.
    assert!(seal::open_value(&fs, &key, &sealed[..sealed.len() - 1]).is_err());
}

#[test]
fn value_is_bound_to_key_and_fs() {
    let fs = fs();
    let key = kv_key(&fs, &["a", "b"]);
    let sealed = seal::seal_value(&fs, &key, b"secret", &mut DetRng::new("t")).unwrap();
    // Swapped to another key.
    let other = kv_key(&fs, &["a", "c"]);
    assert_eq!(
        seal::open_value(&fs, &other, &sealed).err(),
        Some(Error::Decrypt)
    );
    // Moved to another fs with the same raw keys but a different fs_id.
    let b = fs.to_bundle();
    let moved = FsKeys::from_parts(
        8,
        0,
        b[8..40].try_into().unwrap(),
        b[40..72].try_into().unwrap(),
    );
    assert_eq!(
        seal::open_value(&moved, &key, &sealed).err(),
        Some(Error::Decrypt)
    );
    // A different fs entirely.
    let unrelated = FsKeys::generate(7, &mut DetRng::new("other")).unwrap();
    assert_eq!(
        seal::open_value(&unrelated, &key, &sealed).err(),
        Some(Error::Decrypt)
    );
}

#[test]
fn event_is_bound_to_topic_and_key_token() {
    let fs = fs();
    let topic = TopicKeys::new(&fs, &["chat", "a"]);
    let tok = topic.event_key_token(b"k1");
    let body = EventBody {
        sender: [1; 32],
        hlc: 9,
        causation: vec![],
        chain: None,
        payload: b"hi".to_vec(),
    };
    let sealed = seal::seal_event(&fs, &topic, Some(&tok), &body, &mut DetRng::new("e")).unwrap();
    assert_eq!(
        seal::open_event(&fs, &topic, Some(&tok), &sealed).unwrap(),
        body
    );
    // Wrong key token, missing key token, wrong topic.
    let other_tok = topic.event_key_token(b"k2");
    assert!(seal::open_event(&fs, &topic, Some(&other_tok), &sealed).is_err());
    assert!(seal::open_event(&fs, &topic, None, &sealed).is_err());
    let other_topic = TopicKeys::new(&fs, &["chat", "b"]);
    assert!(seal::open_event(&fs, &other_topic, Some(&tok), &sealed).is_err());
    // A value cannot be opened as an event or vice versa (kind byte is authenticated).
    assert_eq!(
        seal::open_value(&fs, topic.id(), &sealed).err(),
        Some(Error::Format)
    );
}

#[test]
fn event_key_tokens_are_per_topic() {
    let fs = fs();
    let a = TopicKeys::new(&fs, &["orders"]);
    let b = TopicKeys::new(&fs, &["invoices"]);
    assert_ne!(a.event_key_token(b"cust-42"), b.event_key_token(b"cust-42"));
}

#[test]
fn token_prefix_property() {
    let fs = fs();
    let parent = kv_key(&fs, &["app", "users"]);
    let child = kv_key(&fs, &["app", "users", "42"]);
    assert_eq!(parent.len(), 32);
    assert_eq!(child.len(), 48);
    assert!(child.starts_with(&parent));
    let t_parent = TopicKeys::new(&fs, &["chat"]);
    let t_child = TopicKeys::new(&fs, &["chat", "alice-bob"]);
    assert!(t_child.id().starts_with(t_parent.id()));
    // Delegation: a holder of the parent derives the same child.
    assert_eq!(t_parent.child(b"alice-bob").id(), t_child.id());
    // Element encoding is length-prefixed, so ("ab","c") != ("a","bc").
    assert_ne!(kv_key(&fs, &["ab", "c"]), kv_key(&fs, &["a", "bc"]));
    // KV and topic namespaces are separate.
    assert_ne!(kv_key(&fs, &["chat"]), t_parent.id());
}

#[test]
fn rotation_keeps_names_and_changes_data_keys() {
    let fs = fs();
    let (next, record) = fs.rotate(&mut DetRng::new("r")).unwrap();
    assert_eq!(next.epoch, 1);
    // G2: tokens and topic ids are stable across epochs.
    assert_eq!(kv_key(&fs, &["x"]), kv_key(&next, &["x"]));
    assert_eq!(
        TopicKeys::new(&fs, &["t"]).id(),
        TopicKeys::new(&next, &["t"]).id()
    );
    // Data keys change.
    assert_ne!(*fs.kv_data_key(), *next.kv_data_key());
    // Old values are readable via the backward chain, and record their epoch.
    let key = kv_key(&fs, &["x"]);
    let old = seal::seal_value(&fs, &key, b"v0", &mut DetRng::new("v")).unwrap();
    assert_eq!(seal::peek(&old).unwrap().1, 0);
    assert!(seal::open_value(&next, &key, &old).is_err());
    let prev = next.previous(&record).unwrap();
    assert_eq!(seal::open_value(&prev, &key, &old).unwrap(), b"v0");
    // A chain record from another rotation does not open.
    let (_, other_record) = fs.rotate(&mut DetRng::new("r2")).unwrap();
    assert!(next.previous(&other_record).is_err());
}

#[test]
fn keyslots_reject_wrong_secrets() {
    let fs = fs();
    let params = vectors::FIXTURE_ARGON2;
    let slot = keyslot::create_passphrase(&fs, b"right", params, &mut DetRng::new("p")).unwrap();
    assert_eq!(
        keyslot::open(&slot, Unlock::Passphrase(b"wrong")).err(),
        Some(Error::Decrypt)
    );
    assert_eq!(
        *keyslot::open(&slot, Unlock::Passphrase(b"right"))
            .unwrap()
            .to_bundle(),
        *fs.to_bundle()
    );
    // Tampering with the stored salt or (bounded) params breaks the AAD/KEK.
    let mut bad = slot.clone();
    bad[40] ^= 1; // inside the salt
    assert_eq!(
        keyslot::open(&bad, Unlock::Passphrase(b"right")).err(),
        Some(Error::Decrypt)
    );
    let mut bad = slot.clone();
    bad[27] = 2; // t_cost 1 -> 2: within limits, still rejected
    assert_eq!(
        keyslot::open(&bad, Unlock::Passphrase(b"right")).err(),
        Some(Error::Decrypt)
    );
    // A server inflating the cost beyond the ceiling is refused before any work.
    let mut bad = slot.clone();
    bad[25] ^= 1; // t_cost 1 -> 65537
    assert_eq!(
        keyslot::open(&bad, Unlock::Passphrase(b"right")).err(),
        Some(Error::Param)
    );
    let mut bad = slot.clone();
    bad[20] = 0xff; // m_cost far above 4 GiB
    assert_eq!(
        keyslot::open(&bad, Unlock::Passphrase(b"right")).err(),
        Some(Error::Param)
    );
    // Wrong unlock method for the slot type.
    assert_eq!(
        keyslot::open(&slot, Unlock::Recovery(&[0; 32])).err(),
        Some(Error::Param)
    );

    let (rslot, rkey) = keyslot::create_recovery(&fs, &mut DetRng::new("r")).unwrap();
    let mut wrong = *rkey;
    wrong[0] ^= 1;
    assert_eq!(
        keyslot::open(&rslot, Unlock::Recovery(&wrong)).err(),
        Some(Error::Decrypt)
    );

    let dev = vectors::fixture_device();
    let other = DeviceSecret::generate(&mut DetRng::new("other-device"))
        .unwrap()
        .0;
    let frodo = zen_core::kem::FrodoPublic::decode(dev.frodo_public()).unwrap();
    let dslot = keyslot::create_device(&fs, &dev.public(), &frodo, &mut DetRng::new("d")).unwrap();
    assert_eq!(
        dslot.len(),
        keyslot::DEVICE_SLOT_LEN + keyslot::DEVICE_EXTRA_LEN
    );
    assert_eq!(
        keyslot::open(&dslot, Unlock::Device(&other)).err(),
        Some(Error::Decrypt)
    );
    assert!(keyslot::open(&dslot, Unlock::Device(&dev)).is_ok());
    // Another device's FrodoKEM key isn't the one the certificate names.
    let wrong_frodo = zen_core::kem::FrodoPublic::decode(other.frodo_public()).unwrap();
    assert_eq!(
        keyslot::create_device(&fs, &dev.public(), &wrong_frodo, &mut DetRng::new("d")).err(),
        Some(Error::Param)
    );
    // Without its extra, the slot doesn't open; with a tampered one, or
    // another slot's, it doesn't either.
    let compact = keyslot::compact(&dslot).to_vec();
    assert_eq!(compact.len(), keyslot::DEVICE_SLOT_LEN);
    assert_eq!(
        keyslot::open(&compact, Unlock::Device(&dev)).err(),
        Some(Error::Param)
    );
    // An extra that isn't the slot's (its fp differs) is refused before
    // any decapsulation, as a missing one is.
    let mut bad = dslot.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert_eq!(
        keyslot::open(&bad, Unlock::Device(&dev)).err(),
        Some(Error::Param)
    );
    let dslot2 =
        keyslot::create_device(&fs, &dev.public(), &frodo, &mut DetRng::new("d2")).unwrap();
    let extra2 = keyslot::device_extra(&dslot2).unwrap().unwrap();
    let mut swapped = compact.clone();
    swapped.extend_from_slice(extra2);
    assert_eq!(
        keyslot::open(&swapped, Unlock::Device(&dev)).err(),
        Some(Error::Param)
    );
    assert!(keyslot::join_extra(&compact, extra2).is_err());
    let extra = keyslot::device_extra(&dslot).unwrap().unwrap();
    assert_eq!(keyslot::join_extra(&compact, extra).unwrap(), dslot);
    assert_eq!(
        keyslot::device_extra_fp(&compact).unwrap(),
        zen_core::kdf::fingerprint(extra)
    );
    // The header encodes the slot alone, and takes its extra back.
    let mut hdr = zen_core::header::FsHeader::new(&fs).unwrap();
    hdr.add_slot(dslot.clone()).unwrap();
    assert_eq!(hdr.extras(), vec![extra.to_vec()]);
    let bytes = hdr.encode().unwrap();
    let mut back = zen_core::header::FsHeader::decode(&bytes).unwrap();
    assert_eq!(back.slots, vec![compact.clone()]);
    assert!(back.extras().is_empty());
    assert_eq!(back.attach_extras(&[extra2.to_vec(), extra.to_vec()]), 1);
    assert_eq!(back.slots, vec![dslot.clone()]);
    assert_eq!(
        zen_core::header::device_slots(&bytes).unwrap(),
        vec![(
            dev.public().fingerprint(),
            keyslot::device_extra_fp(&compact).unwrap()
        )]
    );

    // The store id of a passkey (auth.md §4.1).
    assert_eq!(
        keyslot::passkey_credential_id(b"raw id"),
        *blake3::derive_key("zen/v1/passkey-id", b"raw id").as_ref()
    );

    // WebAuthn PRF: the output for the slot's salt opens it; another
    // output, an altered credential id or salt, or another method doesn't.
    let (cred, salt, out) = vectors::fixture_prf();
    let pslot =
        keyslot::create_webauthn_prf(&fs, &cred, &salt, &out, &mut DetRng::new("w")).unwrap();
    assert_eq!(keyslot::webauthn_prf_params(&pslot).unwrap(), (cred, salt));
    assert!(keyslot::open(&pslot, Unlock::WebAuthnPrf(&out)).is_ok());
    let mut wrong = out;
    wrong[31] ^= 1;
    assert_eq!(
        keyslot::open(&pslot, Unlock::WebAuthnPrf(&wrong)).err(),
        Some(Error::Decrypt)
    );
    for i in [20, 52] {
        let mut bad = pslot.clone();
        bad[i] ^= 1; // the credential id, the salt
        assert_eq!(
            keyslot::open(&bad, Unlock::WebAuthnPrf(&out)).err(),
            Some(Error::Decrypt)
        );
    }
    assert_eq!(
        keyslot::open(&pslot, Unlock::Recovery(&out)).err(),
        Some(Error::Param)
    );
    assert_eq!(
        keyslot::open(&rslot, Unlock::WebAuthnPrf(&out)).err(),
        Some(Error::Param)
    );
    assert_eq!(
        keyslot::webauthn_prf_params(&rslot).err(),
        Some(Error::Param)
    );
    assert!(keyslot::open(&pslot[..pslot.len() - 1], Unlock::WebAuthnPrf(&out)).is_err());

    // OPAQUE export key: the key opens it; another key, an altered
    // credential id, or another method doesn't.
    let (ocred, key) = vectors::fixture_opaque_export();
    let oslot = keyslot::create_opaque_export(&fs, &ocred, &key, &mut DetRng::new("o")).unwrap();
    assert_eq!(keyslot::opaque_export_credential(&oslot).unwrap(), ocred);
    assert!(keyslot::open(&oslot, Unlock::OpaqueExport(&key)).is_ok());
    let mut wrong = key;
    wrong[63] ^= 1;
    assert_eq!(
        keyslot::open(&oslot, Unlock::OpaqueExport(&wrong)).err(),
        Some(Error::Decrypt)
    );
    let mut bad = oslot.clone();
    bad[20] ^= 1; // the credential id
    assert_eq!(
        keyslot::open(&bad, Unlock::OpaqueExport(&key)).err(),
        Some(Error::Decrypt)
    );
    assert_eq!(
        keyslot::open(&oslot, Unlock::WebAuthnPrf(&out)).err(),
        Some(Error::Param)
    );
    assert_eq!(
        keyslot::open(&pslot, Unlock::OpaqueExport(&key)).err(),
        Some(Error::Param)
    );
    assert_eq!(
        keyslot::opaque_export_credential(&pslot).err(),
        Some(Error::Param)
    );
    assert!(keyslot::open(&oslot[..oslot.len() - 1], Unlock::OpaqueExport(&key)).is_err());
}

#[test]
fn argon2_floor_enforced_on_create() {
    let weak = Argon2Params {
        m_cost_kib: 1024,
        t_cost: 1,
        p_cost: 1,
    };
    assert_eq!(
        keyslot::create_passphrase(&fs(), b"pw", weak, &mut OsRng).err(),
        Some(Error::Param)
    );
}

#[test]
fn hybrid_signature_requires_both_halves() {
    let (user, _) = SigningIdentity::generate(&mut DetRng::new("u")).unwrap();
    let public = user.public();
    let sig = user.sign(labels::SIG_COMMIT, b"m").unwrap();
    assert_eq!(sig.len(), sig::SIGNATURE_LEN);
    public.verify(labels::SIG_COMMIT, b"m", &sig).unwrap();
    // Corrupt the Ed25519 half, then the ML-DSA half.
    for idx in [2 + 10, 2 + sig::ED25519_SIG_LEN + 100] {
        let mut bad = sig.clone();
        bad[idx] ^= 1;
        assert_eq!(
            public.verify(labels::SIG_COMMIT, b"m", &bad).err(),
            Some(Error::Signature)
        );
    }
    // Wrong message, wrong purpose, unknown purpose.
    assert!(public.verify(labels::SIG_COMMIT, b"n", &sig).is_err());
    assert!(public.verify(labels::SIG_ACL, b"m", &sig).is_err());
    assert_eq!(
        user.sign("zen/v1/sig/nonsense", b"m").err(),
        Some(Error::Param)
    );
    // Another identity's key.
    let (other, _) = SigningIdentity::generate(&mut DetRng::new("o")).unwrap();
    assert!(
        other
            .public()
            .verify(labels::SIG_COMMIT, b"m", &sig)
            .is_err()
    );
}

#[test]
fn trust_root_signature_needs_three_halves() {
    let (user, _) = SigningIdentity::generate(&mut DetRng::new("u")).unwrap();
    let public = user.public();
    for purpose in labels::TRUST_ROOTS {
        let sig = user.sign(purpose, b"m").unwrap();
        assert_eq!(sig.len(), sig::TRUST_ROOT_SIGNATURE_LEN);
        assert_eq!(sig.len(), 11_231);
        public.verify(purpose, b"m", &sig).unwrap();
        // Each half broken in turn: Ed25519, ML-DSA, SLH-DSA (its randomizer,
        // then deep in its hypertree signature).
        for idx in [
            2 + 10,
            2 + sig::ED25519_SIG_LEN + 100,
            sig::SIGNATURE_LEN + 3,
            sig.len() - 5,
        ] {
            let mut bad = sig.clone();
            bad[idx] ^= 1;
            assert_eq!(
                public.verify(purpose, b"m", &bad).err(),
                Some(Error::Signature),
                "{purpose} byte {idx}"
            );
        }
        // The SLH half missing (a two-half signature), or cut short.
        assert_eq!(
            public
                .verify(purpose, b"m", &sig[..sig::SIGNATURE_LEN])
                .err(),
            Some(Error::Signature)
        );
        assert!(public.verify(purpose, b"m", &sig[..sig.len() - 1]).is_err());
        // Another message.
        assert!(public.verify(purpose, b"n", &sig).is_err());
    }
    // A two-half signature of a trust root's message, made as for any other
    // purpose, is refused; and a three-half one for another purpose too.
    let acl = user.sign(labels::SIG_ACL, b"m").unwrap();
    let commit = user.sign(labels::SIG_COMMIT, b"m").unwrap();
    let mut three = commit.clone();
    three.extend_from_slice(&acl[sig::SIGNATURE_LEN..]);
    assert_eq!(
        public.verify(labels::SIG_COMMIT, b"m", &three).err(),
        Some(Error::Signature)
    );
    assert_eq!(commit.len(), sig::SIGNATURE_LEN);
    // The signer of a trust root must be a user identity.
    let dev = vectors::fixture_device();
    assert!(!dev.signing().is_user());
    assert_eq!(
        dev.signing().sign(labels::SIG_ACL, b"m").err(),
        Some(Error::Param)
    );
    dev.signing()
        .public()
        .verify(
            labels::SIG_COMMIT,
            b"m",
            &dev.signing().sign(labels::SIG_COMMIT, b"m").unwrap(),
        )
        .unwrap();
    // A device-form identity never verifies a trust root, even with the
    // user's first two halves (same seed: same Ed25519 and ML-DSA keys).
    let seed = [7u8; 32];
    let as_user = SigningIdentity::from_seed(&seed);
    let as_device = SigningIdentity::device_from_seed(&seed);
    let sig = as_user.sign(labels::SIG_ACL, b"m").unwrap();
    assert_eq!(
        as_device.public().verify(labels::SIG_ACL, b"m", &sig).err(),
        Some(Error::Signature)
    );
    as_user
        .public()
        .verify(labels::SIG_ACL, b"m", &sig)
        .unwrap();
}

#[test]
fn user_and_device_identities_encode_apart() {
    let (user, _) = SigningIdentity::generate(&mut DetRng::new("u")).unwrap();
    let t = std::time::Instant::now();
    let public = user.public();
    let first = t.elapsed();
    let t = std::time::Instant::now();
    assert_eq!(user.public(), public);
    let second = t.elapsed();
    // The SLH-DSA key's tree is built once per identity.
    assert!(second * 20 < first, "{first:?} then {second:?}");
    let u = public.encode();
    assert_eq!(u.len(), sig::USER_IDENTITY_LEN);
    assert_eq!(u.len(), 2018);
    assert!(public.is_user());
    assert_eq!(sig::PublicIdentity::decode(&u).unwrap(), public);
    assert_eq!(sig::PublicIdentity::decode_user(&u).unwrap(), public);
    let dev = vectors::fixture_device().signing().public();
    let d = dev.encode();
    assert_eq!(d.len(), sig::PUBLIC_IDENTITY_LEN);
    assert_eq!(d.len(), 1986);
    assert!(!dev.is_user());
    assert_eq!(sig::PublicIdentity::decode(&d).unwrap(), dev);
    assert_eq!(
        sig::PublicIdentity::decode_user(&d).err(),
        Some(Error::Format)
    );
    for n in [d.len() - 1, d.len() + 1, u.len() - 1, u.len() + 1] {
        let mut b = u.clone();
        b.resize(n, 0);
        assert!(sig::PublicIdentity::decode(&b).is_err(), "{n}");
    }
    // A device certificate needs a user identity on both sides.
    let devsec = vectors::fixture_device();
    let other = sig::DeviceSecret::from_seed(&[3; 32]);
    assert_eq!(
        sig::issue_device_cert(other.signing(), &devsec.public(), 5).err(),
        Some(Error::Param)
    );
    let cert = sig::issue_device_cert(&user, &devsec.public(), 5).unwrap();
    let seed_dev = SigningIdentity::device_from_seed(&[9; 32]);
    assert!(sig::verify_device_cert(&seed_dev.public(), &cert).is_err());
}

#[test]
fn public_keys_round_trip() {
    let dev = vectors::fixture_device();
    let p = dev.public();
    assert_eq!(sig::DevicePublic::decode(&p.encode()).unwrap(), p);
    assert_eq!(p.encode().len(), sig::DEVICE_PUBLIC_LEN);
    let ident = dev.signing().public();
    assert_eq!(sig::PublicIdentity::decode(&ident.encode()).unwrap(), ident);
}

#[test]
fn device_cert_binds_user_and_device() {
    let (user, _) = SigningIdentity::generate(&mut DetRng::new("u")).unwrap();
    let dev = vectors::fixture_device();
    let cert = sig::issue_device_cert(&user, &dev.public(), 5).unwrap();
    let (d, t) = sig::verify_device_cert(&user.public(), &cert).unwrap();
    assert_eq!((d, t), (dev.public(), 5));
    let (mallory, _) = SigningIdentity::generate(&mut DetRng::new("m")).unwrap();
    assert!(sig::verify_device_cert(&mallory.public(), &cert).is_err());
    let mut bad = cert.clone();
    bad[40] ^= 1; // inside the device public key
    assert!(sig::verify_device_cert(&user.public(), &bad).is_err());
}

#[test]
fn password_key_round_trip_and_separation() {
    use zen_core::pwkey::{self, PasswordKey};
    let p = vectors::FIXTURE_ARGON2;
    let (key, salt) = PasswordKey::create(b"hunter2 hunter2", p, &mut OsRng).unwrap();
    let again = PasswordKey::derive(b"hunter2 hunter2", &salt, p).unwrap();
    assert_eq!(key.public(), again.public());
    let sig = again.sign_session(&[7; 32], "https://a.example").unwrap();
    pwkey::verify_session(&key.public(), &[7; 32], "https://a.example", &sig).unwrap();
    // Bound to the challenge and the origin.
    assert_eq!(
        pwkey::verify_session(&key.public(), &[8; 32], "https://a.example", &sig),
        Err(Error::Signature)
    );
    assert_eq!(
        pwkey::verify_session(&key.public(), &[7; 32], "https://b.example", &sig),
        Err(Error::Signature)
    );
    // Another password, or another salt, is another key.
    let wrong = PasswordKey::derive(b"hunter3 hunter3", &salt, p).unwrap();
    assert_ne!(wrong.public(), key.public());
    let other = PasswordKey::derive(b"hunter2 hunter2", &[0; 32], p).unwrap();
    assert_ne!(other.public(), key.public());
}

#[test]
fn password_key_parameter_bounds() {
    use zen_core::pwkey::PasswordKey;
    let low = Argon2Params {
        m_cost_kib: 1024,
        t_cost: 1,
        p_cost: 1,
    };
    // Creation enforces the floor; sign-in only the ceilings.
    assert!(matches!(
        PasswordKey::create(b"pw", low, &mut OsRng),
        Err(Error::Param)
    ));
    assert!(PasswordKey::derive(b"pw", &[1; 32], low).is_ok());
    let huge = Argon2Params {
        m_cost_kib: Argon2Params::MAX_M_COST_KIB + 1,
        t_cost: 1,
        p_cost: 1,
    };
    assert!(matches!(
        PasswordKey::derive(b"pw", &[1; 32], huge),
        Err(Error::Param)
    ));
    for (t, pc) in [(0, 1), (17, 1), (1, 0), (1, 5)] {
        let bad = Argon2Params {
            m_cost_kib: 1024,
            t_cost: t,
            p_cost: pc,
        };
        assert!(matches!(
            PasswordKey::derive(b"pw", &[1; 32], bad),
            Err(Error::Param)
        ));
    }
}

#[test]
fn event_body_versions_round_trip() {
    let v1 = EventBody {
        sender: [1; 32],
        hlc: 9,
        causation: b"c".to_vec(),
        chain: None,
        payload: b"p".to_vec(),
    };
    let b1 = v1.encode();
    assert_eq!(b1[0], 1);
    assert_eq!(EventBody::decode(&b1).unwrap(), v1);
    let mut v2 = v1.clone();
    v2.chain = Some(seal::EventChain {
        chain_id: [2; 12],
        dseq: 2,
        dprev: seal::event_chain_hash(&b1),
    });
    let b2 = v2.encode();
    assert_eq!((b2[0], b2.len()), (2, b1.len() + 52));
    assert_eq!(EventBody::decode(&b2).unwrap(), v2);
    // dseq 0, or dseq 1 with a non-zero dprev, is refused; so is version 3.
    let mut bad = v2.clone();
    bad.chain.as_mut().unwrap().dseq = 0;
    assert!(EventBody::decode(&bad.encode()).is_err());
    bad.chain.as_mut().unwrap().dseq = 1;
    assert!(EventBody::decode(&bad.encode()).is_err());
    let mut b3 = b2.clone();
    b3[0] = 3;
    assert!(EventBody::decode(&b3).is_err());
}
