// GitChannel's committed byte counts (spec/git.md §8.2): steps that run
// again from the last committed progress, as `serve()` runs them on a
// conflict, and a successor's channel; a step that reads on as it acks
// (svc.md §7.2) is written on to git. `cat` stands in for git's service.
import { spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import type { SshChannel } from '@zen/svc';
import { describe, expect, it } from 'vitest';
import { GitChannel, type GitContext, type Progress } from '../src/channel.js';
import { ORPHANED } from '../src/relay-ssh.js';

const ctx: GitContext = {
  server: 'http://127.0.0.1:1',
  sessions: {
    use: () => Promise.reject(new Error('no sessions in this test')),
  },
  env: process.env,
  log: () => {},
  pushes: 0,
};

/**
 * One attempt's view of a channel: the input from the committed count, and
 * room to write. With `unread`, the engine's bound: at most that much is
 * shown, and the rest is read on once what is shown is all acked.
 */
function attempt(input: Uint8Array, eof: boolean, room: number, unread = Infinity) {
  const sent: { err: boolean; b: Uint8Array }[] = [];
  let acked = 0;
  let read = Math.min(input.length, unread);
  let left = room;
  let exit: number | undefined;
  let closed = false;
  const put = (d: Uint8Array | string, err: boolean) => {
    const b = typeof d === 'string' ? new TextEncoder().encode(d) : d;
    const n = Math.min(b.length, left);
    left -= n;
    if (n) sent.push({ err, b: b.slice(0, n) });
    return n;
  };
  const ch: SshChannel = {
    id: 0,
    request: 'exec',
    get eof() {
      return eof && read === input.length;
    },
    closed: false,
    get data() {
      return input.subarray(acked, read);
    },
    ack(n) {
      if (n > read - acked) throw new RangeError('acked past the data');
      acked += n;
      if (acked === read) read = Math.min(input.length, read + unread);
    },
    write: (d) => put(d, false),
    stderr: (d) => put(d, true),
    exit(c) {
      exit = c;
    },
    end() {},
    close() {
      closed = true;
    },
  };
  return { ch, sent, acked: () => acked, exit: () => exit, closed: () => closed };
}

const tick = () => new Promise((r) => setTimeout(r, 2));

describe('GitChannel under steps that run again (§8.2)', () => {
  it.each([
    ['all shown', Infinity],
    ['read on 32 KiB at a time', 32_768],
  ])(
    'gives the child each input byte once, and the client each output byte once (%s)',
    async (_, unread) => {
      const input = new Uint8Array(randomBytes(600_000));
      const g = new GitChannel(ctx, () => {}, 'upload-pack', 1, 'r', undefined);
      g.attach(spawn('cat', [], { stdio: ['pipe', 'pipe', 'pipe'] }));
      let committed: Progress = { in: 0, out: 0 };
      const got: Uint8Array[] = [];
      let exit: number | undefined;
      let dropped = 0;
      for (let i = 0; !committed.done; i++) {
        if (i > 20_000) throw new Error(`stuck at in ${committed.in}, out ${committed.out}`);
        const avail = Math.min(input.length, (i + 1) * 9_000);
        const a = attempt(
          input.subarray(committed.in, avail),
          avail === input.length,
          7_000,
          unread,
        );
        const p = { ...committed };
        g.step(a.ch, p);
        expect(p.in).toBe(committed.in + a.acked());
        // Every third attempt doesn't commit: what it sent never reached the client.
        if (i % 3 === 1) dropped += a.sent.length;
        else {
          committed = p;
          for (const s of a.sent) if (!s.err) got.push(s.b);
          if (a.exit() !== undefined) exit = a.exit();
        }
        await tick();
      }
      expect(dropped).toBeGreaterThan(0);
      expect(exit).toBe(0);
      expect(Buffer.concat(got).equals(Buffer.from(input))).toBe(true);
      expect(committed.in).toBe(input.length);
    },
    60_000,
  );

  it('writes on to git as the step reads on: 2 MB in a few steps', async () => {
    const input = new Uint8Array(randomBytes(2_000_000));
    const g = new GitChannel(ctx, () => {}, 'upload-pack', 1, 'r', undefined);
    g.attach(spawn('cat', [], { stdio: ['pipe', 'pipe', 'pipe'] }));
    const p: Progress = { in: 0, out: 0 };
    let steps = 0;
    while (p.in < input.length) {
      if (++steps > 1_000) throw new Error(`stuck at in ${p.in}`);
      g.step(attempt(input.subarray(p.in), true, 1 << 24, 32_768).ch, p);
      await tick();
    }
    console.log(`GitChannel: 2 MB in, 32 KiB unread at most, in ${steps} steps`);
    // Writing only what a step first shows would take 62.
    expect(steps).toBeLessThan(16);
    for (let i = 0; !p.done; i++) {
      if (i > 10_000) throw new Error(`stuck at out ${p.out}`);
      g.step(attempt(new Uint8Array(0), true, 1 << 24).ch, p);
      await tick();
    }
    expect(p.out).toBe(input.length);
  }, 60_000);

  it("refuses a successor's channel with the message and exit 128", () => {
    const g = GitChannel.refused(ctx, () => {}, ORPHANED, { in: 5, out: 100 });
    const p: Progress = { in: 5, out: 100 };
    const a = attempt(new Uint8Array(10), false, 1 << 16);
    g.step(a.ch, p);
    const msg = `zen: ${ORPHANED}\n`;
    expect(a.sent).toHaveLength(1);
    expect(a.sent[0]!.err).toBe(true);
    expect(new TextDecoder().decode(a.sent[0]!.b)).toBe(msg);
    expect(a.exit()).toBe(128);
    expect(a.closed()).toBe(true);
    expect(p).toEqual({ in: 5, out: 100 + msg.length, done: true });
  });

  it('sends a refusal again when the attempt that sent it did not commit', () => {
    const g = GitChannel.refused(ctx, () => {}, 'forbidden: test');
    for (const commit of [false, true]) {
      const p: Progress = { in: 0, out: 0 };
      const a = attempt(new Uint8Array(0), false, 1 << 16);
      g.step(a.ch, p);
      expect(new TextDecoder().decode(a.sent[0]!.b)).toBe('zen: forbidden: test\n');
      expect(p.done).toBe(true);
      if (commit) expect(a.exit()).toBe(128);
    }
  });
});
