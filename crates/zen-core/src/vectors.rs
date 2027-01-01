//! Deterministic test-vector generator (feature `test-utils`).
//!
//! `cargo run -p zen-core --example gen_vectors --features test-utils` writes
//! `spec/test-vectors/*.json`; `tests/vectors.rs` asserts the files match.

use crate::kdf::{fingerprint, kdf, prf16};
use crate::keys::FsKeys;
use crate::keyslot::{self, Argon2Params, Unlock};
use crate::pwkey::{self, PasswordKey};
use crate::rng::DetRng;
use crate::seal::{self, EventBody};
use crate::sig::{self, DeviceSecret, SigningIdentity};
use crate::token::{NameChain, TopicKeys, kv_key};
use crate::{Result, fs, labels, svc};
use serde_json::{Value, json};

fn h(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The fixture fs used by all vectors: fs_id 7, keys from seed "fs".
pub fn fixture_fs() -> FsKeys {
    FsKeys::generate(7, &mut DetRng::new("fs")).expect("det rng")
}

/// Generate every vector file as `(file name, JSON)`.
pub fn generate() -> Result<Vec<(&'static str, Value)>> {
    Ok(vec![
        ("kdf.json", kdf_vectors()),
        ("keys.json", key_vectors()?),
        ("tokens.json", token_vectors()),
        ("seal.json", seal_vectors()?),
        ("keyslots.json", keyslot_vectors()?),
        ("signatures.json", signature_vectors()?),
        ("fs.json", fs_vectors()?),
        ("pwkey.json", pwkey_vectors()?),
        ("prf_keyslot.json", prf_keyslot_vectors()?),
        ("opaque_keyslot.json", opaque_keyslot_vectors()?),
        ("header.json", header_vectors()?),
        ("acl.json", acl_vectors()?),
        ("zendb.json", crate::db_vectors::zendb_vectors()?),
        ("svc.json", svc_vectors()?),
        ("integrity.json", integrity_vectors()?),
        ("blk.json", blk_vectors()?),
        ("share.json", share_vectors()?),
        ("recovery.json", recovery_vectors()?),
    ])
}

fn kdf_vectors() -> Value {
    let key: [u8; 32] = core::array::from_fn(|i| i as u8);
    json!({
        "description": "KDF(label,key,info)=BLAKE3.derive_key(label,key||info); PRF16=BLAKE3.keyed_hash(key,data)[0..16]; FP=BLAKE3.derive_key(\"zen/v1/fingerprint\",data)",
        "kdf": [
            {"label": labels::KV_DATA, "key": h(&key), "info": "", "out": h(kdf(labels::KV_DATA, &key, b"").as_ref())},
            {"label": labels::NAME_CHAIN, "key": h(&key), "info": h(b"abc"), "out": h(kdf(labels::NAME_CHAIN, &key, b"abc").as_ref())},
        ],
        "prf16": [{"key": h(&key), "data": h(b"zen"), "out": h(&prf16(&key, b"zen"))}],
        "fingerprint": [{"data": h(b"zen"), "out": h(&fingerprint(b"zen"))}],
    })
}

fn fs_json(fs: &FsKeys) -> Value {
    let b = fs.to_bundle();
    json!({
        "fs_id": fs.fs_id, "epoch": fs.epoch,
        "naming_key": h(&b[8..40]), "epoch_key": h(&b[40..72]), "bundle": h(&b),
        "kv_data_key": h(fs.kv_data_key().as_ref()),
        "kv_name_root": h(fs.kv_name_root().as_ref()),
        "topic_name_root": h(fs.topic_name_root().as_ref()),
        "topic_data_root": h(fs.topic_data_root().as_ref()),
    })
}

fn key_vectors() -> Result<Value> {
    let fs = fixture_fs();
    let (next, record) = fs.rotate(&mut DetRng::new("rotate"))?;
    Ok(json!({
        "description": "Fixture fs (fs_id 7, epoch 0) and its rotation to epoch 1. The chain record seals epoch 0's epoch_key under epoch 1.",
        "fs_epoch0": fs_json(&fs),
        "fs_epoch1": fs_json(&next),
        "epoch_chain_record": h(&record),
    }))
}

fn token_vectors() -> Value {
    let fs = fixture_fs();
    let tuple: [&[u8]; 3] = [b"app", b"users", b"42"];
    let prefixes: Vec<Value> = (0..=tuple.len())
        .map(|n| json!({"elements": tuple[..n].iter().map(|e| String::from_utf8_lossy(e)).collect::<Vec<_>>(), "token": h(&kv_key(&fs, &tuple[..n]))}))
        .collect();
    let chain = NameChain::new(fs.kv_name_root()).child(b"app");
    let topic = TopicKeys::new(&fs, &["chat", "alice-bob"]);
    let parent = TopicKeys::new(&fs, &["chat"]);
    json!({
        "description": "Hierarchical tokens of fixture fs. Elements are UTF-8 strings.",
        "kv": prefixes,
        "kv_chain_key_after_app": h(chain.key().as_ref()),
        "topics": [
            {"segments": ["chat"], "id": h(parent.id()), "event_aead_key": h(parent.event_aead_key().as_ref())},
            {"segments": ["chat", "alice-bob"], "id": h(topic.id()), "event_aead_key": h(topic.event_aead_key().as_ref()),
             "event_key_token": {"key": "cust-42", "token": h(&topic.event_key_token(b"cust-42"))}},
        ],
    })
}

/// Fixture event body.
pub fn fixture_event() -> EventBody {
    EventBody {
        sender: [0xAB; 32],
        hlc: 0x0001_0203_0405_0607,
        causation: b"evt-1".to_vec(),
        chain: None,
        payload: b"hello family".to_vec(),
    }
}

fn seal_vectors() -> Result<Value> {
    let fs = fixture_fs();
    let stored_key = kv_key(&fs, &["app", "users", "42"]);
    let value = seal::seal_value(
        &fs,
        &stored_key,
        b"{\"name\":\"Ada\"}",
        &mut DetRng::new("value"),
    )?;
    let topic = TopicKeys::new(&fs, &["chat", "alice-bob"]);
    let key_token = topic.event_key_token(b"cust-42");
    let body = fixture_event();
    let event = seal::seal_event(
        &fs,
        &topic,
        Some(&key_token),
        &body,
        &mut DetRng::new("event"),
    )?;
    Ok(json!({
        "description": "Sealed objects for the fixture fs at epoch 0. Nonces come from DetRng(seed).",
        "kv_value": {"rng_seed": "value", "stored_key": h(&stored_key), "plaintext": h(b"{\"name\":\"Ada\"}"), "sealed": h(&value)},
        "event": {"rng_seed": "event", "topic_id": h(topic.id()), "key_token": h(&key_token),
                  "body": h(&body.encode()), "sealed": h(&event)},
    }))
}

/// Passphrase used in the keyslot vectors.
pub const FIXTURE_PASSPHRASE: &[u8] = b"correct horse battery staple";
/// Argon2id parameters used in the keyslot vectors (the creation floor).
pub const FIXTURE_ARGON2: Argon2Params = Argon2Params {
    m_cost_kib: Argon2Params::MIN_M_COST_KIB,
    t_cost: 1,
    p_cost: 1,
};

/// The fixture device, from seed "device".
pub fn fixture_device() -> DeviceSecret {
    DeviceSecret::generate(&mut DetRng::new("device"))
        .expect("det rng")
        .0
}

fn keyslot_vectors() -> Result<Value> {
    let fs = fixture_fs();
    let pass = keyslot::create_passphrase(
        &fs,
        FIXTURE_PASSPHRASE,
        FIXTURE_ARGON2,
        &mut DetRng::new("slot-pass"),
    )?;
    let (rec, rkey) = keyslot::create_recovery(&fs, &mut DetRng::new("slot-recovery"))?;
    let dev = fixture_device();
    let frodo = crate::kem::FrodoPublic::decode(dev.frodo_public())?;
    let devslot =
        keyslot::create_device(&fs, &dev.public(), &frodo, &mut DetRng::new("slot-device"))?;
    let (compact, extra) = devslot.split_at(keyslot::DEVICE_SLOT_LEN);
    // Sanity: every slot opens to the same bundle.
    for (slot, unlock) in [
        (&pass, Unlock::Passphrase(FIXTURE_PASSPHRASE)),
        (&rec, Unlock::Recovery(&rkey)),
        (&devslot, Unlock::Device(&dev)),
    ] {
        assert_eq!(*keyslot::open(slot, unlock)?.to_bundle(), *fs.to_bundle());
    }
    Ok(json!({
        "description": "Keyslots wrapping the fixture fs bundle (keys.json fs_epoch0.bundle).",
        "passphrase": {"rng_seed": "slot-pass", "passphrase": String::from_utf8_lossy(FIXTURE_PASSPHRASE),
                       "m_cost_kib": FIXTURE_ARGON2.m_cost_kib, "t_cost": FIXTURE_ARGON2.t_cost, "p_cost": FIXTURE_ARGON2.p_cost,
                       "slot": h(&pass)},
        "recovery": {"rng_seed": "slot-recovery", "recovery_key": h(rkey.as_ref()), "slot": h(&rec)},
        "device": {"rng_seed": "slot-device", "device_rng_seed": "device",
                   "device_public": h(&dev.public().encode()), "frodo_public": h(dev.frodo_public()),
                   "slot": h(compact), "extra": h(extra)},
    }))
}

/// The credential id, PRF salt and PRF output of the WebAuthn PRF keyslot
/// vector. The output stands in for an authenticator's.
pub fn fixture_prf() -> ([u8; 32], [u8; 32], [u8; 32]) {
    ([0xCD; 32], core::array::from_fn(|i| i as u8), [0x5A; 32])
}

fn prf_keyslot_vectors() -> Result<Value> {
    let fs = fixture_fs();
    let (cred, salt, out) = fixture_prf();
    let slot = keyslot::create_webauthn_prf(&fs, &cred, &salt, &out, &mut DetRng::new("slot-prf"))?;
    assert_eq!(
        *keyslot::open(&slot, Unlock::WebAuthnPrf(&out))?.to_bundle(),
        *fs.to_bundle()
    );
    assert_eq!(keyslot::webauthn_prf_params(&slot)?, (cred, salt));
    Ok(json!({
        "description": "A WebAuthn PRF keyslot (type 4) wrapping the fixture fs bundle (keys.json fs_epoch0.bundle). prf_output stands in for the authenticator's PRF result for prf_salt.",
        "webauthn_prf": {"rng_seed": "slot-prf", "credential_id": h(&cred), "prf_salt": h(&salt),
                         "prf_output": h(&out), "slot": h(&slot)},
    }))
}

/// The credential id and export key of the OPAQUE keyslot vector. The
/// key stands in for an OPAQUE client's export key.
pub fn fixture_opaque_export() -> ([u8; 32], [u8; keyslot::OPAQUE_EXPORT_KEY_LEN]) {
    (
        [0xE3; 32],
        core::array::from_fn(|i| (i as u8).wrapping_mul(7)),
    )
}

fn opaque_keyslot_vectors() -> Result<Value> {
    let fs = fixture_fs();
    let (cred, export_key) = fixture_opaque_export();
    let slot =
        keyslot::create_opaque_export(&fs, &cred, &export_key, &mut DetRng::new("slot-opaque"))?;
    assert_eq!(
        *keyslot::open(&slot, Unlock::OpaqueExport(&export_key))?.to_bundle(),
        *fs.to_bundle()
    );
    assert_eq!(keyslot::opaque_export_credential(&slot)?, cred);
    let secret = blake3::derive_key(labels::OPAQUE_KEYSLOT, &export_key);
    Ok(json!({
        "description": "An OPAQUE export-key keyslot (type 5) wrapping the fixture fs bundle (keys.json fs_epoch0.bundle). export_key stands in for an OPAQUE client's 64-byte export key; secret = BLAKE3.derive_key(\"zen/v1/opaque-keyslot\", export_key).",
        "opaque_export": {"rng_seed": "slot-opaque", "credential_id": h(&cred), "export_key": h(&export_key),
                          "secret": h(&secret), "slot": h(&slot)},
    }))
}

fn signature_vectors() -> Result<Value> {
    let (user, user_seed) = SigningIdentity::generate(&mut DetRng::new("user"))?;
    let msg = b"commit 42";
    let signature = user.sign(labels::SIG_COMMIT, msg)?;
    let root_msg = b"trust root";
    let trust_root = user.sign(labels::SIG_FS_HEADER, root_msg)?;
    let dev = fixture_device();
    let cert = sig::issue_device_cert(&user, &dev.public(), 1_790_000_000)?;
    Ok(json!({
        "description": "Hybrid Ed25519 + ML-DSA-65 signatures (both deterministic), and a trust-root signature with its third half, SLH-DSA-SHAKE-128s (deterministic, formats.md §7.3).",
        "user": {"seed": h(user_seed.as_ref()), "public": h(&user.public().encode()), "fingerprint": h(&user.public().fingerprint())},
        "signature": {"purpose": labels::SIG_COMMIT, "message": h(msg), "signature": h(&signature)},
        "trust_root": {"purpose": labels::SIG_FS_HEADER, "message": h(root_msg), "signature": h(&trust_root)},
        "device_cert": {"device_rng_seed": "device", "device_fingerprint": h(&dev.public().fingerprint()),
                        "created_unix": 1_790_000_000u64, "cert": h(&cert)},
    }))
}

/// Fixture filesystem ids: tree, a file node, two chunks, a device.
pub fn fixture_fs_ids() -> ([u8; 16], [u8; 16], [[u8; 16]; 2], [u8; 32]) {
    ([0x11; 16], [0x22; 16], [[0x33; 16], [0x44; 16]], [0xDE; 32])
}

/// Fixture node meta.
pub fn fixture_meta() -> fs::NodeMeta {
    fs::NodeMeta {
        node_type: fs::NodeType::File,
        name: "notes.txt".into(),
        mode: 0o644,
        mtime_ms: 1_790_000_000_123,
        xattrs: Vec::new(),
    }
}

/// `n` bytes of a xorshift32 stream: after each step, its low byte.
pub fn xorshift_bytes(seed: u32, n: usize) -> Vec<u8> {
    let mut x = seed;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}

fn fs_vectors() -> Result<Value> {
    let fsk = fixture_fs();
    let (tree, node, chunk_ids, device) = fixture_fs_ids();
    let meta = fixture_meta();
    let sealed_meta = fs::seal_meta(&fsk, &tree, &node, &meta, &mut DetRng::new("fs-meta"))?;
    let manifest = fs::Manifest {
        size: 70_000,
        chunk_size: 65_536,
        chunks: chunk_ids.to_vec(),
    };
    let sealed_manifest = fs::seal_manifest(
        &fsk,
        &tree,
        &node,
        &manifest,
        &mut DetRng::new("fs-manifest"),
    )?;
    let chunk0 = vec![0x61u8; 64];
    let sealed_chunk = fs::seal_chunk(&fsk, &chunk_ids[0], &chunk0, &mut DetRng::new("fs-chunk"))?;
    let hlc = fs::hlc(1_790_000_000_123, 7);
    let ops = [
        fs::move_bytes(fsk.fs_id, &tree, &node, &fs::ROOT, hlc, &sealed_meta),
        fs::meta_bytes(fsk.fs_id, &tree, &node, hlc + 1, &sealed_meta),
        fs::write_bytes(
            fsk.fs_id,
            &tree,
            &node,
            &[[0x66; 12]],
            &chunk_ids,
            &sealed_manifest,
        ),
    ];
    let mut chain = [0u8; 32];
    let mut chains = Vec::new();
    for op in &ops {
        chain = fs::chain_next(&chain, op, &device);
        chains.push(json!({"op": h(op), "chain": h(&chain)}));
    }
    // Version 2 (formats.md §11.3–11.6): a file key, an inline and a paged
    // manifest, a page, a chunk under the file key, a paged write.
    let file_key = fs::new_file_key(&mut DetRng::new("fs-file"))?;
    let page_ids = [[0x55; 16], [0x56; 16]];
    let pages = [
        fs::encode_page(&chunk_ids[..1]),
        fs::encode_page(&chunk_ids[1..]),
    ];
    let inline_v2 = fs::AnyManifest::V2(fs::ManifestV2 {
        size: 70_000,
        chunk_size: 65_536,
        n: 2,
        file_key: Some(fs::FileKey {
            key_epoch: 0,
            key: file_key,
        }),
        body: fs::Body::Inline(chunk_ids.to_vec()),
    });
    let paged_v2 = fs::AnyManifest::V2(fs::ManifestV2 {
        size: 70_000,
        chunk_size: 65_536,
        n: 2,
        file_key: Some(fs::FileKey {
            key_epoch: 0,
            key: file_key,
        }),
        body: fs::Body::Paged {
            page_size: 1,
            pages: page_ids
                .iter()
                .zip(&pages)
                .map(|(id, p)| (*id, fs::page_digest(p)))
                .collect(),
        },
    });
    // key_mode 0: chunks under the fs keys, as in version 1.
    let fs_keys_v2 = fs::AnyManifest::V2(fs::ManifestV2 {
        size: 70_000,
        chunk_size: 65_536,
        n: 2,
        file_key: None,
        body: fs::Body::Inline(chunk_ids.to_vec()),
    });
    let sealed_fs_keys_v2 = fs::seal_any_manifest(
        &fsk,
        &tree,
        &node,
        &fs_keys_v2,
        &mut DetRng::new("fs-manifest-v2-fs-keys"),
    )?;
    let sealed_inline_v2 = fs::seal_any_manifest(
        &fsk,
        &tree,
        &node,
        &inline_v2,
        &mut DetRng::new("fs-manifest-v2-inline"),
    )?;
    let sealed_paged_v2 = fs::seal_any_manifest(
        &fsk,
        &tree,
        &node,
        &paged_v2,
        &mut DetRng::new("fs-manifest-v2-paged"),
    )?;
    let sealed_file_chunk = fs::seal_file_chunk(
        fsk.fs_id,
        &file_key,
        0,
        &chunk_ids[0],
        &chunk0,
        &mut DetRng::new("fs-file-chunk"),
    )?;
    let paged_op = fs::write_paged_bytes(
        fsk.fs_id,
        &tree,
        &node,
        &[[0x66; 12]],
        &page_ids,
        &sealed_paged_v2,
    );
    let paged_chain = fs::chain_next(&chain, &paged_op, &device);
    // Version 3 (formats.md §11.3, §11.6, §11.7): chunks of variable length,
    // form-2 pages, and the chunker's cuts.
    let cdc = fs::CdcParams::default_for(90_000).expect("defaults");
    let lens = [40_000u32, 30_000];
    let entries: Vec<(fs::Id, u32)> = chunk_ids.iter().copied().zip(lens).collect();
    let inline_v3 = fs::AnyManifest::V3(fs::ManifestV3 {
        size: 70_000,
        n: 2,
        cdc,
        file_key: None,
        body: fs::BodyV3::Inline(entries.clone()),
    });
    let pages2 = [
        fs::encode_page2(&entries[..1]),
        fs::encode_page2(&entries[1..]),
    ];
    let paged_v3 = fs::AnyManifest::V3(fs::ManifestV3 {
        size: 70_000,
        n: 2,
        cdc,
        file_key: Some(fs::FileKey {
            key_epoch: 0,
            key: file_key,
        }),
        body: fs::BodyV3::Paged {
            page_size: 1,
            pages: page_ids
                .iter()
                .zip(&pages2)
                .zip(lens)
                .map(|((id, p), bytes)| fs::PageRefV3 {
                    id: *id,
                    digest: fs::page_digest(p),
                    bytes,
                    count: 1,
                })
                .collect(),
        },
    });
    let sealed_inline_v3 = fs::seal_any_manifest(
        &fsk,
        &tree,
        &node,
        &inline_v3,
        &mut DetRng::new("fs-manifest-v3-inline"),
    )?;
    let sealed_paged_v3 = fs::seal_any_manifest(
        &fsk,
        &tree,
        &node,
        &paged_v3,
        &mut DetRng::new("fs-manifest-v3-paged"),
    )?;
    let cdc_input = xorshift_bytes(0x2545_F491, 1 << 20);
    let inserted = xorshift_bytes(0x9E37_79B9, 100);
    let mut edited = cdc_input.clone();
    edited.splice(300_000..300_000, inserted.iter().copied());
    let fs_cdc_key = crate::cdc::fs_cdc_key(&fsk);
    let file_cdc_key = crate::cdc::file_cdc_key(fsk.fs_id, &file_key);
    let gear = crate::cdc::gear_table(&fs_cdc_key);
    let cuts = |key: &[u8; 32], data: &[u8]| -> Result<Vec<u32>> {
        Ok(crate::cdc::Chunker::new(key, cdc)?.lengths(data))
    };
    let purge_op = fs::purge_bytes(fsk.fs_id, &tree, &[node, [0x77; 16]]);
    let purge_chain = fs::chain_next(&paged_chain, &purge_op, &fs::PURGE_DEVICE);
    Ok(json!({
        "description": "CRDT filesystem objects (formats.md §11) for the fixture fs at epoch 0.",
        "fs_data_key": h(fsk.fs_data_key().as_ref()),
        "tree": h(&tree), "node": h(&node), "device": h(&device),
        "hlc": {"unix_ms": 1_790_000_000_123u64, "counter": 7, "hlc": hlc},
        "meta": {"rng_seed": "fs-meta", "plaintext": h(&meta.encode()?), "sealed": h(&sealed_meta)},
        "manifest": {"rng_seed": "fs-manifest", "plaintext": h(&manifest.encode()), "sealed": h(&sealed_manifest)},
        "chunk": {"rng_seed": "fs-chunk", "id": h(&chunk_ids[0]), "plaintext": h(&chunk0), "sealed": h(&sealed_chunk)},
        "op_chain": {"replaces": [h(&[0x66; 12])], "steps": chains},
        "file_key": {"rng_seed": "fs-file", "key": h(&file_key), "key_epoch": 0,
                     "chunk_key": h(fs::file_chunk_key(fsk.fs_id, &file_key).as_ref())},
        "pages": page_ids.iter().zip(&pages).map(|(id, p)| json!({
            "id": h(id), "page": h(p), "digest": h(&fs::page_digest(p)),
        })).collect::<Vec<_>>(),
        "manifest_v2_inline": {"rng_seed": "fs-manifest-v2-inline", "plaintext": h(&inline_v2.encode()), "sealed": h(&sealed_inline_v2)},
        "manifest_v2_fs_keys": {"rng_seed": "fs-manifest-v2-fs-keys", "plaintext": h(&fs_keys_v2.encode()), "sealed": h(&sealed_fs_keys_v2),
                                 "description": "key_mode 0: chunks under the fs-data key of their header epoch"},
        "manifest_v2_paged": {"rng_seed": "fs-manifest-v2-paged", "plaintext": h(&paged_v2.encode()), "sealed": h(&sealed_paged_v2)},
        "file_chunk": {"rng_seed": "fs-file-chunk", "id": h(&chunk_ids[0]), "plaintext": h(&chunk0), "sealed": h(&sealed_file_chunk)},
        "write_paged": {"op": h(&paged_op), "chain": h(&paged_chain),
                        "description": "a paged write after the op_chain steps"},
        "manifest_v3_inline": {"rng_seed": "fs-manifest-v3-inline", "plaintext": h(&inline_v3.encode()), "sealed": h(&sealed_inline_v3),
                               "description": "version 3, inline, key_mode 0: two chunks of 40,000 and 30,000 bytes"},
        "manifest_v3_paged": {"rng_seed": "fs-manifest-v3-paged", "plaintext": h(&paged_v3.encode()), "sealed": h(&sealed_paged_v3),
                              "description": "version 3, paged (one chunk a page), under the file key"},
        "pages_v2": page_ids.iter().zip(&pages2).map(|(id, p)| json!({
            "id": h(id), "page": h(p), "digest": h(&fs::page_digest(p)),
        })).collect::<Vec<_>>(),
        "cdc": {
            "description": "the chunker (formats.md §11.7) with the defaults for max_value_bytes 90,000: lengths of the chunks of a 1 MiB input, of the same input with 100 bytes inserted at offset 300,000, and under the file key. Inputs are xorshift32 streams (x ^= x << 13; x ^= x >> 17; x ^= x << 5; each step's low byte) from the seeds given",
            "params": {"min": cdc.min, "avg_bits": cdc.avg_bits, "max": cdc.max},
            "fs_key": h(fs_cdc_key.as_ref()), "file_key": h(file_cdc_key.as_ref()),
            "gear_first": gear[..4].iter().map(|g| g.to_string()).collect::<Vec<_>>(),
            "input": {"xorshift32_seed": 0x2545_F491u32, "len": cdc_input.len()},
            "insert": {"xorshift32_seed": 0x9E37_79B9u32, "len": inserted.len(), "at": 300_000},
            "lengths": cuts(&fs_cdc_key, &cdc_input)?,
            "lengths_after_insert": cuts(&fs_cdc_key, &edited)?,
            "lengths_file_key": cuts(&file_cdc_key, &cdc_input)?,
        },
        "purge": {"nodes": [h(&node), h(&[0x77; 16])], "op": h(&purge_op), "chain": h(&purge_chain),
                  "description": "a purge record (device: 32 zero bytes) after write_paged"},
    }))
}

/// Challenge signed in the password-key vectors.
pub const FIXTURE_CHALLENGE: [u8; 32] = [0x5A; 32];
/// Origin signed in the password-key vectors.
pub const FIXTURE_ORIGIN: &str = "https://zen.example.org";

fn pwkey_vectors() -> Result<Value> {
    let (key, salt) = PasswordKey::create(
        FIXTURE_PASSPHRASE,
        FIXTURE_ARGON2,
        &mut DetRng::new("pwkey"),
    )?;
    let root = pwkey::root(FIXTURE_PASSPHRASE, &salt, FIXTURE_ARGON2)?;
    let seed = pwkey::seed(&root);
    let public = key.public();
    let msg = pwkey::session_message(&FIXTURE_CHALLENGE, FIXTURE_ORIGIN);
    let signature = key.sign_session(&FIXTURE_CHALLENGE, FIXTURE_ORIGIN)?;
    // Sanity: sign-in derives the same key from the stored salt.
    let again = PasswordKey::derive(FIXTURE_PASSPHRASE, &salt, FIXTURE_ARGON2)?;
    assert_eq!(again.public(), public);
    pwkey::verify_session(&public, &FIXTURE_CHALLENGE, FIXTURE_ORIGIN, &signature)?;
    Ok(json!({
        "description": "Password-derived signing key (formats.md §7.5): root = Argon2id(password, salt), seed = KDF(\"zen/v1/password-sig\", root, \"\"), identity from seed (§7.1); sign-in signature over lp(challenge) || lp(origin).",
        "password": String::from_utf8_lossy(FIXTURE_PASSPHRASE),
        "salt_rng_seed": "pwkey", "salt": h(&salt),
        "m_cost_kib": FIXTURE_ARGON2.m_cost_kib, "t_cost": FIXTURE_ARGON2.t_cost, "p_cost": FIXTURE_ARGON2.p_cost,
        "root": h(root.as_ref()), "seed": h(seed.as_ref()),
        "public": h(&public.encode()), "fingerprint": h(&public.fingerprint()),
        "session": {"purpose": labels::SIG_PASSWORD_SESSION, "challenge": h(&FIXTURE_CHALLENGE),
                    "origin": FIXTURE_ORIGIN, "message": h(&msg), "signature": h(&signature)},
    }))
}

fn header_vectors() -> Result<Value> {
    use crate::header::{FsHeader, FsPolicy, RekeyAfterRotate};
    let fs = fixture_fs();
    let mut header = FsHeader::new(&fs)?;
    let recovery = keyslot::create_recovery(&fs, &mut DetRng::new("header-recovery"))?;
    header.add_slot(recovery.0)?;
    let epoch0 = header.encode()?;
    let next = header.rotate(&fs, &mut DetRng::new("header-rotate"))?;
    let pass = keyslot::create_passphrase(
        &next,
        FIXTURE_PASSPHRASE,
        FIXTURE_ARGON2,
        &mut DetRng::new("header-pass"),
    )?;
    header.add_slot(pass)?;
    let epoch1 = header.encode()?;
    // Sanity: decode round trip, the new slot opens to epoch 1, the chain
    // walks back to epoch 0.
    let back = FsHeader::decode(&epoch1)?;
    assert_eq!(back, header);
    let opened = keyslot::open(&back.slots[1], Unlock::Passphrase(FIXTURE_PASSPHRASE))?;
    assert_eq!(*opened.to_bundle(), *next.to_bundle());
    assert_eq!(*back.keys_at(&opened, 0)?.to_bundle(), *fs.to_bundle());
    // A non-default policy makes it a version-2 header.
    header.policy = FsPolicy {
        file_keys: true,
        rekey_after_rotate: RekeyAfterRotate::Eager,
        chunking: Default::default(),
        unknown: Vec::new(),
    };
    let policy = header.policy.encode()?;
    let with_policy = header.encode()?;
    assert_eq!(FsHeader::decode(&with_policy)?, header);
    Ok(json!({
        "description": "fs headers of the fixture fs (formats.md §12). epoch0: one recovery slot. epoch1: after a rotation (chain[0] opens epoch 0 from epoch 1) and a new passphrase slot on epoch 1; the recovery slot still wraps epoch 0.",
        "epoch0": {"recovery_rng_seed": "header-recovery", "recovery_key": h(recovery.1.as_ref()), "header": h(&epoch0)},
        "epoch1": {"rotate_rng_seed": "header-rotate", "pass_rng_seed": "header-pass",
                   "passphrase": String::from_utf8_lossy(FIXTURE_PASSPHRASE),
                   "fs_epoch1_bundle": h(&next.to_bundle()), "header": h(&epoch1)},
        "policy": {"description": "epoch1 with the policy {file_keys: on, rekey_after_rotate: eager}: header version 2",
                   "file_keys": true, "rekey_after_rotate": "eager",
                   "policy": h(&policy), "header": h(&with_policy)},
    }))
}

fn acl_vectors() -> Result<Value> {
    use zen_proto::ByteBuf;
    use zen_proto::acl::{AclDoc, FsLimit, Grant, Member, SignedAcl};
    let (user, _) = SigningIdentity::generate(&mut DetRng::new("user"))?;
    let dev = fixture_device();
    let cert = sig::issue_device_cert(&user, &dev.public(), 1_790_000_000)?;
    let fp = user.public().fingerprint().to_vec();
    let doc = AclDoc {
        admins: vec![ByteBuf::from(fp.clone())],
        grants: vec![
            Grant {
                fs: 7,
                topic: None,
                rights: vec!["read".into(), "write".into()],
                subject: fp.clone(),
            },
            Grant {
                fs: 7,
                topic: Some(Vec::new()),
                rights: vec!["read".into(), "append".into(), "consume".into()],
                subject: fp.clone(),
            },
        ],
        limits: vec![FsLimit {
            fs: 7,
            max_keys: Some(1_000_000),
            max_bytes: None,
        }],
        members: vec![Member {
            devices: vec![ByteBuf::from(cert)],
            identity: user.public().encode(),
        }],
        origins: vec!["https://zen.example.org".into()],
        version: 1,
        prev_hash: vec![0; 32],
    };
    let doc_bytes = zen_proto::to_cbor(&doc);
    let signature = user.sign(labels::SIG_ACL, &doc_bytes)?;
    let signed = zen_proto::to_cbor(&SignedAcl {
        doc: doc_bytes.clone(),
        sig: signature,
        signer: fp,
    });
    Ok(json!({
        "description": "A version-1 signed ACL (formats.md §9) by the user of signatures.json, with the device certificate of signatures.json: deterministic CBOR doc, H(doc) = BLAKE3.derive_key(\"zen/v1/acl-chain\", doc), and the CBOR SignedAcl.",
        "doc": h(&doc_bytes),
        "hash": h(&crate::kdf::acl_hash(&doc_bytes)),
        "signed": h(&signed),
    }))
}

/// The fixture connection id of `svc.json`.
pub const FIXTURE_CONN: [u8; 16] = [0xC0; 16];

/// The fixture inbox seed of `svc.json`.
pub fn fixture_inbox_seed() -> [u8; 32] {
    core::array::from_fn(|i| 0x40 + i as u8)
}

fn svc_vectors() -> Result<Value> {
    let fs = fixture_fs();
    let topic = TopicKeys::new(&fs, &["svc", "ssh"]);
    let k = svc::SvcKeys::new(&fs, &topic);
    let conn = FIXTURE_CONN;
    let state = svc::seal_state(
        &k,
        &conn,
        1234,
        567,
        b"engine state",
        &mut DetRng::new("svc-state"),
    )?;
    let (record, k_r) = svc::seal_record(
        &k,
        &conn,
        567,
        0,
        b"SSH-2.0-zen\r\n",
        &mut DetRng::new("svc-record"),
    )?;
    let (fin, fin_key) =
        svc::seal_record(&k, &conn, 580, svc::FIN, b"", &mut DetRng::new("svc-fin"))?;
    let plain = svc::plain_record(svc::CLOSE, b"221 bye\r\n")?;
    let seed = fixture_inbox_seed();
    let public = svc::inbox_public(&seed);
    let (ct, inbox) = svc::inbox_encaps(
        &public,
        fs.fs_id,
        k.id(),
        &conn,
        &mut DetRng::new("svc-inbox"),
    )?;
    let chunks = [
        (0u64, &b"EHLO example.org\r\n"[..]),
        (18, &b"MAIL FROM:<a@example.org>\r\n"[..]),
    ];
    let chunks: Vec<Value> = chunks
        .iter()
        .map(|(off, data)| {
            Ok(json!({"off": off, "data": h(data), "sealed": h(&inbox.seal_chunk(*off, data)?)}))
        })
        .collect::<Result<_>>()?;
    Ok(json!({
        "description": "Relayed services (formats.md §13) for the fixture fs (epoch 0): the service svc/ssh, connection conn. K_svc = KDF(\"zen/v1/svc-aead\", D_svc, \"\"). Keys and nonces come from DetRng(seed).",
        "svc": {"segments": ["svc", "ssh"], "id": h(k.id()), "k_svc": h(k.key().as_ref())},
        "conn": h(&conn),
        "state": {"in_acked": 1234, "out_head": 567, "plaintext": h(b"engine state"), "rng_seed": "svc-state", "sealed": h(&state)},
        "record": {"off": 567, "flags": 0, "raw": h(b"SSH-2.0-zen\r\n"), "rng_seed": "svc-record", "k_r": h(k_r.as_ref()), "key_hash": h(&svc::key_hash(&k_r)), "record": h(&record)},
        "fin_record": {"off": 580, "flags": svc::FIN, "raw": "", "rng_seed": "svc-fin", "k_r": h(fin_key.as_ref()), "record": h(&fin)},
        "plain_record": {"flags": svc::CLOSE, "raw": h(b"221 bye\r\n"), "record": h(&plain)},
        "inbox": {"seed": h(&seed), "public": h(&public), "rng_seed": "svc-inbox", "ct": h(&ct), "chunks": chunks},
    }))
}

/// The fixture checkpoint body of `integrity.json`: one entry of each type,
/// two `seen` heads.
pub fn fixture_checkpoint(device: [u8; 32]) -> crate::integrity::CheckpointBody {
    use crate::integrity::{CheckpointBody, Entry, Head, Seen, TopicChain};
    CheckpointBody {
        fs: 7,
        device,
        seq: 2,
        prev: [0x9A; 32],
        hlc: fs::hlc(1_790_000_000_000, 3),
        acl: Head {
            version: 4,
            hash: [0xAC; 32],
        },
        header: Head {
            version: 1,
            hash: [0x4D; 32],
        },
        objects: vec![
            Entry::Topic {
                topic: vec![0x70; 32],
                head: [0x01; 12],
                chains: vec![
                    TopicChain {
                        chain_id: [0x0A; 12],
                        dseq: 3,
                        dhash: [0xA3; 32],
                    },
                    TopicChain {
                        chain_id: [0x0B; 12],
                        dseq: 1,
                        dhash: [0xB1; 32],
                    },
                ],
            },
            Entry::Tree {
                tree: [0x11; 16],
                ops: 42,
                chain: [0x42; 32],
                state: [0x43; 32],
            },
            Entry::Db {
                ns: vec![0xD0; 16],
                seq: 17,
                hash: [0xD1; 32],
            },
            Entry::Vol {
                vol: vec![0xB0; 16],
                seq: 5,
                hash: [0xB5; 32],
            },
            Entry::Svc {
                svc: vec![0x5C; 16],
                conn: [0x51; 16],
                in_acked: 1_000,
                out_head: 2_000,
            },
        ],
        seen: vec![
            Seen {
                device: [0x01; 32],
                seq: 9,
                hash: [0x19; 32],
            },
            Seen {
                device: [0xEE; 32],
                seq: 1,
                hash: [0xE1; 32],
            },
        ],
    }
}

/// The fixture node states of `integrity.json`: `a` and `b` share a bucket
/// (the first two id bytes), `c` doesn't.
pub fn fixture_state_nodes() -> Vec<fs::StateNode> {
    let (_, _, _, device) = fixture_fs_ids();
    let node = |first: [u8; 2], fill: u8| {
        let mut id = [fill; fs::ID_LEN];
        id[..2].copy_from_slice(&first);
        id
    };
    vec![
        fs::StateNode {
            node: node([0x12, 0x34], 0xA0),
            parent: Some(fs::ROOT),
            move_hlc: fs::hlc(1_790_000_000_000, 0),
            move_device: device,
            meta: Some((
                b"sealed meta a".to_vec(),
                fs::hlc(1_790_000_000_000, 0),
                device,
            )),
            versions: 0,
            changed: [0x01; 12],
        },
        fs::StateNode {
            node: node([0x12, 0x34], 0xB0),
            parent: Some(node([0x12, 0x34], 0xA0)),
            move_hlc: fs::hlc(1_790_000_000_001, 0),
            move_device: device,
            meta: Some((
                b"sealed meta b".to_vec(),
                fs::hlc(1_790_000_000_002, 1),
                [0xDF; 32],
            )),
            versions: 2,
            changed: [0x02; 12],
        },
        fs::StateNode {
            node: node([0x9F, 0x00], 0xC0),
            parent: None,
            move_hlc: fs::hlc(1_790_000_000_003, 0),
            move_device: device,
            meta: None,
            versions: 1,
            changed: [0x03; 12],
        },
    ]
}

fn integrity_vectors() -> Result<Value> {
    use crate::header::{FsHeader, SignedHeader};
    use crate::integrity::{checkpoint_hash, seal_checkpoint, sign_checkpoint};
    let fsk = fixture_fs();

    // A device checkpoint, signed by the fixture device and sealed.
    let dev = fixture_device();
    let fp = dev.public().fingerprint();
    let body = fixture_checkpoint(fp);
    let body_bytes = body.encode()?;
    let signed = sign_checkpoint(&dev, &body)?;
    let sealed = seal_checkpoint(&fsk, &fp, body.seq, &signed, &mut DetRng::new("ck-seal"))?;

    // A signed header, versions 1 and 2, by the fixture user.
    let (admin, _) = SigningIdentity::generate(&mut DetRng::new("user"))?;
    let plain = FsHeader::new(&fsk)?.encode()?;
    let v1 = SignedHeader::sign(&admin, fsk.fs_id, 1, [0; 32], plain.clone())?;
    let v2 = SignedHeader::sign(&admin, fsk.fs_id, 2, v1.hash(), plain.clone())?;

    // An event chain of three bodies.
    let mut prev = [0u8; 32];
    let mut events = Vec::new();
    for dseq in 1..=3u64 {
        let b = EventBody {
            sender: fp,
            hlc: fs::hlc(1_790_000_000_000 + dseq, 0),
            causation: Vec::new(),
            chain: Some(seal::EventChain {
                chain_id: [0x0C; 12],
                dseq,
                dprev: prev,
            }),
            payload: format!("event {dseq}").into_bytes(),
        };
        let bytes = b.encode();
        prev = seal::event_chain_hash(&bytes);
        events.push(json!({"dseq": dseq, "body": h(&bytes), "hash": h(&prev)}));
    }

    // Tree states: empty, one node, all three, then the second removed.
    let nodes = fixture_state_nodes();
    let mut t = fs::TreeState::new();
    let empty = t.root();
    let leaves: Vec<Value> = nodes
        .iter()
        .map(|n| {
            json!({
                "node": h(&n.node),
                "parent": n.parent.map(|p| h(&p)),
                "move_hlc": n.move_hlc.to_string(),
                "move_device": h(&n.move_device),
                "meta": n.meta.as_ref().map(|(m, _, _)| h(m)),
                "meta_hlc": n.meta.as_ref().map(|(_, hlc, _)| hlc.to_string()),
                "meta_device": n.meta.as_ref().map(|(_, _, d)| h(d)),
                "versions": n.versions,
                "changed": h(&n.changed),
                "leaf": h(&fs::state_leaf(n)),
            })
        })
        .collect();
    t.set(nodes[0].node, fs::state_leaf(&nodes[0]));
    let one = t.root();
    for n in &nodes[1..] {
        t.set(n.node, fs::state_leaf(n));
    }
    let three = t.root();
    t.remove(&nodes[1].node);
    let removed = t.root();

    // Exported pins (§14.5): the ACL and header heads, two devices.
    let pins = crate::integrity::ExportedPins {
        fs: fsk.fs_id,
        acl: body.acl,
        header: crate::integrity::Head {
            version: v2.version,
            hash: v2.hash(),
        },
        devices: vec![
            crate::integrity::Seen {
                device: [0x01; 32],
                seq: 9,
                hash: [0x19; 32],
            },
            crate::integrity::Seen {
                device: fp,
                seq: body.seq,
                hash: checkpoint_hash(&body_bytes),
            },
        ],
    };
    let mut pins = pins;
    pins.devices.sort_by_key(|d| d.device);
    let pins_bytes = pins.encode()?;
    let pin_devices: Vec<Value> = pins
        .devices
        .iter()
        .map(|d| json!({"device": h(&d.device), "seq": d.seq, "hash": h(&d.hash)}))
        .collect();

    Ok(json!({
        "description": "Device checkpoints (formats.md §14), exported pins (§14.5), signed fs headers (§12.1), event chains (§5.1), tree states (fs.md §9.1). fs from keys.json fs_epoch0; device and user as in signatures.json. hlc values are decimal strings (they exceed 2^53).",
        "checkpoint": {
            "device_rng_seed": "device",
            "device_public": h(&dev.public().encode()),
            "device_fingerprint": h(&fp),
            "body": h(&body_bytes),
            "hash": h(&checkpoint_hash(&body_bytes)),
            "signed": h(&signed),
            "seal_rng_seed": "ck-seal",
            "sealed": h(&sealed),
        },
        "signed_header": {
            "user_rng_seed": "user",
            "user_public": h(&admin.public().encode()),
            "header": h(&plain),
            "v1": {"msg": h(&v1.msg()), "hash": h(&v1.hash()), "signed": h(&v1.encode())},
            "v2": {"msg": h(&v2.msg()), "hash": h(&v2.hash()), "signed": h(&v2.encode())},
        },
        "event_chain": {"chain_id": h(&[0x0C; 12]), "events": events},
        "pins": {
            "fs": pins.fs,
            "acl": {"version": pins.acl.version, "hash": h(&pins.acl.hash)},
            "header": {"version": pins.header.version, "hash": h(&pins.header.hash)},
            "devices": pin_devices,
            "bytes": h(&pins_bytes),
        },
        "tree_state": {
            "nodes": leaves,
            "empty": h(&empty),
            "first": h(&one),
            "all": h(&three),
            "without_second": h(&removed),
        },
    }))
}

/// The plaintext of block `i` in `blk.json`: `"block <i> "` repeated to 4,096 bytes.
pub fn fixture_block(i: u64) -> Vec<u8> {
    format!("block {i} ")
        .into_bytes()
        .into_iter()
        .cycle()
        .take(crate::blk::BLOCK_SIZE)
        .collect()
}

fn blk_vectors() -> Result<Value> {
    use crate::blk::{self, RootRecord, VolumeKeys};
    use std::collections::BTreeMap;
    let fsk = fixture_fs();
    let keys = VolumeKeys::new(&fsk, b"disk");
    let blocks = 20_000u64;
    let writer = fixture_device().public().fingerprint();

    let mut rng = DetRng::new("blk-seal");
    let mut leaves = BTreeMap::new();
    let mut stored = Vec::new();
    for i in [0u64, 1, 16_500] {
        let key = keys.block(i);
        let plain = fixture_block(i);
        let sealed = seal::seal_value(&fsk, &key, &plain, &mut rng)?;
        let l = blk::leaf(i, &sealed);
        leaves.insert(i, l);
        stored.push(json!({
            "index": i, "key": h(&key), "plaintext": h(&plain),
            "sealed": h(&sealed), "leaf": h(&l),
        }));
    }
    let t = blk::tree(blocks, &leaves);
    let nodes: Vec<Value> = t
        .nodes
        .iter()
        .map(|((l, j), n)| {
            let slots: Vec<Value> = n
                .iter()
                .enumerate()
                .filter(|(_, c)| **c != blk::ZERO)
                .map(|(k, c)| json!([k, h(c)]))
                .collect();
            json!({
                "level": l, "index": j, "key": h(&keys.node(*l, *j)),
                "slots": slots, "hash": h(&blk::node_hash(*l, *j, n)),
            })
        })
        .collect();
    let r1 = RootRecord {
        seq: 1,
        prev: [0; 32],
        blocks,
        root: blk::ZERO,
        writer,
        hlc: fs::hlc(1_790_000_000_000, 0),
    };
    let r2 = RootRecord {
        seq: 2,
        prev: r1.hash(),
        root: t.root,
        hlc: fs::hlc(1_790_000_000_500, 1),
        ..r1.clone()
    };
    let rec = |r: &RootRecord| {
        json!({
            "seq": r.seq, "prev": h(&r.prev), "blocks": r.blocks, "root": h(&r.root),
            "writer": h(&r.writer), "hlc": r.hlc.to_string(),
            "cbor": h(&r.encode()), "hash": h(&r.hash()),
        })
    };
    Ok(json!({
        "description": "Block volumes (blk.md): volume \"disk\" of 20,000 blocks (depth 3) in the fs of keys.json fs_epoch0; blocks sealed as kind 1 with DetRng(\"blk-seal\"), in this order; nodes list their non-zero slots as [slot, hash]; root records seq 1 (empty) and 2 (the three blocks), writer the fixture device of signatures.json. hlc values are decimal strings.",
        "volume": "disk",
        "blocks": blocks,
        "depth": blk::depth(blocks),
        "vol_id": h(&keys.vol_id()),
        "root_key": h(&keys.root()),
        "lease": h(&keys.lease()),
        "stored_blocks": stored,
        "nodes": nodes,
        "root": h(&t.root),
        "records": [rec(&r1), rec(&r2)],
    }))
}

fn share_vectors() -> Result<Value> {
    use crate::share::{self, Content, Part, ShareKeys};
    let secret = [0x5A; 32];
    let keys = ShareKeys::derive(&secret);
    let meta = |t, name: &str| fs::NodeMeta {
        node_type: t,
        name: name.into(),
        mode: 0o644,
        mtime_ms: 1_700_000_000_000,
        xattrs: vec![],
    };
    let file_key = fs::FileKey {
        key_epoch: 0,
        key: [0x11; 32],
    };
    let parts = [
        Part {
            path: "photos".into(),
            meta: meta(fs::NodeType::Dir, "photos"),
            content: Content::None,
        },
        Part {
            path: "photos/a.txt".into(),
            meta: meta(fs::NodeType::File, "a.txt"),
            content: Content::Snapshot(fs::AnyManifest::V2(fs::ManifestV2 {
                size: 5,
                chunk_size: 65_280,
                n: 1,
                file_key: Some(file_key),
                body: fs::Body::Inline(vec![[0x22; 16]]),
            })),
        },
        Part {
            path: "photos/b.txt".into(),
            meta: meta(fs::NodeType::File, "b.txt"),
            content: Content::Live {
                tree: [0; 16],
                node: [0x33; 16],
                file_key,
            },
        },
    ];
    let n = parts.len() as u32;
    let mut out = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        let seed = format!("share-{i}");
        let sealed = share::seal_part(&keys, 7, i as u32, n, p, &mut DetRng::new(&seed))?;
        out.push(json!({"index": i, "rng_seed": seed, "plaintext": h(&p.encode()?), "sealed": h(&sealed)}));
    }
    Ok(json!({
        "description": "A share link (formats.md §15): its secret S, token T and key K, and the three parts of a share of fs 7 (a directory, a snapshot, a live file). Nonces come from DetRng(seed).",
        "secret": h(&secret),
        "token": h(&keys.token),
        "key": h(&*kdf(labels::SHARE_KEY, &secret, &[])),
        "fs": 7,
        "n": n,
        "parts": out,
    }))
}

fn recovery_vectors() -> Result<Value> {
    use crate::recovery::RecoveryKey;
    let r = [0xA5; 32];
    let k = RecoveryKey::from_bytes(&r);
    let seed = [0x42; 32];
    let user = SigningIdentity::from_seed(&seed);
    let user_fp = user.public().fingerprint();
    let sealed = k.seal_identity(&user, &mut DetRng::new("recovery"))?;
    let challenge = [0x07; 32];
    let origin = "https://zen.example";
    Ok(json!({
        "description": "An account recovery key (formats.md §7.7): R, its code, the recovery device (secret, public key, fingerprint) and the member identity seed sealed for user_fp; the nonce comes from DetRng(rng_seed). session_sig signs lp(challenge) || lp(origin) with purpose zen/v1/sig/recovery-session (deterministic: Ed25519 and ML-DSA-65 as in signatures.json).",
        "r": h(&r),
        "code": k.code(),
        "check": h(&blake3::derive_key(labels::RECOVERY_CODE, &r)[..3]),
        "device_secret": h(&*kdf(labels::RECOVERY_DEVICE, &r, &[])),
        "device_public": h(&k.device().public().encode()),
        "device_fp": h(&k.device_fp()),
        "seal_key": h(&*kdf(labels::RECOVERY_SEAL, &r, &[])),
        "identity_seed": h(&seed),
        "user_fp": h(&user_fp),
        "rng_seed": "recovery",
        "sealed": h(&sealed),
        "challenge": h(&challenge),
        "origin": origin,
        "session_sig": h(&k.sign_session(&challenge, origin)?),
    }))
}
