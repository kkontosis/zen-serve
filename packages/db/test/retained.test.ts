// `on` subscriptions behind a topic's `trimmedTo` (zendb.md §11.2): they
// stop by default, or resume after it with `onRetained: 'resume'`, moving
// a durable cursor there; the same through a follower tab, whose
// subscription the owner makes on the exact topic (§9.2).
import { bytes, isCode, type Topic, type UnlockedFs, ZenError, zw } from '@zen/client';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { type World, world } from '../../client/test/helpers.js';
import { Db, type DbOptions, type OnOptions } from '../src/index.js';
import { FakeBus, FakeLocks } from './tabs.js';

let w: World;
let fs: UnlockedFs;
let n = 0;
const ns = () => `rt${++n}`;
const quiet = { warn: () => {} };
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

beforeAll(async () => {
  w = await world();
  fs = await w.session
    .fs(1)
    .init((k) => [zw.createDeviceSlot(k, w.admin.device.devicePublic, w.admin.device.frodoPublic)]);
});
afterAll(() => w?.server.stop());

async function until(cond: () => boolean | Promise<boolean>, ms = 10_000): Promise<void> {
  const end = Date.now() + ms;
  while (!(await cond())) {
    if (Date.now() > end) throw new Error('timed out waiting');
    await sleep(20);
  }
}

const schema: DbOptions = {
  ...quiet,
  scheduler: false,
  schema: 1,
  migrations: {
    1: async (m) => {
      await m.createTable('log', { pk: ['id'] });
      await m.createTable('items', { pk: ['id'], changes: {} });
    },
  },
};

/** A durable `on` that records each body once in `log` (a second insert would throw). */
async function durable(db: Db, t: Topic, opts: OnOptions = {}) {
  const errors: unknown[] = [];
  const sub = await db.on(
    t,
    async (m, tx) => {
      await tx.table('log').insert({ id: String(m.body) });
    },
    { cursor: 'c', start: 'earliest', onError: (e) => errors.push(e), ...opts },
  );
  return { sub, errors };
}

const logged = async (db: Db) =>
  (await db.table('log').query().page()).rows.map((r) => Number(r.id)).sort((a, b) => a - b);

const cursorOf = async (db: Db) =>
  (await db.table('$cursors').get([db.device, 'c']))?.offset as Uint8Array | undefined;

const retained = (e: unknown) => e instanceof ZenError && isCode(e, 'retained');

/** Emit bodies `from..to` on `t`. */
async function emit(db: Db, t: Topic, from: number, to: number): Promise<void> {
  for (let i = from; i < to; i++) await db.emit(t, 'n', i);
}

/** The offsets of the events `t` keeps. */
async function offsets(t: Topic): Promise<Uint8Array[]> {
  const out: Uint8Array[] = [];
  for await (const e of t.read()) out.push(e.offset);
  return out;
}

/**
 * Events 0–2 handled, then 3–5 emitted and 0–4 trimmed while the
 * subscription is away. Returns the offsets.
 */
async function behind(reader: Db, writer: Db, t: Topic): Promise<Uint8Array[]> {
  const first = await durable(reader, t);
  await emit(writer, t, 0, 3);
  await until(async () => (await logged(reader)).length === 3);
  await first.sub.close();
  await emit(writer, t, 3, 6);
  const at = await offsets(t);
  const r = await t.trim({ before: at[5] });
  expect(r.trimmed).toBe(5);
  return at;
}

describe('on behind trimmedTo (§11.2)', () => {
  it('stops by default: the error, and nothing handled past the gap', async () => {
    const db = await Db.open(fs, ns(), { ...schema, locks: null });
    const t = db.topic('stop');
    await behind(db, db, t);
    const { sub, errors } = await durable(db, t);
    await until(() => !sub.active);
    expect(errors.filter(retained)).toHaveLength(1);
    expect((errors[0] as ZenError).trimmedTo).toBeDefined();
    expect(await logged(db)).toEqual([0, 1, 2]);
    db.close();
  });

  it('resume: the error, the cursor moved to trimmedTo, and every later event once', async () => {
    const db = await Db.open(fs, ns(), { ...schema, locks: null });
    const t = db.topic('resume');
    const at = await behind(db, db, t);
    const { sub, errors } = await durable(db, t, { onRetained: 'resume' });
    await until(async () => (await logged(db)).length === 4);
    expect(errors.filter(retained)).toHaveLength(1);
    const trimmedTo = (errors[0] as ZenError).trimmedTo!;
    expect(trimmedTo).toEqual(at[4]);
    expect(await logged(db)).toEqual([0, 1, 2, 5]);
    await emit(db, t, 6, 8);
    await until(async () => (await logged(db)).length === 6);
    expect(sub.active).toBe(true);
    await sub.close();
    // A restart starts from the moved cursor: no error, nothing twice.
    const again = await durable(db, t, { onRetained: 'resume' });
    await emit(db, t, 8, 9);
    await until(async () => (await logged(db)).length === 7);
    expect(again.errors).toEqual([]);
    expect(await logged(db)).toEqual([0, 1, 2, 5, 6, 7, 8]);
    await again.sub.close();
    db.close();
  });

  it('resume with nothing after the gap: the cursor is saved at trimmedTo', async () => {
    const db = await Db.open(fs, ns(), { ...schema, locks: null });
    const t = db.topic('empty');
    const first = await durable(db, t);
    await emit(db, t, 0, 2);
    await until(async () => (await logged(db)).length === 2);
    await first.sub.close();
    await emit(db, t, 2, 4);
    const at = await offsets(t);
    await t.trim({ before: new Uint8Array(12).fill(0xff) });
    const { sub, errors } = await durable(db, t, { onRetained: 'resume' });
    await until(async () => !!(await cursorOf(db)) && errors.length === 1);
    await until(async () => bytes.equal((await cursorOf(db))!, at[3]!));
    await sub.close();
    // The default (stop) now starts after the gap: no error.
    const again = await durable(db, t);
    await emit(db, t, 4, 5);
    await until(async () => (await logged(db)).length === 3);
    expect(again.errors).toEqual([]);
    await again.sub.close();
    db.close();
  });

  it('resume with a plain handler goes on after trimmedTo', async () => {
    const db = await Db.open(fs, ns(), { ...schema, locks: null });
    const t = db.topic('plain');
    await emit(db, t, 0, 4);
    const at = await offsets(t);
    await t.trim({ before: at[2] });
    const got: unknown[] = [];
    const errors: unknown[] = [];
    const sub = await db.on(t, (m) => void got.push(m.body), {
      after: at[0],
      onRetained: 'resume',
      onError: (e) => errors.push(e),
    });
    await until(() => got.length === 2);
    expect(got).toEqual([2, 3]);
    expect(errors.filter(retained)).toHaveLength(1);
    await sub.close();
    db.close();
  });

  it('through a follower tab: told, not skipped; and resumed', async () => {
    const locks = new FakeLocks();
    const bus = new FakeBus();
    const name = ns();
    const open = () => Db.open(fs, name, { ...schema, locks, channel: bus.open });
    const a = await open();
    await until(() => a.isOwner);
    const b = await open();
    expect(b.isOwner).toBe(false);
    const t = b.topic('tabs');
    await behind(b, a, t);
    // Stop: the owner subscribed to the exact topic, so the server said so.
    const stop = await durable(b, t);
    await until(() => !stop.sub.active);
    expect(stop.errors.filter(retained)).toHaveLength(1);
    expect((stop.errors[0] as ZenError).trimmedTo).toBeDefined();
    expect(await logged(b)).toEqual([0, 1, 2]);
    // Resume.
    const go = await durable(b, t, { onRetained: 'resume' });
    await until(async () => (await logged(b)).length === 4);
    expect(await logged(b)).toEqual([0, 1, 2, 5]);
    expect(await cursorOf(b)).toBeDefined();
    await go.sub.close();
    a.close();
    b.close();
  });

  it('table.on passes onRetained through', async () => {
    const name = ns();
    const db = await Db.open(fs, name, { ...schema, locks: null });
    const items = db.table('items');
    const t = db.topic('zen', 'db', name, 'changes', 'items');
    for (let i = 0; i < 4; i++) await items.insert({ id: `i${i}` });
    const at = await offsets(t);
    await t.trim({ before: at[2] });
    const got: unknown[] = [];
    const errors: unknown[] = [];
    const sub = await items.on((m) => void got.push(m.body), {
      after: at[0],
      onRetained: 'resume',
      onError: (e) => errors.push(e),
    });
    await until(() => got.length === 2);
    expect(errors.filter(retained)).toHaveLength(1);
    await sub.close();
    db.close();
  });
});
