// Log retention (spec/api.md §7.3): rules, trims, reads below `trimmedTo`,
// and integrity pins that retention removed (formats.md §14.4).
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { utf8 } from '../src/bytes.js';
import {
  days,
  fullGrants,
  isCode,
  member,
  type Session,
  type UnlockedFs,
  ZenError,
  zw,
} from '../src/index.js';
import { testUser } from '../src/testing/index.js';
import { type World, world } from './helpers.js';

let w: World;
let ufs: UnlockedFs;
let recoveryKey: Uint8Array;
let bob: Session;
let bobFs: UnlockedFs;

const text = (b: Uint8Array) => new TextDecoder().decode(b);

async function all<T>(it: AsyncIterable<T>): Promise<T[]> {
  const out: T[] = [];
  for await (const x of it) out.push(x);
  return out;
}

async function failure(p: Promise<unknown>): Promise<ZenError> {
  try {
    await p;
  } catch (e) {
    if (e instanceof ZenError) return e;
    throw e;
  }
  throw new Error('expected a failure');
}

beforeAll(async () => {
  w = await world({ extra: '[retention]\nmax_bytes = "2GiB"\n' });
  ufs = await w.session.fs(1).init((k) => {
    const r = zw.createRecoverySlot(k);
    recoveryKey = r.recoveryKey;
    return [r.slot];
  });
  // A member who isn't an admin.
  const b = testUser(2);
  await w.session.acl.update(w.admin.identity, (doc) => {
    doc.members.push(member(b.identity, [b.cert]));
    doc.grants.push(...fullGrants(1, b.fp));
  });
  bob = await w.client.signInDevice(b);
  bobFs = await bob.fs(1).unlock({ recoveryKey });
});
afterAll(() => w?.server.stop());

const GIB = 2 ** 30;

describe('retention', () => {
  it('rules in layers: members stricter, admins may raise the default, never the forced cap', async () => {
    const t = bobFs.topic('rules');
    let r = await t.retention();
    expect(r.effective).toEqual({ maxBytes: GIB });
    expect(r.default).toEqual({ maxBytes: GIB });
    expect(r.forced).toEqual({ maxBytes: 2 * GIB });
    await t.setRetention({ maxAgeSecs: days(30), maxBytes: 3 * GIB });
    r = await t.retention();
    expect(r.member).toEqual({ maxAgeSecs: 30 * 86_400, maxBytes: 3 * GIB });
    expect(r.effective).toEqual({ maxAgeSecs: 30 * 86_400, maxBytes: GIB });
    // Bob isn't an admin.
    expect(
      isCode(await failure(t.setRetention({ maxBytes: 10 }, { admin: true })), 'forbidden'),
    ).toBe(true);
    expect(isCode(await failure(bobFs.setRetention({ maxBytes: 10 })), 'forbidden')).toBe(true);
    // The admin raises the topic's default, capped by the forced 2 GiB.
    await ufs.topic('rules').setRetention({ maxBytes: 5 * GIB }, { admin: true });
    r = await t.retention();
    expect(r.adminTopic).toEqual({ maxBytes: 5 * GIB });
    expect(r.effective).toEqual({ maxAgeSecs: days(30), maxBytes: 2 * GIB });
    // An fs rule applies where no topic rule does; an empty rule clears.
    await ufs.setRetention({ maxAgeSecs: days(7) });
    await t.setRetention({});
    r = await t.retention();
    expect(r.member).toBeUndefined();
    expect(r.adminFs).toEqual({ maxAgeSecs: days(7) });
    expect(r.effective).toEqual({ maxAgeSecs: days(7), maxBytes: 2 * GIB });
    await ufs.setRetention({});
    // Limits are whole, positive numbers.
    await expect(t.setRetention({ maxBytes: 0 })).rejects.toThrow(TypeError);
    await expect(t.setRetention({ maxAgeSecs: 1.5 })).rejects.toThrow(TypeError);
  });

  it('a trim removes the oldest events; reads and subscriptions below it are told', async () => {
    const t = ufs.topic('trimmed');
    const offsets: Uint8Array[] = [];
    for (let i = 0; i < 5; i++) offsets.push(await t.append(utf8(`e${i}`)));
    expect((await t.retention()).bytes).toBeGreaterThan(0);
    // Members can't trim.
    expect(isCode(await failure(bobFs.topic('trimmed').trim()), 'forbidden')).toBe(true);
    const r = await t.trim({ before: offsets[3] });
    expect(r).toEqual({ trimmed: 3, trimmedTo: offsets[2], passed: [], passedHolds: [] });
    expect((await all(t.read())).map((e) => text(e.payload))).toEqual(['e3', 'e4']);
    expect((await t.retention()).trimmedTo).toEqual(offsets[2]);
    // After an offset it removed events after: 410 `retained`, with where to go on.
    const e = await failure(all(t.read({ after: offsets[0] })));
    expect([e.status, e.code]).toEqual([410, 'retained']);
    expect(e.trimmedTo).toEqual(offsets[2]);
    expect((await all(t.read({ after: e.trimmedTo! }))).map((x) => text(x.payload))).toEqual([
      'e3',
      'e4',
    ]);
    // A subscription from there ends the same way.
    const s = await w.session.stream();
    const sub = await s.subscribe(t, { after: offsets[1] });
    const se = await failure(sub[Symbol.asyncIterator]().next());
    expect([se.status, se.code]).toEqual([410, 'retained']);
    expect(se.trimmedTo).toEqual(offsets[2]);
    s.close();
  });

  it('a forced trim passes a lagging group, which then continues', async () => {
    const t = ufs.topic('lagging');
    const g = await t.group('audit', { mode: 'sequential' });
    const offsets: Uint8Array[] = [];
    for (let i = 0; i < 4; i++) offsets.push(await t.append(utf8(`e${i}`)));
    expect((await t.trim({ before: offsets[2] })).trimmed).toBe(0);
    const r = await t.trim({ before: offsets[2], force: true });
    expect(r.trimmed).toBe(2);
    expect(r.passed.map((p) => text(p))).toEqual(['audit']);
    await g.lease();
    const d = await g.next();
    expect(d.map((x) => text(x.payload))).toEqual(['e2']);
  });

  it('a pinned head that retention removed is not a rollback', async () => {
    const fs = w.session.fs(1);
    const integ = await fs.integrity({});
    const u = await fs.unlock({ recoveryKey });
    const t = u.topic('pinned');
    const offsets: Uint8Array[] = [];
    for (let i = 0; i < 3; i++) offsets.push(await t.append(utf8(`p${i}`)));
    // The pin is this writer's head, p2; bob appends after it.
    offsets.push(await bobFs.topic('pinned').append(utf8('p3')));
    // Remove up to and including the pinned head.
    expect((await t.trim({ before: offsets[3] })).trimmed).toBe(3);
    await t.verifyHead();
    expect((await all(t.read())).map((e) => text(e.payload))).toEqual(['p3']);
    // Then everything: the topic reached past its pin, and nothing is left.
    const past = offsets[3]!.slice();
    past[11]! += 1;
    expect((await t.trim({ before: past })).trimmed).toBe(1);
    await t.verifyHead();
    expect(await all(t.read())).toEqual([]);
    expect(integ.alarms).toEqual([]);
    await integ.close();
    u.close();
  });
});
