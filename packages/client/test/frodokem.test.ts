// FrodoKEM beside X-Wing for device keyslots (formats.md §6, §7.6, §12.2;
// api.md §3.2, §15.2): a device publishes its key, slots wrap to it, and a
// slot opens only with its extra, which the server keeps beside the header.
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import {
  bytes,
  fullGrants,
  member,
  memoryLocalStore,
  type Session,
  sealedStore,
  type UnlockedFs,
  ZenError,
  zw,
} from '../src/index.js';
import { testUser } from '../src/testing/index.js';
import { type World, world } from './helpers.js';

let w: World;
let ufs: UnlockedFs;
const bob = () => testUser(2);
beforeAll(async () => {
  w = await world();
  ufs = await w.session
    .fs(1)
    .init((k) => [zw.createDeviceSlot(k, w.admin.device.devicePublic, w.admin.device.frodoPublic)]);
  await ufs.kv.set(['probe'], bytes.utf8('hello'));
  const b = bob();
  await w.session.acl.update(w.admin.identity, (doc) => {
    doc.members.push(member(b.identity, [b.cert]));
    doc.grants.push(...fullGrants(1, b.fp));
  });
});
afterAll(() => w?.server.stop());

const probe = async (u: UnlockedFs) => bytes.fromUtf8((await u.kv.get(['probe']))!);

/** Rewrite the `extras` of each header get, as a lying server would. */
function extrasServed(s: Session, f: (extras: Uint8Array[]) => Uint8Array[]): () => void {
  const orig = s.call.bind(s);
  s.call = (async (path: string, enc: unknown, dec: unknown, req: unknown) => {
    const r = await (orig as (...a: unknown[]) => Promise<unknown>)(path, enc, dec, req);
    if (path !== '/v1/fs/header/get') return r;
    const h = r as { extras?: Uint8Array[] };
    return { ...h, extras: f(h.extras ?? []) };
  }) as Session['call'];
  return () => (s.call = orig);
}

describe('device keyslots with FrodoKEM', () => {
  it('a device publishes its key at its first sign-in, and then gets a slot', async () => {
    const b = bob();
    // Never signed in: nothing to wrap to.
    await expect(ufs.addDevice(b.device.devicePublic)).rejects.toMatchObject({ code: 'no_kem' });
    const sb = await w.client.signInDevice(b);
    const [kem] = await w.session.deviceKems([b.device.devicePublic]);
    expect(bytes.equal(kem!, b.device.frodoPublic)).toBe(true);
    expect(kem!.length).toBe(15632);
    // Another device's key is refused: the device public names its own.
    await expect(ufs.addDevice(b.device.devicePublic, w.admin.device.frodoPublic)).rejects.toThrow(
      'param',
    );
    await ufs.addDevice(b.device.devicePublic);
    const ub = await sb.fs(1).unlock({ device: b.device });
    expect(await probe(ub)).toBe('hello');
    ub.close();
    // The stored header holds the slots without their extras.
    const h = (await w.session.fs(1).header())!;
    const devices = h.header.slots().filter((s) => zw.slotInfo(s).slotType === 3);
    expect(devices.length).toBe(2);
    for (const s of devices) {
      expect(zw.deviceSlotHasExtra(s)).toBe(false);
      expect(s.length).toBe(1316);
    }
    h.header.free();
  });

  it('an enrolled device publishes its key at enrollment', async () => {
    const { device, fp } = await w.session.enrollDevice(w.admin.identity);
    const [kem] = await w.session.deviceKems([device.device.devicePublic]);
    expect(bytes.equal(kem!, device.device.frodoPublic)).toBe(true);
    await ufs.addDevice(device.device.devicePublic);
    // It isn't in the ACL, so it can't sign in; the admin's session opens
    // the slot with the device's secret.
    const u = await w.session.fs(1).unlock({ device: device.device });
    expect(await probe(u)).toBe('hello');
    expect(bytes.equal(zw.fingerprint(device.device.devicePublic), fp)).toBe(true);
    u.close();
    device.device.free();
  });

  it('a withheld extra is a clear error, and a tampered one opens nothing', async () => {
    const how = { device: w.admin.device };
    let restore = extrasServed(w.session, () => []);
    try {
      await expect(w.session.fs(1).unlock(how)).rejects.toMatchObject({ code: 'no_extra' });
    } finally {
      restore();
    }
    restore = extrasServed(w.session, (xs) =>
      xs.map((x) => {
        const y = x.slice();
        y[100] = y[100]! ^ 1;
        return y;
      }),
    );
    try {
      // A tampered extra hashes to another fp, so no slot takes it.
      await expect(w.session.fs(1).unlock(how)).rejects.toMatchObject({ code: 'no_extra' });
    } finally {
      restore();
    }
    const u = await w.session.fs(1).unlock(how);
    expect(await probe(u)).toBe('hello');
    u.close();
  });

  it('the offline copy keeps the device extras', async () => {
    const local = sealedStore(memoryLocalStore());
    const how = { device: w.admin.device };
    (await w.session.fs(1).unlock(how, { local })).close();
    const orig = w.session.call.bind(w.session);
    w.session.call = (async () => {
      throw new ZenError(0, 'network', 'offline (test)');
    }) as Session['call'];
    try {
      const u = await w.session.fs(1).unlock(how, { local });
      expect(u.keys.fsId).toBe(1);
      u.close();
    } finally {
      w.session.call = orig;
    }
  });
});
