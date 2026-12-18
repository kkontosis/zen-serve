// GitChannel's committed byte counts (spec/git.md §8.2): steps that run
// again from the last committed progress, as `serve()` runs them on a
// conflict, and a successor's channel. `cat` stands in for git's service.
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

/** One attempt's view of a channel: the input from the committed count, and room to write. */
function attempt(input: Uint8Array, eof: boolean, room: number) {
  const sent: { err: boolean; b: Uint8Array }[] = [];
  let acked = 0;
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
    eof,
    closed: false,
    get data() {
      return input.subarray(acked);
    },
    ack(n) {
      if (n > input.length - acked) throw new RangeError('acked past the data');
      acked += n;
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
  it('gives the child each input byte once, and the client each output byte once', async () => {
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
      const a = attempt(input.subarray(committed.in, avail), avail === input.length, 7_000);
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
