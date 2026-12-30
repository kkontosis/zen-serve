//! API token scopes (spec/auth.md §9.1): what a token may do, within its
//! member's rights in the signed ACL. A scope only narrows: the caller's
//! effective rights are the ACL's AND the scope's.

use crate::acl::{R_APPEND, R_CONSUME, R_READ, R_WRITE};
use crate::error::*;
use crate::ids::check_prefix;
use crate::state::Shared;
use zen_proto::TokenScope;

/// Max grants in a scope.
pub const MAX_GRANTS: usize = 64;

/// A scope, parsed for enforcement: rights as bitmasks.
#[derive(Debug, Default)]
pub struct Scope {
    fs: Vec<(u32, u8)>,
    topics: Vec<(u32, Vec<u8>, u8)>,
    /// Whether the token keeps its member's admin right.
    pub admin: bool,
}

fn fs_bit(r: &str) -> Option<u8> {
    match r {
        "read" => Some(R_READ),
        "write" => Some(R_WRITE),
        _ => None,
    }
}

fn topic_bit(r: &str) -> Option<u8> {
    match r {
        "read" => Some(R_READ),
        "append" => Some(R_APPEND),
        "consume" => Some(R_CONSUME),
        _ => None,
    }
}

impl Scope {
    /// Validate a scope at issue (api.md §3.8): 400 for anything this
    /// server wouldn't enforce as written.
    pub fn validate(st: &Shared, s: &TokenScope) -> ApiResult<()> {
        if s.grants.len() > MAX_GRANTS {
            return Err(bad_request(format!(
                "a scope has at most {MAX_GRANTS} grants"
            )));
        }
        for g in &s.grants {
            if !st.cfg.has_fs(g.fs) {
                return Err(bad_request(format!("scope: unknown fs {}", g.fs)));
            }
            if g.rights.is_empty() {
                return Err(bad_request("scope: a grant needs rights"));
            }
            let bit = match &g.topic {
                Some(t) => {
                    check_prefix(t)?;
                    topic_bit
                }
                None => fs_bit,
            };
            if let Some(r) = g.rights.iter().find(|r| bit(r).is_none()) {
                return Err(bad_request(format!("scope: unknown right {r:?}")));
            }
        }
        Ok(())
    }

    /// Parse a stored scope. Unknown rights give nothing.
    pub fn parse(s: &TokenScope) -> Self {
        let mut out = Scope {
            admin: s.admin,
            ..Default::default()
        };
        for g in &s.grants {
            match &g.topic {
                None => {
                    let bits = g
                        .rights
                        .iter()
                        .filter_map(|r| fs_bit(r))
                        .fold(0, |a, b| a | b);
                    out.fs.push((g.fs, bits));
                }
                Some(t) => {
                    let bits = g
                        .rights
                        .iter()
                        .filter_map(|r| topic_bit(r))
                        .fold(0, |a, b| a | b);
                    out.topics.push((g.fs, t.clone(), bits));
                }
            }
        }
        out
    }

    /// The fs rights the scope allows on `fs`.
    pub fn fs_mask(&self, fs: u32) -> u8 {
        self.fs
            .iter()
            .filter(|(f, _)| *f == fs)
            .fold(0, |a, (_, b)| a | b)
    }

    /// The topic rights the scope allows on `topic` of `fs`.
    pub fn topic_mask(&self, fs: u32, topic: &[u8]) -> u8 {
        self.topics
            .iter()
            .filter(|(f, p, _)| *f == fs && topic.starts_with(p))
            .fold(0, |a, (_, _, b)| a | b)
    }

    /// Whether the scope has a topic grant on `fs`.
    pub fn has_topics(&self, fs: u32) -> bool {
        self.topics.iter().any(|(f, _, b)| *f == fs && *b != 0)
    }
}
