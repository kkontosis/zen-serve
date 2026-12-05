// The local server `zen-git serve` (spec/git.md §8.1) with real git and
// OpenSSH: SSH and smart HTTP over the mirrors git-remote-zen uses, the
// keys and tokens that let a client in, the Host check, rights, and the
// server's memory.
import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { request } from 'node:http';
import { join } from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { until } from '../../../apps/shared/harness.js';
import { runSsh, type TestSshKeys, testSshKeys } from '../../client/src/testing/index.js';
import { readState } from '../src/store.js';
import { GitWorld } from './world.js';

const USERS = ['alice', 'bob', 'carol', 'ci'];
const READ_ONLY = [{ rights: ['read' as const] }];

let t: GitWorld;
let keys: TestSshKeys;

/** A running `zen-git serve` of one member. */
interface Server {
  who: string;
  ssh: number;
  http: number;
  proc: ReturnType<GitWorld['spawnZenGit']>;
  dir: string;
}

let alice: Server;

/** The server's directory of `who` (its config's `zen-git/serve`). */
const serveDir = (who: string) => join(t.member(who).home, 'config', 'zen-git', 'serve');

async function startServer(who: string, extra: string[] = []): Promise<Server> {
  const base = `zen+http://localhost:${new URL(t.w.url).port}`;
  const proc = t.spawnZenGit(who, [
    'serve',
    base,
    '--ssh',
    '127.0.0.1:0',
    '--http',
    '127.0.0.1:0',
    ...extra,
  ]);
  await until(() => proc.out.length >= 2 || proc.proc.exitCode !== null, 60_000);
  if (proc.out.length < 2) throw new Error(`zen-git serve didn't start:\n${proc.lines.join('\n')}`);
  const port = (k: string) =>
    Number(
      proc.out
        .find((l) => l.startsWith(`${k} `))!
        .split(':')
        .pop(),
    );
  const dir = serveDir(who);
  // known_hosts for both host keys; OpenSSH 9.6 skips the hybrid's line.
  const ssh = port('ssh');
  const known = ['ssh_host_mldsa44-ed25519_key.pub', 'ssh_host_ed25519_key.pub']
    .map((f) => `[127.0.0.1]:${ssh} ${readFileSync(join(dir, f), 'utf8').trim()}\n`)
    .join('');
  writeFileSync(join(t.member(who).home, 'known_hosts'), known);
  return { who, ssh, http: port('http'), proc, dir };
}

/** OpenSSH's options for the member's server: their known_hosts, `key` only. */
function sshOpts(who: string, key = keys.userKeyFile): string[] {
  return [
    '-F',
    '/dev/null',
    '-i',
    key,
    ...[
      'IdentitiesOnly=yes',
      'IdentityAgent=none',
      'BatchMode=yes',
      'StrictHostKeyChecking=yes',
      `UserKnownHostsFile=${join(t.member(who).home, 'known_hosts')}`,
      'GlobalKnownHostsFile=/dev/null',
      'LogLevel=ERROR',
    ].flatMap((o) => ['-o', o]),
  ];
}

/** git's environment to reach the member's server over SSH. */
function sshEnv(who: string, key = keys.userKeyFile, extra = ''): NodeJS.ProcessEnv {
  return { GIT_SSH_COMMAND: `ssh ${sshOpts(who, key).join(' ')}${extra}`, GIT_SSH_VARIANT: 'ssh' };
}

const sshUrl = (s: Server, repo: string) => `ssh://git@127.0.0.1:${s.ssh}/1/${repo}.git`;
const httpUrl = (s: Server, repo: string) => `http://127.0.0.1:${s.http}/1/${repo}.git`;

/** Allow the key in `pub` on the member's server. */
function authorize(who: string, pub: string): void {
  mkdirSync(serveDir(who), { recursive: true });
  appendFileSync(join(serveDir(who), 'authorized_keys'), `${pub}\n`);
}

/** A raw HTTP request to the server: its status and `WWW-Authenticate`. */
function raw(
  port: number,
  path: string,
  headers: Record<string, string>,
): Promise<{ status: number; auth: string | undefined; body: string }> {
  return new Promise((ok, fail) => {
    const r = request({ host: '127.0.0.1', port, path, headers }, (res) => {
      let body = '';
      res.on('data', (d: Buffer) => {
        body += d.toString();
      });
      res.on('end', () =>
        ok({
          status: res.statusCode ?? 0,
          auth: res.headers['www-authenticate'] as string | undefined,
          body,
        }),
      );
    });
    r.on('error', fail);
    r.end();
  });
}

const basic = (pass: string) => `Basic ${Buffer.from(`zen:${pass}`).toString('base64')}`;

beforeAll(async () => {
  keys = testSshKeys();
  t = await GitWorld.start({
    users: USERS,
    grantsOf: { carol: READ_ONLY, ci: READ_ONLY },
    writer: 'alice',
    reader: 'ci',
  });
  authorize('alice', keys.userLine);
  alice = await startServer('alice', ['--allow-host', 'git.test']);
  // A credential helper of alice's own, for the HTTP token.
  await t.g('alice', [
    'config',
    '--global',
    'credential.helper',
    `store --file=${join(t.member('alice').home, 'credentials')}`,
  ]);
}, 180_000);

afterAll(async () => {
  alice?.proc.proc.kill('SIGTERM');
  await alice?.proc.exited;
  await t?.stop();
  keys?.cleanup();
});

const g = (...a: Parameters<GitWorld['g']>) => t.g(...a);

describe('SSH', () => {
  it('a first push creates the repo (sha1); a clone, a fetch, and git-remote-zen both ways', async () => {
    await t.newRepo('alice', 's1');
    await g('alice', ['remote', 'add', 'origin', sshUrl(alice, 's1')], 's1');
    await g('alice', ['push', '-q', 'origin', 'main'], 's1', sshEnv('alice'));
    const st = await readState(t.db, 's1');
    expect(st.repo?.format).toBe('sha1');
    expect(st.repo?.head).toBe('refs/heads/main');
    const tip = await g('alice', ['rev-parse', 'HEAD'], 's1');
    expect(await t.zenRefs('s1')).toEqual({ 'refs/heads/main': tip });

    // bob, through git-remote-zen, sees the SSH push; his push reaches an SSH fetch.
    await g('bob', ['clone', '-q', t.url('s1'), 's1']);
    expect(await g('bob', ['rev-parse', 'HEAD'], 's1')).toBe(tip);
    const bobs = await t.commit('bob', 's1', 'bob through the helper');
    await g('bob', ['push', '-q', 'origin', 'main'], 's1');
    await g('alice', ['pull', '-q', '--ff-only', 'origin', 'main'], 's1', sshEnv('alice'));
    expect(await g('alice', ['rev-parse', 'HEAD'], 's1')).toBe(bobs);

    // A fresh SSH clone: every ref, HEAD, fsck.
    await g('alice', ['tag', 'v1'], 's1');
    await g('alice', ['push', '-q', 'origin', 'v1'], 's1', sshEnv('alice'));
    await g('alice', ['clone', '-q', sshUrl(alice, 's1'), 's1-clone'], '.', sshEnv('alice'));
    expect(await g('alice', ['rev-parse', 'HEAD'], 's1-clone')).toBe(bobs);
    expect(await g('alice', ['tag'], 's1-clone')).toBe('v1');
    await g('alice', ['fsck', '--strict', '--no-dangling'], 's1-clone');
  });

  it('speaks protocol v2 (GIT_PROTOCOL by SendEnv); the scp form works', async () => {
    const r = await t.run('alice', ['ls-remote', sshUrl(alice, 's1')], '.', {
      ...sshEnv('alice'),
      GIT_TRACE_PACKET: '1',
    });
    expect(r.code).toBe(0);
    expect(r.stderr).toMatch(/< version 2/);
    const scp = await t.run(
      'alice',
      ['ls-remote', 'git@127.0.0.1:1/s1'],
      '.',
      sshEnv('alice', keys.userKeyFile, ` -p ${alice.ssh}`),
    );
    expect(scp.code, scp.stderr).toBe(0);
    expect(scp.stdout).toMatch(/refs\/heads\/main/);
  });

  it('a key not in authorized_keys is refused; one added while it runs is let in', async () => {
    const env = sshEnv('alice', keys.otherKeyFile);
    const r = await t.run('alice', ['ls-remote', sshUrl(alice, 's1')], '.', env);
    expect(r.code).not.toBe(0);
    expect(r.stderr).toMatch(/Permission denied \(publickey\)/);
    authorize('alice', readFileSync(`${keys.otherKeyFile}.pub`, 'utf8').trim());
    const ok = await t.run('alice', ['ls-remote', sshUrl(alice, 's1')], '.', env);
    expect(ok.code, ok.stderr).toBe(0);
  });

  it('a shell, another command, a path with .. and an unknown fs fail with a clear message', async () => {
    const ssh = (...cmd: string[]) =>
      runSsh([...sshOpts('alice'), '-p', String(alice.ssh), '-T', 'git@127.0.0.1', ...cmd]);
    const shell = await ssh();
    expect(shell.code).toBe(128);
    expect(shell.stderr).toMatch(/zen: no shell here/);
    const ls = await ssh('ls');
    expect(ls.code).toBe(128);
    expect(ls.stderr).toMatch(/zen: only git-upload-pack and git-receive-pack/);
    const dots = await ssh("git-upload-pack '/1/../x'");
    expect(dots.code).toBe(128);
    expect(dots.stderr).toMatch(/expected \/<fs>\/<repo>/);
    const fs = await ssh("git-upload-pack '/7/x.git'");
    expect(fs.code).toBe(128);
    expect(fs.stderr).toMatch(/zen: fs 7: this device can't unlock it/);
    const none = await t.run(
      'alice',
      ['clone', '-q', sshUrl(alice, 'nope'), 'nope'],
      '.',
      sshEnv('alice'),
    );
    expect(none.code).not.toBe(0);
    expect(none.stderr).toMatch(/zen: 1\/nope: no such repo/);
  });

  it('an SSH push and a helper push to one branch at once: exactly one wins', async () => {
    await t.newRepo('alice', 'race', 1);
    await g('alice', ['push', '-q', sshUrl(alice, 'race'), 'main'], 'race', sshEnv('alice'));
    await g('bob', ['clone', '-q', t.url('race'), 'race']);
    await t.commit('alice', 'race', 'alice', 'a');
    await t.commit('bob', 'race', 'bob', 'b');
    const [a, b] = await Promise.all([
      t.run('alice', ['push', '-q', sshUrl(alice, 'race'), 'main'], 'race', sshEnv('alice')),
      t.run('bob', ['push', '-q', 'origin', 'main'], 'race'),
    ]);
    expect(
      [a.code, b.code].filter((c) => c === 0),
      `${a.stderr}\n${b.stderr}`,
    ).toHaveLength(1);
    const winner = a.code === 0 ? 'alice' : 'bob';
    expect((await t.zenRefs('race'))['refs/heads/main']).toBe(
      await g(winner, ['rev-parse', 'HEAD'], 'race'),
    );
  });
});

describe('HTTP', () => {
  it('a token through the credential helper: clone, push and fetch, protocol v2', async () => {
    const tok = await t.zenGit('alice', ['token', '--url', `http://127.0.0.1:${alice.http}`]);
    expect(tok.code, tok.stderr).toBe(0);
    const token = tok.stdout.trim();
    expect(token).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(readFileSync(join(t.member('alice').home, 'credentials'), 'utf8')).toContain(token);

    await g('alice', ['clone', '-q', httpUrl(alice, 's1'), 'h1']);
    await g('alice', ['fsck', '--strict', '--no-dangling'], 'h1');
    const tip = await t.commit('alice', 'h1', 'over http');
    await g('alice', ['push', '-q', 'origin', 'main'], 'h1');
    expect((await t.zenRefs('s1'))['refs/heads/main']).toBe(tip);
    // bob's push through the helper reaches an HTTP fetch.
    await g('bob', ['pull', '-q', '--ff-only'], 's1');
    const bobs = await t.commit('bob', 's1', 'bob again');
    await g('bob', ['push', '-q', 'origin', 'main'], 's1');
    await g('alice', ['pull', '-q', '--ff-only'], 'h1');
    expect(await g('alice', ['rev-parse', 'HEAD'], 'h1')).toBe(bobs);

    const r = await t.run('alice', ['ls-remote', httpUrl(alice, 's1')], '.', {
      GIT_TRACE_PACKET: '1',
    });
    expect(r.code).toBe(0);
    expect(r.stderr).toMatch(/< version 2/);
    // A new repo over HTTP is sha1, as over SSH.
    await t.newRepo('alice', 'h2', 1);
    await g('alice', ['push', '-q', httpUrl(alice, 'h2'), 'main'], 'h2');
    expect((await readState(t.db, 'h2')).repo?.format).toBe('sha1');
  });

  it('no token and a wrong one get 401; a foreign Host 421; --allow-host lets a name in', async () => {
    const path = '/1/s1.git/info/refs?service=git-upload-pack';
    const none = await raw(alice.http, path, {});
    expect(none.status).toBe(401);
    expect(none.auth).toBe('Basic realm="zen-git"');
    expect((await raw(alice.http, path, { authorization: basic('wrong') })).status).toBe(401);
    const evil = await raw(alice.http, path, {
      host: 'evil.example',
      authorization: basic('wrong'),
    });
    expect(evil.status).toBe(421);
    expect((await raw(alice.http, path, { host: `evil.example:${alice.http}` })).status).toBe(421);
    expect((await raw(alice.http, path, { host: 'git.test' })).status).toBe(401);
    expect((await raw(alice.http, path, { host: `localhost:${alice.http}` })).status).toBe(401);
    // A path that isn't a repo's.
    const token = (await t.zenGit('alice', ['token'])).stdout.trim();
    expect(
      (await raw(alice.http, '/1/../x.git/info/refs', { authorization: basic(token) })).status,
    ).toBe(404);
    expect((await raw(alice.http, path, { authorization: basic(token) })).status).toBe(200);
  });
});

describe('rights', () => {
  it('a server running as carol (fs read) serves clones and refuses her push', async () => {
    authorize('carol', keys.userLine);
    const carol = await startServer('carol');
    try {
      await g('carol', ['clone', '-q', sshUrl(carol, 's1'), 's1'], '.', sshEnv('carol'));
      const before = await t.zenRefs('s1');
      await t.commit('carol', 's1', 'carol tries');
      const r = await t.run('carol', ['push', '-q', 'origin', 'main'], 's1', sshEnv('carol'));
      expect(r.code).not.toBe(0);
      expect(r.stderr).toMatch(/zen: push refused: forbidden/);
      expect(await t.zenRefs('s1')).toEqual(before);
    } finally {
      carol.proc.proc.kill('SIGTERM');
      expect(await carol.proc.exited).toBe(0);
    }
  });
});

describe('memory', () => {
  // ZEN_GIT_BENCH_REPO=<a repo>: that repo's history (STATS: this repository's).
  const bench = process.env.ZEN_GIT_BENCH_REPO;
  it('the server idle, and its peak in a clone and a push over SSH and over HTTP', async () => {
    const pid = alice.proc.proc.pid!;
    const status = () => readFileSync(`/proc/${pid}/status`, 'utf8');
    const kb = (k: string) => Number(new RegExp(`${k}:\\s+(\\d+)`).exec(status())![1]);
    const reset = () => writeFileSync(`/proc/${pid}/clear_refs`, '5');
    const idle = kb('VmRSS');
    // A token of its own, so the test runs alone too.
    await t.zenGit('alice', ['token', '--url', `http://127.0.0.1:${alice.http}`]);
    if (bench) {
      await g('alice', ['clone', '-q', '--bare', '--no-local', bench, 'm.git']);
    } else {
      await g('alice', ['init', '-q', '--bare', 'm.git']);
      await g('alice', ['clone', '-q', 'm.git', 'm-src']);
      const lines = (seed: number) =>
        Array.from({ length: 64 }, (_, i) => `${seed} ${i} ${'x'.repeat(48)}`).join('\n');
      for (let c = 0; c < 300; c++) {
        const f = `f${c % 60}`;
        writeFileSync(join(t.member('alice').home, 'm-src', f), lines(c));
        await g('alice', ['add', f], 'm-src');
        await g('alice', ['commit', '-q', '-m', `c${c}`], 'm-src');
      }
      await g('alice', ['push', '-q', 'origin', 'HEAD'], 'm-src');
    }
    const branch = (await g('alice', ['symbolic-ref', '--short', 'HEAD'], 'm.git')) || 'main';
    const time = async (f: () => Promise<unknown>) => {
      reset();
      const t0 = performance.now();
      await f();
      return { ms: Math.round(performance.now() - t0), peakKb: kb('VmHWM') };
    };
    const r = {
      idleKb: idle,
      sshPush: await time(() =>
        g('alice', ['push', '-q', sshUrl(alice, 'm'), branch], 'm.git', sshEnv('alice')),
      ),
      sshClone: await time(() =>
        g('bob', ['clone', '-q', '--bare', sshUrl(alice, 'm'), 'm-ssh.git'], '.', sshEnv('alice')),
      ),
      httpClone: await time(() =>
        g('alice', ['clone', '-q', '--bare', httpUrl(alice, 'm'), 'm-http.git']),
      ),
      helperClone: await time(() =>
        g('bob', ['clone', '-q', '--bare', t.url('m'), 'm-helper.git']),
      ),
      packBytes: (await readState(t.db, 'm')).packs[0]!.size,
    };
    // The SSH push: a second repo, so it has objects to send.
    await t.newRepo('alice', 'm2', 1);
    const httpPush = await time(() =>
      g('alice', ['push', '-q', httpUrl(alice, 'm2'), 'main'], 'm2'),
    );
    console.log(`zen-git serve memory and time: ${JSON.stringify({ ...r, httpPush })}`);
    await g('bob', ['fsck', '--strict', '--no-dangling'], 'm-ssh.git');
    // OPS.md §6: Node's baseline with both wasm modules is ~100 MB.
    expect(idle).toBeLessThan(300 * 1024);
    for (const x of [r.sshPush, r.sshClone, r.httpClone, httpPush]) {
      expect(x.peakKb).toBeLessThan(400 * 1024);
    }
  }, 300_000);
});
