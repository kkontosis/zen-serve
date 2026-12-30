// Removing a member (spec/auth.md §14): the ACL change, then a rotation
// that keeps only the remaining members' devices.
import type { FsKeys } from '@zen/wasm';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import {
  bytes,
  chunkId,
  fullGrants,
  member,
  type NewDevice,
  newDevice,
  ROOT,
  type Session,
  Tree,
  type UnlockedFs,
  zw,
} from '../src/index.js';
import { SoftAuthenticator, type TestUser, testUser } from '../src/testing/index.js';
import { type World, world } from './helpers.js';

const { equal, hex } = bytes;
const FLOOR = { m_cost_kib: 65536, t_cost: 1, p_cost: 1 };

let w: World;
let bob: TestUser;
let carol: TestUser;
let carolExtra: NewDevice;
let bobSession: Session;
let carolSession: Session;
let ufs1: UnlockedFs;
let ufs2: UnlockedFs;
let bobOpaque: Uint8Array;
let bobPasskey: Uint8Array;
let adminOpaque: Uint8Array;

beforeAll(async () => {
  w = await world({ auth: { opaque: true } });
  bob = testUser(2);
  carol = testUser(3);
  await w.session.acl.update(w.admin.identity, (doc) => {
    doc.members.push(member(bob.identity, [bob.cert]), member(carol.identity, [carol.cert]));
    doc.grants.push(...fullGrants(1, bob.fp), ...fullGrants(2, bob.fp), ...fullGrants(1, carol.fp));
  });
  // Signing in publishes each device's FrodoKEM key.
  bobSession = await w.client.signInDevice(bob);
  carolSession = await w.client.signInDevice(carol);
  // A device of carol's only in the registry, not in the ACL.
  carolExtra = newDevice();
  await carolSession.approveDevice(carolExtra.devicePublic, carol.identity);
  await carolSession.publishDeviceKem(carolExtra.secret);

  const devices = (k: FsKeys, ...ds: Uint8Array[]) =>
    ds.map((d, i) => zw.createDeviceSlot(k, d, kems[i]!));
  const pubs = [
    w.admin.device.devicePublic,
    bob.device.devicePublic,
    carol.device.devicePublic,
    carolExtra.devicePublic,
  ];
  const kems = await w.session.deviceKems(pubs);
  ufs1 = await w.session
    .fs(1)
    .init((k) => [
      ...devices(k, ...pubs),
      zw.createPassphraseSlot(k, bytes.utf8('shared secret'), FLOOR.m_cost_kib, 1, 1),
      zw.createRecoverySlot(k).slot,
    ]);
  ufs2 = await w.session.fs(2).init((k) => devices(k, pubs[0]!, pubs[1]!));

  // Bob's credential slots, and one of the admin's: the first two leave
  // with him, the last is lost (only the admin can make it again).
  const reg = await bobSession.registerOpaque('bob', 'bob password');
  bobOpaque = reg.id;
  await ufs1.addOpaque(reg.id, reg.exportKey);
  const pk = await bobSession.registerPasskey(new SoftAuthenticator(), { prf: true });
  bobPasskey = pk.id;
  await ufs1.addPasskey(pk.id, pk.prf!);
  const own = await w.session.registerOpaque('admin', 'admin password');
  adminOpaque = own.id;
  await ufs1.addOpaque(own.id, own.exportKey);
});
afterAll(() => w?.server.stop());

const fpOf = (d: Uint8Array) => hex(zw.fingerprint(d));
const ids = (xs: { device?: Uint8Array; credential?: Uint8Array; type: number }[]) =>
  xs.map((x) => `${x.type}:${hex(x.device ?? x.credential ?? new Uint8Array(0))}`).sort();

describe('removeMember', () => {
  it('refuses a non-member and the caller itself', async () => {
    const opts = { signer: w.admin.identity, fs: [] };
    await expect(w.session.removeMember(testUser(9).fp, opts)).rejects.toMatchObject({
      code: 'not_found',
    });
    await expect(w.session.removeMember(w.admin.fp, opts)).rejects.toMatchObject({
      code: 'self',
    });
  });

  it('cuts the member off and rotates without them', async () => {
    await ufs1.setPolicy({ fileKeys: true, rekeyAfterRotate: 'eager' });
    await ufs1.kv.set(['before'], bytes.utf8('old epoch'));
    const t = ufs1.tree(Tree.newId());
    const f = await t.create(ROOT, 'eager');
    const g = await t.create(ROOT, 'keep');
    const fData = random(100_000);
    const gData = random(100_000);
    const wf = await t.writeFile(f, fData);
    const wg = await t.writeFile(g, gData);

    // What bob holds before he goes: his sessions, and fs 1's and 2's keys.
    const bobFs1 = await bobSession.fs(1).unlock({ device: bob.device });
    const bobFs2 = await bobSession.fs(2).unlock({ device: bob.device });
    const bobOpaqueSession = await w.client.signInOpaque('bob', 'bob password');
    const epoch = ufs1.keys.epoch;

    const report = await w.session.removeMember(bob.fp, {
      signer: w.admin.identity,
      fs: [ufs1],
    });

    // The ACL: no bob, no grant to him, and he isn't an admin.
    const doc = report.acl.doc;
    expect(doc.members.some((m) => equal(zw.fingerprint(m.identity), bob.fp))).toBe(false);
    expect(doc.grants.some((g) => equal(g.subject, bob.fp))).toBe(false);
    expect(doc.admins.some((a) => equal(a, bob.fp))).toBe(false);
    expect(report.unrotated).toEqual([2]);

    // Each old slot sorted.
    const [r] = report.rotated;
    expect(r!.fs).toBe(1);
    expect(r!.epoch).toBe(epoch + 1);
    expect(ids(r!.kept)).toEqual(
      ids(
        [w.admin.device.devicePublic, carol.device.devicePublic, carolExtra.devicePublic].map(
          (d) => ({ type: 3, device: zw.fingerprint(d) }),
        ),
      ),
    );
    expect(ids(r!.dropped)).toEqual(
      ids([
        { type: 3, device: zw.fingerprint(bob.device.devicePublic) },
        { type: 4, credential: bobPasskey },
        { type: 5, credential: bobOpaque },
      ]),
    );
    expect(ids(r!.lost)).toEqual(
      ids([{ type: 1 }, { type: 2 }, { type: 5, credential: adminOpaque }]),
    );
    expect(new Set(r!.kept.map((s) => hex(s.device!)))).toContain(fpOf(carolExtra.devicePublic));

    // Bob is out: every session, and a new device sign-in.
    for (const s of [bobSession, bobOpaqueSession]) {
      await expect(s.acl.entries()).rejects.toMatchObject({ status: 401 });
    }
    await expect(w.client.signInDevice(bob)).rejects.toMatchObject({ status: 401 });

    // The new epoch: written by the admin, read by carol with each device.
    const next = r!.unlocked;
    await next.kv.set(['after'], bytes.utf8('new epoch'));
    for (const d of [carol.device, carolExtra.secret]) {
      const c = await carolSession.fs(1).unlock({ device: d });
      expect(c.keys.epoch).toBe(epoch + 1);
      expect(bytes.fromUtf8((await c.kv.get(['before']))!)).toBe('old epoch');
      expect(bytes.fromUtf8((await c.kv.get(['after']))!)).toBe('new epoch');
      c.close();
    }
    // The lost passphrase slot no longer opens anything.
    await expect(w.session.fs(1).unlock({ passphrase: 'shared secret' })).rejects.toMatchObject({
      code: 'decrypt',
    });

    // Bob's old keys open what came before, not what came after.
    const before = (await rawValue(next, ['before']))!;
    const after = (await rawValue(next, ['after']))!;
    expect(bytes.fromUtf8(bobFs1.keys.openValue(next.kv.key(['before']), before))).toBe(
      'old epoch',
    );
    expect(() => bobFs1.keys.openValue(next.kv.key(['after']), after)).toThrow();

    // Files: `eager` gives the next version a fresh key, so bob's old one
    // fails on its chunks; `keep` (the control) keeps it, and it opens.
    const t2 = next.tree(t.id);
    const vf = await t2.writeFile(f, bytes.concat(fData, random(10)), { previous: wf.index });
    expect(equal(vf.manifest.fileKey!, wf.manifest.fileKey!)).toBe(false);
    const cf = chunkId(vf.index!, 0);
    const sf = (await chunk(cf))!;
    expect(() =>
      zw.openFileChunk(1, wf.manifest.fileKey!, wf.manifest.keyEpoch!, cf, sf),
    ).toThrow();
    await next.setPolicy({ rekeyAfterRotate: 'keep' });
    const vg = await t2.writeFile(g, bytes.concat(gData, random(10)), { previous: wg.index });
    expect(equal(vg.manifest.fileKey!, wg.manifest.fileKey!)).toBe(true);
    const cg = chunkId(vg.index!, 0);
    const sg = (await chunk(cg))!;
    expect(
      zw.openFileChunk(1, wg.manifest.fileKey!, wg.manifest.keyEpoch!, cg, sg).length,
    ).toBeGreaterThan(0);

    // The control for the rotation: fs 2 wasn't rotated, so bob's old keys
    // still open a value written there after he left.
    await ufs2.kv.set(['after'], bytes.utf8('unrotated'));
    const raw2 = (await rawValue(ufs2, ['after']))!;
    expect(bytes.fromUtf8(bobFs2.keys.openValue(ufs2.kv.key(['after']), raw2))).toBe('unrotated');
    next.close();
  });
});

function random(n: number): Uint8Array {
  const out = new Uint8Array(n);
  for (let i = 0; i < n; i += 65536) crypto.getRandomValues(out.subarray(i, i + 65536));
  return out;
}

async function rawValue(u: UnlockedFs, path: string[]): Promise<Uint8Array | undefined> {
  const r = await u.session.call('/v1/kv/get', zw.encodeKvGet, zw.decodeKvItems, {
    fs: u.id,
    keys: [u.kv.key(path)],
  });
  return r.items[0]?.value;
}

async function chunk(id: Uint8Array): Promise<Uint8Array | undefined> {
  const r = await w.session.call('/v1/fs/chunks/get', zw.encodeChunksGet, zw.decodeChunks, {
    fs: 1,
    ids: [id],
  });
  return r.chunks[0]?.data;
}
