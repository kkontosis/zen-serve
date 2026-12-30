// `listen()` (svc.md §7.3): layers on a local socket, with no relay.
// `raw()` echoes; `ssh()` serves OpenSSH's `exec`, an `env` request, and a
// 50 MB `cat` whose digest must match; a step reads on as its data is
// consumed (svc.md §7.2), so 8 MiB to a sink takes far fewer steps than
// 32 KiB each, and what it reads on reaches a handler that looks once per
// step; `wake` calls the handler with no input; `close()` ends the
// connections.
import { spawn } from 'node:child_process';
import { createHash, randomBytes } from 'node:crypto';
import { connect, type Socket } from 'node:net';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { runSsh, type TestSshKeys, testSshKeys } from '../../client/src/testing/index.js';
import { type RawStep, raw } from '../src/layer.js';
import { listen } from '../src/local.js';
import { type SshStep, ssh } from '../src/ssh.js';
import { loadSvcWasm } from '../src/wasm.js';

let keys: TestSshKeys;
let user: string;
beforeAll(async () => {
  keys = testSshKeys();
  user = (await loadSvcWasm()).sshPublicKey(keys.userLine).fingerprint;
});
afterAll(() => keys?.cleanup());

const text = new TextDecoder();

async function dial(
  port: number,
): Promise<{ sock: Socket; got: () => string; ended: Promise<void> }> {
  const sock = connect(port, '127.0.0.1');
  await new Promise<void>((ok, fail) => sock.once('connect', ok).once('error', fail));
  let got = '';
  sock.on('data', (b: Buffer) => {
    got += b.toString();
  });
  const ended = new Promise<void>((r) => sock.once('close', () => r()));
  return { sock, got: () => got, ended };
}

const until = async (f: () => boolean, ms = 10_000) => {
  const end = Date.now() + ms;
  while (!f()) {
    if (Date.now() > end) throw new Error('timed out');
    await new Promise((r) => setTimeout(r, 10));
  }
};

/** `cat`, `printenv NAME` and `who`; commands and env kept in the step's state. */
const app = (c: SshStep) => {
  if (c.question) c.answer(c.question.key.fingerprint === user);
  const st: Record<number, { cmd?: string; env: Record<string, string> }> = c.state
    ? JSON.parse(text.decode(c.state))
    : {};
  for (const e of c.events) {
    if (e.type === 'open') st[e.ch] = { env: {} };
    if (e.type === 'env') st[e.ch]!.env[e.name] = e.value;
    if (e.type === 'exec') st[e.ch]!.cmd = e.command;
  }
  for (const ch of c.channels) {
    const s = st[ch.id];
    if (!s?.cmd || ch.closed) continue;
    const done = (code: number) => {
      ch.exit(code);
      ch.close();
      delete st[ch.id];
    };
    if (s.cmd === 'cat') {
      ch.ack(ch.write(ch.data));
      if (ch.eof && ch.data.length === 0) done(0);
    } else if (s.cmd.startsWith('printenv ')) {
      ch.write(`${s.env[s.cmd.slice(9)] ?? ''}\n`);
      done(0);
    } else {
      ch.stderr(`unknown: ${s.cmd}\n`);
      done(127);
    }
  }
  c.state = new TextEncoder().encode(JSON.stringify(st));
};

describe('listen()', () => {
  it('raw(): echoes lines, and a FIN after the peer’s', async () => {
    const srv = await listen<RawStep>({
      layer: raw(),
      handler: (c) => {
        const at = c.input.lastIndexOf(10);
        if (at >= 0) {
          c.write(c.input.subarray(0, at + 1));
          c.ack(at + 1);
        }
        if (c.eof) c.end();
      },
    });
    try {
      expect(srv.address.host).toBe('127.0.0.1');
      const d = await dial(srv.address.port);
      d.sock.write('one\ntw');
      await until(() => d.got() === 'one\n');
      d.sock.end('o\n');
      await d.ended;
      expect(d.got()).toBe('one\ntwo\n');
      await until(() => srv.connections === 0);
    } finally {
      await srv.close();
    }
  });

  it('ssh(): OpenSSH exec, env, a refused key, and a 50 MB cat', async () => {
    const errors: unknown[] = [];
    const srv = await listen<SshStep>({
      layer: ssh({ hostKey: keys.hostKey, env: ['GIT_PROTOCOL'] }),
      handler: app,
      onError: (e) => errors.push(e),
    });
    try {
      const port = srv.address.port;
      const env = await runSsh([
        ...keys.sshArgs(port, { options: ['SetEnv=GIT_PROTOCOL=version=2 LANG=C'] }),
        'printenv GIT_PROTOCOL',
      ]);
      expect(env.stderr).toBe('');
      expect(env.stdout.toString()).toBe('version=2\n');
      const lang = await runSsh([
        ...keys.sshArgs(port, { options: ['SetEnv=LANG=C'] }),
        'printenv LANG',
      ]);
      expect(lang.stdout.toString()).toBe('\n');
      const bad = await runSsh([...keys.sshArgs(port, { keyFile: keys.otherKeyFile }), 'cat']);
      expect(bad.code).toBe(255);
      expect(bad.stderr).toContain('Permission denied (publickey)');

      const data = randomBytes(50 << 20);
      const t0 = performance.now();
      const r = await runSsh([...keys.sshArgs(port), 'cat'], data, 120_000);
      const ms = performance.now() - t0;
      expect(r.stderr).toBe('');
      expect(r.code).toBe(0);
      expect(r.stdout.length).toBe(data.length);
      const sha = (b: Uint8Array) => createHash('sha256').update(b).digest('hex');
      expect(sha(r.stdout)).toBe(sha(data));
      console.log(
        `listen ssh cat: 50 MiB in ${ms.toFixed(0)} ms (${((50 * 1000) / ms).toFixed(1)} MiB/s)`,
      );
      expect(errors).toEqual([]);
    } finally {
      await srv.close();
    }
  }, 180_000);

  it('ssh(): a step reads on as its data is consumed', async () => {
    // `sink`: acks all it is given, hashing it, and answers the digest at EOF.
    const sinks = new Map<string, ReturnType<typeof createHash>>();
    let steps = 0;
    let most = 0;
    const srv = await listen<SshStep>({
      layer: ssh({ hostKey: keys.hostKey }),
      handler: (c) => {
        if (c.question) c.answer(c.question.key.fingerprint === user);
        for (const ch of c.channels) {
          if (ch.closed) continue;
          const key = `${Buffer.from(c.conn).toString('hex')}/${ch.id}`;
          if (c.events.some((e) => e.type === 'exec' && e.ch === ch.id)) {
            sinks.set(key, createHash('sha256'));
          }
          const h = sinks.get(key);
          if (!h) continue;
          steps++;
          let n = 0;
          for (let d = ch.data; d.length; d = ch.data) {
            h.update(d);
            ch.ack(d.length);
            n += d.length;
          }
          most = Math.max(most, n);
          if (ch.eof) {
            ch.write(`${h.digest('hex')}\n`);
            ch.exit(0);
            ch.close();
            sinks.delete(key);
          }
        }
      },
    });
    try {
      const data = randomBytes(8 << 20);
      const r = await runSsh([...keys.sshArgs(srv.address.port), 'sink'], data, 120_000);
      expect(r.stderr).toBe('');
      expect(r.code).toBe(0);
      expect(r.stdout.toString()).toBe(`${createHash('sha256').update(data).digest('hex')}\n`);
      console.log(`listen ssh sink: 8 MiB in ${steps} steps, at most ${most} bytes in one`);
      // Without reading on, a step takes 32 KiB at most, so 256 steps at least.
      expect(most).toBeGreaterThan(2 * 32_768);
      expect(steps).toBeLessThan(256);
    } finally {
      await srv.close();
    }
  }, 120_000);

  it('ssh(): data read on reaches a handler that looks once per step', async () => {
    // `cat` reads `data` once per step. The client sends three packets at
    // once and then waits for their echo, with no EOF. A step reads the
    // first, and reads on to the second once the handler acks; the next
    // step reads on to the third, after the handler's look. That one must
    // get a step of its own: no more input comes to start one.
    // 20 ms a step, as a commit takes under `serve()`, so input piles up
    // between steps and a step reads on.
    const srv = await listen<SshStep>({
      layer: ssh({ hostKey: keys.hostKey }),
      handler: async (c) => {
        app(c);
        await new Promise((r) => setTimeout(r, 20));
      },
    });
    try {
      const data = randomBytes(3 * 32_768);
      const p = spawn('ssh', [...keys.sshArgs(srv.address.port), 'cat'], {
        stdio: ['pipe', 'pipe', 'pipe'],
      });
      const out: Buffer[] = [];
      let got = 0;
      p.stdout.on('data', (d: Buffer) => {
        out.push(d);
        got += d.length;
      });
      const closed = new Promise<number | null>((r) => p.on('close', r));
      for (let at = 0; at < data.length; at += 1 << 16)
        p.stdin.write(data.subarray(at, at + (1 << 16)));
      try {
        await until(() => got >= data.length, 30_000);
      } finally {
        p.stdin.end();
      }
      expect(await closed).toBe(0);
      expect(Buffer.concat(out).equals(data)).toBe(true);
    } finally {
      await srv.close();
    }
  }, 60_000);

  it('wake() calls the handler without input; close() ends the connections', async () => {
    let calls = 0;
    const srv = await listen<RawStep>({
      layer: raw(),
      handler: (c) => {
        calls++;
        c.wakeOn('tick');
        if (c.input.length) c.ack(c.input.length);
        else c.write(`call ${calls}\n`);
      },
    });
    const d = await dial(srv.address.port);
    await until(() => d.got() === 'call 1\n');
    srv.wake('other');
    srv.wake('tick');
    await until(() => d.got() === 'call 1\ncall 2\n');
    expect(calls).toBe(2);
    expect(srv.connections).toBe(1);
    await srv.close();
    await d.ended;
    expect(srv.connections).toBe(0);
    // Closed: a new connection is refused.
    await expect(dial(srv.address.port)).rejects.toThrow();
  });
});
