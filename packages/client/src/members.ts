// Removing a member: the ACL change, then a key rotation of each fs
// (spec/auth.md §14).
import type { FsKeys, SigningIdentity } from '@zen/wasm';
import type { AclVersion } from './acl.js';
import { equal, hex as toHex } from './bytes.js';
import { ZenError } from './errors.js';
import { SlotType, type UnlockedFs } from './fs.js';
import type { Session } from './session.js';
import { zw } from './wasm.js';

/** A keyslot as `removeMember` sorted it. */
export interface SlotReport {
  /** Its type (`SlotType`). */
  type: number;
  slotId: Uint8Array;
  /** The device a device slot wraps to (its fingerprint). */
  device?: Uint8Array;
  /** The credential a PRF or OPAQUE slot opens with. */
  credential?: Uint8Array;
}

/** One rotated fs. */
export interface RotationReport {
  fs: number;
  /** The new epoch. */
  epoch: number;
  /** Device slots of remaining members, made again for the new epoch. */
  kept: SlotReport[];
  /** The member's slots, and device slots no remaining member vouches for. */
  dropped: SlotReport[];
  /** Slots only their holders can make again (passphrase, recovery, others' PRF and OPAQUE). */
  lost: SlotReport[];
  /** The fs unlocked at the new epoch. */
  unlocked: UnlockedFs;
}

export interface RemoveMemberOptions {
  /** An admin's identity, to sign the ACL change. */
  signer: SigningIdentity;
  /** The fs to rotate, each unlocked by the caller at its current epoch. */
  fs: UnlockedFs[];
  /** Extra slots for each new epoch (the admin's own passphrase, say). */
  extraSlots?: (fs: number, keys: FsKeys) => Uint8Array[] | Promise<Uint8Array[]>;
}

export interface RemoveMemberReport {
  acl: AclVersion;
  rotated: RotationReport[];
  /** The fs the member had grants on that weren't rotated. */
  unrotated: number[];
}

/**
 * Remove member `user` (a user fingerprint) and rotate the given fs
 * (auth.md §14). The ACL change comes first, so the member is cut off at
 * once; then each fs gets a new epoch with slots for the remaining members'
 * devices only. The handles in `fs` are stale afterwards: use each
 * report's `unlocked`.
 */
export async function removeMember(
  session: Session,
  user: Uint8Array,
  opts: RemoveMemberOptions,
): Promise<RemoveMemberReport> {
  if (session.userFp && equal(session.userFp, user)) {
    throw new ZenError(0, 'self', "a member can't remove themselves");
  }
  const head = await session.acl.head();
  const leaving = head.doc.members.find((m) => equal(zw.fingerprint(m.identity), user));
  if (!leaving) throw new ZenError(0, 'not_found', 'not a member of the head ACL');

  // What names the member, read while they are still one.
  const credentials = (await session.credentials(user)).map((c) => c.id);
  const granted = new Set(head.doc.grants.filter((g) => equal(g.subject, user)).map((g) => g.fs));

  const acl = await session.acl.update(opts.signer, (doc) => {
    doc.members = doc.members.filter((m) => !equal(zw.fingerprint(m.identity), user));
    doc.grants = doc.grants.filter((g) => !equal(g.subject, user));
    doc.admins = doc.admins.filter((a) => !equal(a, user));
  });

  const rotated: RotationReport[] = [];
  for (const u of opts.fs) {
    rotated.push(await rotateWithout(session, u, acl, credentials, opts.extraSlots));
  }
  const done = new Set(opts.fs.map((u) => u.id));
  return {
    acl,
    rotated,
    unrotated: [...granted].filter((f) => !done.has(f)).sort((a, b) => a - b),
  };
}

async function rotateWithout(
  session: Session,
  u: UnlockedFs,
  acl: AclVersion,
  credentials: Uint8Array[],
  extraSlots: RemoveMemberOptions['extraSlots'],
): Promise<RotationReport> {
  let report: Omit<RotationReport, 'epoch' | 'unlocked'> | undefined;
  const unlocked = await u.rotate(async (keys, old) => {
    // A retried edit sorts the fresh header again.
    const r: Omit<RotationReport, 'epoch' | 'unlocked'> = {
      fs: u.id,
      kept: [],
      dropped: [],
      lost: [],
    };
    const devices = await remainingDevices(
      session,
      acl,
      old.filter((s) => zw.slotInfo(s).slotType === SlotType.device).map(zw.deviceSlotRecipient),
    );
    const keep: Uint8Array[] = [];
    for (const slot of old) {
      const { slotType, slotId } = zw.slotInfo(slot);
      const s: SlotReport = { type: slotType, slotId };
      if (slotType === SlotType.device) {
        s.device = zw.deviceSlotRecipient(slot);
        // The new head no longer holds the member, so nothing vouches for
        // their devices.
        const pub = devices.get(toHex(s.device));
        if (pub) {
          keep.push(pub);
          r.kept.push(s);
        } else {
          r.dropped.push(s);
        }
        continue;
      }
      if (slotType === SlotType.passkeyPrf) s.credential = zw.prfSlotParams(slot).credentialId;
      if (slotType === SlotType.opaqueExport) s.credential = zw.opaqueSlotCredential(slot);
      if (s.credential && credentials.some((c) => equal(c, s.credential!))) r.dropped.push(s);
      else r.lost.push(s);
    }
    const slots: Uint8Array[] = [];
    if (keep.length) {
      const kems = await session.deviceKems(keep);
      for (const [i, d] of keep.entries()) slots.push(zw.createDeviceSlot(keys, d, kems[i]!));
    }
    if (extraSlots) slots.push(...(await extraSlots(u.id, keys)));
    report = r;
    return slots;
  });
  return { ...report!, epoch: unlocked.keys.epoch, unlocked };
}

/**
 * The public keys of the devices in `fps` that a member of `acl` vouches
 * for: by a certificate in their ACL entry, or by a registered certificate
 * that verifies against their identity. Keyed by hex fingerprint.
 */
async function remainingDevices(
  session: Session,
  acl: AclVersion,
  fps: Uint8Array[],
): Promise<Map<string, Uint8Array>> {
  const out = new Map<string, Uint8Array>();
  for (const m of acl.doc.members) {
    for (const cert of m.devices) {
      const pub = zw.verifyDeviceCert(m.identity, cert).devicePublic;
      out.set(toHex(zw.fingerprint(pub)), pub);
    }
  }
  const rest = fps.filter((fp) => !out.has(toHex(fp)));
  for (let i = 0; i < rest.length; i += 64) {
    for (const d of await session.devices(rest.slice(i, i + 64))) {
      const m = acl.doc.members.find((x) => equal(zw.fingerprint(x.identity), d.user));
      if (!m) continue;
      let pub: Uint8Array;
      try {
        pub = zw.verifyDeviceCert(m.identity, d.cert).devicePublic;
      } catch {
        continue;
      }
      // The certificate must name the device the slot wraps to.
      if (equal(zw.fingerprint(pub), d.device)) out.set(toHex(d.device), pub);
    }
  }
  return out;
}
