//! Removing a member (spec/auth.md §14): the ACL change, then a key
//! rotation of each fs that keeps only the remaining members' devices.

use crate::acl::AclVersion;
use crate::error::{Error, Result};
use crate::fs::UnlockedFs;
use crate::session::Session;
use std::collections::{HashMap, HashSet};
use zen_core::keys::FsKeys;
use zen_core::keyslot::{self, SLOT_DEVICE, SLOT_OPAQUE_EXPORT, SLOT_WEBAUTHN_PRF};
use zen_core::rng::OsRng;
use zen_core::sig::{DevicePublic, PublicIdentity, SigningIdentity, verify_device_cert};
use zen_proto::{ByteBuf, Credentials, CredentialsList, DeviceList, DevicesGet};

/// A keyslot as [`Session::remove_member`] sorted it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotReport {
    /// Its type (`keyslot::SLOT_*`).
    pub slot_type: u8,
    /// Its id.
    pub slot_id: [u8; 16],
    /// The device a device slot wraps to (its fingerprint).
    pub device: Option<[u8; 32]>,
    /// The credential a PRF or OPAQUE slot opens with.
    pub credential: Option<[u8; 32]>,
}

/// One rotated fs.
pub struct RotationReport {
    /// The fs id.
    pub fs: u32,
    /// The new epoch.
    pub epoch: u32,
    /// Device slots of remaining members, made again for the new epoch.
    pub kept: Vec<SlotReport>,
    /// The member's slots, and device slots no remaining member vouches for.
    pub dropped: Vec<SlotReport>,
    /// Slots only their holders can make again.
    pub lost: Vec<SlotReport>,
    /// The fs unlocked at the new epoch.
    pub unlocked: UnlockedFs,
}

/// What [`Session::remove_member`] did.
pub struct RemoveMemberReport {
    /// The new ACL head.
    pub acl: AclVersion,
    /// The rotated fs, in the order given.
    pub rotated: Vec<RotationReport>,
    /// The fs the member had grants on that weren't rotated.
    pub unrotated: Vec<u32>,
}

/// Extra slots for each new epoch: `(fs id, its new keys) → slots`.
pub type ExtraSlots<'a> = &'a mut dyn FnMut(u32, &FsKeys) -> Result<Vec<Vec<u8>>>;

impl Session {
    /// Remove member `user` (a user fingerprint) and rotate each fs in
    /// `fs`, each unlocked by the caller at its current epoch (auth.md §14).
    /// `signer` is an admin's identity, for the ACL change; the session
    /// also needs it as its identity if a header is signed. The handles in
    /// `fs` are stale afterwards: use each report's `unlocked`.
    pub async fn remove_member(
        &self,
        user: &[u8],
        signer: &SigningIdentity,
        fs: &[&UnlockedFs],
        mut extra: Option<ExtraSlots<'_>>,
    ) -> Result<RemoveMemberReport> {
        if signer.public().fingerprint()[..] == *user {
            return Err(Error::local("self", "a member can't remove themselves"));
        }
        let head = self.acl().head().await?;
        if head.member(user).is_none() {
            return Err(Error::local("not_found", "not a member of the head ACL"));
        }
        // What names the member, read while they are still one.
        let creds: Credentials = self
            .call(
                "/v1/auth/credentials/list",
                &CredentialsList {
                    user: Some(user.to_vec()),
                },
            )
            .await?;
        let credentials: HashSet<Vec<u8>> = creds.credentials.into_iter().map(|c| c.id).collect();
        let granted: HashSet<u32> = head
            .doc
            .grants
            .iter()
            .filter(|g| g.subject[..] == *user)
            .map(|g| g.fs)
            .collect();

        let acl = self
            .acl()
            .update(signer, |doc| {
                doc.members.retain(|m| {
                    !PublicIdentity::decode_user(&m.identity)
                        .is_ok_and(|p| p.fingerprint()[..] == *user)
                });
                doc.grants.retain(|g| g.subject[..] != *user);
                doc.admins.retain(|a| a[..] != *user);
            })
            .await?;

        let mut rotated = Vec::with_capacity(fs.len());
        for u in fs {
            rotated.push(
                self.rotate_without(u, &acl, &credentials, &mut extra)
                    .await?,
            );
        }
        let done: HashSet<u32> = fs.iter().map(|u| u.id()).collect();
        let mut unrotated: Vec<u32> = granted.difference(&done).copied().collect();
        unrotated.sort_unstable();
        Ok(RemoveMemberReport {
            acl,
            rotated,
            unrotated,
        })
    }

    async fn rotate_without(
        &self,
        u: &UnlockedFs,
        acl: &AclVersion,
        credentials: &HashSet<Vec<u8>>,
        extra: &mut Option<ExtraSlots<'_>>,
    ) -> Result<RotationReport> {
        for attempt in 1.. {
            // The devices of the header as read now; the rotation reads it
            // again, and a device slot added in between means another try.
            let stored = u
                .fs()
                .header()
                .await?
                .ok_or_else(|| Error::local("not_found", "the header is gone"))?;
            let recipients: Vec<[u8; 32]> = stored
                .header
                .slots
                .iter()
                .filter(|s| keyslot::slot_info(s).is_ok_and(|i| i.slot_type == SLOT_DEVICE))
                .map(|s| keyslot::device_recipient(s))
                .collect::<std::result::Result<_, _>>()?;
            let devices = self.remaining_devices(acl, &recipients).await?;
            let pubs: Vec<DevicePublic> = devices.values().cloned().collect();
            let kems: HashMap<[u8; 32], _> = pubs
                .iter()
                .map(|d| d.fingerprint())
                .zip(self.device_kems(&pubs).await?)
                .collect();
            let seen: HashSet<[u8; 32]> = recipients.into_iter().collect();

            let mut report = (Vec::new(), Vec::new(), Vec::new());
            let fs_id = u.id();
            let result = u
                .rotate_with(|keys, old| {
                    let (mut kept, mut dropped, mut lost) = (Vec::new(), Vec::new(), Vec::new());
                    let mut slots = Vec::new();
                    for slot in old {
                        let info = keyslot::slot_info(slot)?;
                        let mut s = SlotReport {
                            slot_type: info.slot_type,
                            slot_id: info.slot_id,
                            device: None,
                            credential: None,
                        };
                        if info.slot_type == SLOT_DEVICE {
                            let fp = keyslot::device_recipient(slot)?;
                            if !seen.contains(&fp) {
                                return Err(Error::local(
                                    "header_changed",
                                    "a device slot was added",
                                ));
                            }
                            s.device = Some(fp);
                            // The new head no longer holds the member, so
                            // nothing vouches for their devices.
                            match devices.get(&fp) {
                                Some(d) => {
                                    slots.push(keyslot::create_device(
                                        keys, d, &kems[&fp], &mut OsRng,
                                    )?);
                                    kept.push(s);
                                }
                                None => dropped.push(s),
                            }
                            continue;
                        }
                        if info.slot_type == SLOT_WEBAUTHN_PRF {
                            s.credential = Some(keyslot::webauthn_prf_params(slot)?.0);
                        }
                        if info.slot_type == SLOT_OPAQUE_EXPORT {
                            s.credential = Some(keyslot::opaque_export_credential(slot)?);
                        }
                        match s.credential {
                            Some(c) if credentials.contains(&c[..]) => dropped.push(s),
                            _ => lost.push(s),
                        }
                    }
                    if let Some(f) = extra.as_mut() {
                        slots.extend(f(fs_id, keys)?);
                    }
                    report = (kept, dropped, lost);
                    Ok(slots)
                })
                .await;
            match result {
                Ok(unlocked) => {
                    let (kept, dropped, lost) = report;
                    return Ok(RotationReport {
                        fs: fs_id,
                        epoch: unlocked.keys().epoch,
                        kept,
                        dropped,
                        lost,
                        unlocked,
                    });
                }
                Err(e) if e.is("header_changed") && attempt < 3 => continue,
                Err(e) => return Err(e),
            }
        }
        unreachable!()
    }

    /// The public keys of the devices in `fps` that a member of `acl`
    /// vouches for: by a certificate in their ACL entry, or by a registered
    /// certificate that verifies against their identity.
    async fn remaining_devices(
        &self,
        acl: &AclVersion,
        fps: &[[u8; 32]],
    ) -> Result<HashMap<[u8; 32], DevicePublic>> {
        let wanted: HashSet<[u8; 32]> = fps.iter().copied().collect();
        let mut out = HashMap::new();
        for m in &acl.doc.members {
            let id = PublicIdentity::decode_user(&m.identity)?;
            for cert in &m.devices {
                let (d, _) = verify_device_cert(&id, cert)?;
                if wanted.contains(&d.fingerprint()) {
                    out.insert(d.fingerprint(), d);
                }
            }
        }
        let rest: Vec<[u8; 32]> = wanted
            .into_iter()
            .filter(|f| !out.contains_key(f))
            .collect();
        for chunk in rest.chunks(64) {
            let got: DeviceList = self
                .call(
                    "/v1/devices/get",
                    &DevicesGet {
                        devices: chunk.iter().map(|f| ByteBuf::from(f.to_vec())).collect(),
                    },
                )
                .await?;
            for info in got.devices {
                let Some(m) = acl.member(&info.user) else {
                    continue;
                };
                let Ok(id) = PublicIdentity::decode_user(&m.identity) else {
                    continue;
                };
                let Ok((d, _)) = verify_device_cert(&id, &info.cert) else {
                    continue;
                };
                // The certificate must name the device the slot wraps to.
                if d.fingerprint()[..] == info.device[..] {
                    out.insert(d.fingerprint(), d);
                }
            }
        }
        Ok(out)
    }
}
