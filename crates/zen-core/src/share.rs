//! Share links (spec/formats.md §15, auth.md §15): the link secret S, the
//! token T the server sees, the share key K, and the sealed share parts.
//!
//! ```text
//! T = KDF("zen/v1/share-token", S, "")
//! K = KDF("zen/v1/share-key",   S, "")
//! part = u8 1 ‖ lp(path) ‖ lp(meta) ‖ u8 content ‖ body
//!   content 0: empty   1: lp(manifest)   2: tree ‖ node ‖ u32 key_epoch ‖ file_key
//! sealed: kind 12 under K, key_epoch 0, AAD context u32(fs) ‖ u32(i) ‖ u32(n)
//! ```

use crate::encoding::{Reader, lp};
use crate::fs::{AnyManifest, FileKey, Id, NodeMeta, NodeType, check_name};
use crate::kdf::{Key32, kdf};
use crate::labels;
use crate::rng::Rng;
use crate::seal::{self, Aad, Kind};
use crate::{Error, Result};

/// The most parts a share has.
pub const MAX_PARTS: u32 = 1_000;

/// The two keys of a link secret.
pub struct ShareKeys {
    /// T: the share credential's token, sent to the server.
    pub token: [u8; 32],
    key: Key32,
}

impl ShareKeys {
    /// Derive T and K from the link secret S.
    pub fn derive(secret: &[u8; 32]) -> Self {
        ShareKeys {
            token: *kdf(labels::SHARE_TOKEN, secret, &[]),
            key: kdf(labels::SHARE_KEY, secret, &[]),
        }
    }
}

/// What a part carries besides the meta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// Nothing: a directory, an empty file or a symlink.
    None,
    /// A snapshot: the shared version's manifest (version 2 or 3, with a file key).
    Snapshot(AnyManifest),
    /// A live file: its node and the file key of its newest version.
    Live {
        /// The tree.
        tree: Id,
        /// The node.
        node: Id,
        /// The file key and its epoch.
        file_key: FileKey,
    },
}

/// The plaintext of a share part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// The entry's path in the share, its names joined by `/`.
    pub path: String,
    /// The node's meta when it was shared.
    pub meta: NodeMeta,
    /// The content.
    pub content: Content,
}

impl Part {
    fn check(&self) -> Result<()> {
        let mut last = "";
        for name in self.path.split('/') {
            check_name(name)?;
            last = name;
        }
        if last != self.meta.name {
            return Err(Error::Param);
        }
        match &self.content {
            Content::None => Ok(()),
            _ if self.meta.node_type != NodeType::File => Err(Error::Param),
            Content::Snapshot(m) => match m {
                AnyManifest::V2(m) if m.file_key.is_some() => Ok(()),
                AnyManifest::V3(m) if m.file_key.is_some() => Ok(()),
                _ => Err(Error::Param),
            },
            Content::Live { .. } => Ok(()),
        }
    }

    /// Encode (formats.md §15).
    pub fn encode(&self) -> Result<Vec<u8>> {
        self.check()?;
        let mut out = vec![1];
        lp(&mut out, self.path.as_bytes());
        lp(&mut out, &self.meta.encode()?);
        match &self.content {
            Content::None => out.push(0),
            Content::Snapshot(m) => {
                out.push(1);
                lp(&mut out, &m.encode());
            }
            Content::Live {
                tree,
                node,
                file_key,
            } => {
                out.push(2);
                out.extend_from_slice(tree);
                out.extend_from_slice(node);
                out.extend_from_slice(&file_key.key_epoch.to_be_bytes());
                out.extend_from_slice(&file_key.key);
            }
        }
        Ok(out)
    }

    /// Decode, with every check of formats.md §15.
    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let mut r = Reader::new(bytes);
        if r.u8()? != 1 {
            return Err(Error::Format);
        }
        let path = String::from_utf8(r.lp()?.to_vec()).map_err(|_| Error::Format)?;
        let meta = NodeMeta::decode(r.lp()?)?;
        let content = match r.u8()? {
            0 => Content::None,
            1 => Content::Snapshot(AnyManifest::decode(r.lp()?)?),
            2 => Content::Live {
                tree: r.array()?,
                node: r.array()?,
                file_key: FileKey {
                    key_epoch: r.u32()?,
                    key: r.array()?,
                },
            },
            _ => return Err(Error::Format),
        };
        r.finish()?;
        let part = Part {
            path,
            meta,
            content,
        };
        part.check().map_err(|_| Error::Format)?;
        Ok(part)
    }
}

fn aad(fs_id: u32, i: u32, n: u32) -> Result<Aad> {
    if n == 0 || n > MAX_PARTS || i >= n {
        return Err(Error::Param);
    }
    let mut ctx = Vec::with_capacity(12);
    ctx.extend_from_slice(&fs_id.to_be_bytes());
    ctx.extend_from_slice(&i.to_be_bytes());
    ctx.extend_from_slice(&n.to_be_bytes());
    Ok(Aad {
        label: labels::AAD_SHARE,
        ctx,
    })
}

/// Seal part `i` of `n` of a share of fs `fs_id`.
pub fn seal_part(
    keys: &ShareKeys,
    fs_id: u32,
    i: u32,
    n: u32,
    part: &Part,
    rng: &mut dyn Rng,
) -> Result<Vec<u8>> {
    seal::seal(
        Kind::SharePart,
        0,
        &keys.key,
        &aad(fs_id, i, n)?,
        &part.encode()?,
        rng,
    )
}

/// Open part `i` of `n` of a share of fs `fs_id`.
pub fn open_part(keys: &ShareKeys, fs_id: u32, i: u32, n: u32, sealed: &[u8]) -> Result<Part> {
    let (epoch, pt) = seal::open(Kind::SharePart, &keys.key, &aad(fs_id, i, n)?, sealed)?;
    if epoch != 0 {
        return Err(Error::Decrypt);
    }
    Part::decode(&pt)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::{Body, ManifestV2};
    use crate::rng::DetRng;

    fn meta(t: NodeType, name: &str) -> NodeMeta {
        NodeMeta {
            node_type: t,
            name: name.into(),
            mode: 0o644,
            mtime_ms: 1,
            xattrs: vec![],
        }
    }

    fn manifest(key: Option<FileKey>) -> AnyManifest {
        AnyManifest::V2(ManifestV2 {
            size: 3,
            chunk_size: 65_280,
            n: 1,
            file_key: key,
            body: Body::Inline(vec![[5; 16]]),
        })
    }

    fn fk() -> FileKey {
        FileKey {
            key_epoch: 2,
            key: [9; 32],
        }
    }

    #[test]
    fn parts_round_trip_and_bind_their_place() {
        let keys = ShareKeys::derive(&[1; 32]);
        let mut rng = DetRng::new("share");
        let parts = [
            Part {
                path: "docs".into(),
                meta: meta(NodeType::Dir, "docs"),
                content: Content::None,
            },
            Part {
                path: "docs/a.txt".into(),
                meta: meta(NodeType::File, "a.txt"),
                content: Content::Snapshot(manifest(Some(fk()))),
            },
            Part {
                path: "b.txt".into(),
                meta: meta(NodeType::File, "b.txt"),
                content: Content::Live {
                    tree: [0; 16],
                    node: [4; 16],
                    file_key: fk(),
                },
            },
        ];
        for (i, p) in parts.iter().enumerate() {
            let s = seal_part(&keys, 7, i as u32, 3, p, &mut rng).unwrap();
            assert_eq!(open_part(&keys, 7, i as u32, 3, &s).unwrap(), *p);
            // Another index, count, fs or link: refused.
            assert!(open_part(&keys, 7, (i as u32 + 1) % 3, 3, &s).is_err());
            assert!(open_part(&keys, 7, i as u32, 4, &s).is_err());
            assert!(open_part(&keys, 8, i as u32, 3, &s).is_err());
            assert!(open_part(&ShareKeys::derive(&[2; 32]), 7, i as u32, 3, &s).is_err());
        }
        assert_ne!(keys.token, *keys.key);
    }

    #[test]
    fn bad_parts_are_refused() {
        let bad = [
            // The name differs from the path's last element.
            Part {
                path: "x/b.txt".into(),
                meta: meta(NodeType::File, "a.txt"),
                content: Content::None,
            },
            // An empty name in the path.
            Part {
                path: "x//a.txt".into(),
                meta: meta(NodeType::File, "a.txt"),
                content: Content::None,
            },
            // Content on a directory.
            Part {
                path: "d".into(),
                meta: meta(NodeType::Dir, "d"),
                content: Content::Snapshot(manifest(Some(fk()))),
            },
            // A manifest under the fs keys.
            Part {
                path: "a".into(),
                meta: meta(NodeType::File, "a"),
                content: Content::Snapshot(manifest(None)),
            },
        ];
        for p in bad {
            assert!(p.encode().is_err(), "{p:?}");
        }
        let good = Part {
            path: "a".into(),
            meta: meta(NodeType::File, "a"),
            content: Content::None,
        }
        .encode()
        .unwrap();
        let mut trailing = good.clone();
        trailing.push(0);
        assert!(Part::decode(&trailing).is_err());
        let mut version = good.clone();
        version[0] = 2;
        assert!(Part::decode(&version).is_err());
        let keys = ShareKeys::derive(&[1; 32]);
        let mut rng = DetRng::new("share");
        let p = Part::decode(&good).unwrap();
        assert!(seal_part(&keys, 7, 3, 3, &p, &mut rng).is_err());
        assert!(seal_part(&keys, 7, 0, MAX_PARTS + 1, &p, &mut rng).is_err());
    }
}
