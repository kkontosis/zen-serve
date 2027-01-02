// Account recovery keys (spec/auth.md §16): lose every device, then sign
// in, open the fs and sign as the member with the code alone.
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import {
  bytes,
  connect,
  fullGrants,
  member,
  type Session,
  type UnlockedFs,
  zw,
} from '../src/index.js';
import { type TestUser, testUser } from '../src/testing/index.js';
import { type World, world } from './helpers.js';

const { equal, hex, utf8 } = bytes;

let w: World;
let bob: TestUser;
let carol: TestUser;
let bobSession: Session;
let carolSession: Session;
let ufs: UnlockedFs;
let aliceCode: string;
let bobCode: string;
let aliceRecoveryFp: Uint8Array;
let bobRecoveryFp: Uint8Array;

/** A client that kept nothing: a new browser, a new machine. */
const fresh = () => connect(w.server.url, { origin: `http://localhost:${w.server.port}` });
const read = async (u: UnlockedFs, k: string) => {
  const v = await u.kv.get([k]);
  return v && bytes.fromUtf8(v);
};

beforeAll(async () => {
  w = await world({ auth: { password_max_failures: 3, password_lockout_secs: 60 } });
  bob = testUser(2);
  carol = testUser(3);
  await w.session.acl.update(w.admin.identity, (doc) => {
    doc.members.push(member(bob.identity, [bob.cert]), member(carol.identity, [carol.cert]));
    doc.admins.push(carol.fp);
    doc.grants.push(...fullGrants(1, bob.fp), ...fullGrants(1, carol.fp));
  });
  bobSession = await w.client.signInDevice(bob);
  carolSession = await w.client.signInDevice(carol);
  const pubs = [w.admin.device.devicePublic, bob.device.devicePublic, carol.device.devicePublic];
  const kems = await w.session.deviceKems(pubs);
  ufs = await w.session.fs(1).init((k) => pubs.map((d, i) => zw.createDeviceSlot(k, d, kems[i]!)));
});
afterAll(() => w?.server.stop());

describe('recovery keys', () => {
  it('an admin recovers with the code alone', async () => {
    await ufs.kv.set(['a'], utf8('written before'));
    const setup = await w.session.setupRecovery({ identity: w.admin.identity, fs: [ufs] });
    aliceCode = setup.code;
    aliceRecoveryFp = setup.fp;
    expect(setup.code).toMatch(/^([0-9A-HJKMNP-TV-Z]{4}-){13}[0-9A-HJKMNP-TV-Z]{4}$/);
    expect(setup.slots).toEqual([1]);
    expect(setup.replaced).toBeUndefined();
    expect(equal(setup.fp, zw.fingerprint(setup.devicePublic))).toBe(true);

    // Every device lost: a new client, nothing kept, and the code typed
    // loosely (lower case, spaces for dashes).
    const c = await fresh();
    const s = await c.signInRecovery(setup.code.toLowerCase().replaceAll('-', ' '));
    expect(s.info?.method).toBe('recovery_key');
    expect(hex(s.userFp!)).toBe(hex(w.admin.fp));
    expect(hex(s.deviceFp!)).toBe(hex(setup.fp));
    // The session holds the member identity, from the sealed seed.
    expect(hex(s.identity!.fingerprint)).toBe(hex(w.admin.fp));
    // The recovery device opens the fs.
    const u = await s.fs(1).unlock();
    expect(await read(u, 'a')).toBe('written before');
    await u.kv.set(['b'], utf8('written after recovery'));
    expect(await read(ufs, 'b')).toBe('written after recovery');
    // It signs as the member: a new device, certified by the recovered
    // identity, verifies against the ACL's.
    const { device, fp } = await s.enrollDevice();
    const doc = (await w.session.acl.head()).doc;
    const mine = doc.members.find((m) => equal(zw.fingerprint(m.identity), w.admin.fp))!;
    const reg = (await w.session.devices([fp]))[0]!;
    expect(hex(zw.verifyDeviceCert(mine.identity, reg.cert).devicePublic)).toBe(
      hex(device.device.devicePublic),
    );
    device.device.free();
    u.close();
  });

  it('a member recovers once an admin adds the slot', async () => {
    const setup = await bobSession.setupRecovery({ identity: bob.identity });
    bobCode = setup.code;
    bobRecoveryFp = setup.fp;
    expect(setup.slots).toEqual([]);
    // No slot yet: the key signs in, but opens nothing.
    const c = await fresh();
    const s = await c.signInRecovery(bobCode);
    await expect(s.fs(1).unlock()).rejects.toMatchObject({ code: 'decrypt' });
    // The admin adds it; the device's FrodoKEM key is on the server.
    await ufs.addDevice(setup.devicePublic);
    const s2 = await (await fresh()).signInRecovery(bobCode);
    expect(hex(s2.identity!.fingerprint)).toBe(hex(bob.fp));
    const u = await s2.fs(1).unlock();
    expect(await read(u, 'a')).toBe('written before');
    u.close();
  });

  it('restores the identity in a session of another method', async () => {
    const id = await w.session.restoreIdentity(aliceCode);
    expect(hex(id.fingerprint)).toBe(hex(w.admin.fp));
    id.free();
    // Another member's code doesn't open this account's seed.
    await expect(w.session.restoreIdentity(bobCode)).rejects.toMatchObject({ code: 'decrypt' });
    await expect(w.session.restoreIdentity('not a code')).rejects.toMatchObject({
      code: 'bad_code',
    });
  });

  it("rotations keep a remaining member's recovery device", async () => {
    const report = await w.session.removeMember(bob.fp, { signer: w.admin.identity, fs: [ufs] });
    const [r] = report.rotated;
    const kept = r!.kept.map((x) => hex(x.device!));
    const dropped = r!.dropped.map((x) => hex(x.device ?? x.credential!));
    expect(kept).toContain(hex(aliceRecoveryFp));
    expect(dropped).toContain(hex(bobRecoveryFp));
    ufs.close();
    ufs = await w.session.fs(1).unlock({ device: w.admin.device });
    await ufs.kv.set(['c'], utf8('new epoch'));
    // Bob's key left with him; alice's opens the new epoch.
    await expect((await fresh()).signInRecovery(bobCode)).rejects.toMatchObject({ status: 401 });
    const s = await (await fresh()).signInRecovery(aliceCode);
    const u = await s.fs(1).unlock();
    expect(await read(u, 'c')).toBe('new epoch');
    u.close();
  });

  it('a removed member loses their recovery key', async () => {
    const cu = await carolSession.fs(1).unlock({ device: carol.device });
    await carolSession.removeMember(w.admin.fp, { signer: carol.identity, fs: [cu] });
    await expect((await fresh()).signInRecovery(aliceCode)).rejects.toMatchObject({
      status: 401,
    });
    cu.close();
  });

  it('refuses mistyped codes and locks out repeated wrong ones', async () => {
    const c = await fresh();
    // A typo is caught before any request.
    const typo = `${aliceCode.slice(0, -1)}${aliceCode.endsWith('0') ? '1' : '0'}`;
    await expect(c.signInRecovery(typo)).rejects.toMatchObject({ code: 'bad_code' });
    // A well-formed code of no account: 401, then 429 once the address
    // has failed too often (3 here).
    const unknown = zw.RecoveryKey.generate();
    const statuses: number[] = [];
    for (let i = 0; i < 5; i++) {
      statuses.push(
        await c.signInRecovery(unknown.code).then(
          () => 200,
          (e) => e.status,
        ),
      );
    }
    unknown.free();
    expect(statuses[0]).toBe(401);
    expect(statuses.at(-1)).toBe(429);
    expect(statuses.every((x) => x === 401 || x === 429)).toBe(true);
  });
});
