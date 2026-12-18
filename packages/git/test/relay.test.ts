// The relayed git service `zen-git relay` (spec/git.md §8.2) with stock git
// and OpenSSH: two handlers, as alice and as bob, on one `tcp` service.
// Members' signed keys and the ACL decide logins, the member's fs rights
// decide commands, the push's event names the member, and a handler killed
// mid-command hands the connection to the other, which ends that command.
import { type ChildProcess, execFileSync, spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { bytes, zw } from '@zen/client';
import { loadSvcWasm, type SvcWasm } from '@zen/svc';
import type { SigningIdentity } from '@zen/wasm';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { until } from '../../../apps/shared/harness.js';
import { testUser } from '../../client/src/testing/index.js';
import { HOST_ALGS, type HostKeyRow, keyRecord, type SshKeyRow } from '../src/keys.js';
import { ORPHANED } from '../src/relay-ssh.js';
import { PUSH_EVENT, pushesTopic, readState } from '../src/store.js';
import { DB_OPTS, GitWorld } from './world.js';

const USERS = ['alice', 'bob', 'carol', 'dave', 'ci'];
const READ_ONLY = [{ rights: ['read' as const] }];

let t: GitWorld;
let sw: SvcWasm;
let port: number;
let keyDir: string;
let known: string;

/** A running `zen-git relay`. */
type Relay = ReturnType<GitWorld['spawnZenGit']> & { who: string };
const relays = new Map<string, Relay>();

async function startRelay(who: string): Promise<Relay> {
  const p = t.spawnZenGit(who, ['relay', t.fsUrl, '--lease-ttl', '1s']);
  await until(() => p.out.includes('ready svc/git') || p.proc.exitCode !== null, 60_000);
  if (!p.out.includes('ready svc/git')) {
    throw new Error(`zen-git relay didn't start:\n${p.lines.join('\n')}`);
  }
  const r = { ...p, who };
  relays.set(who, r);
  return r;
}

/** A key pair of `name` in the test's key directory: its private file and public line. */
function keyPair(
  name: string,
  type = 'ed25519',
  keygen = 'ssh-keygen',
): { file: string; pub: string } {
  const file = join(keyDir, name);
  execFileSync(keygen, ['-q', '-t', type, '-N', '', '-C', name, '-f', file]);
  return { file, pub: `${file}.pub` };
}

function sshCommand(keyFile: string, ssh = 'ssh', extra: string[] = []): string {
  return [
    ssh,
    '-F',
    '/dev/null',
    '-i',
    keyFile,
    ...[
      'IdentitiesOnly=yes',
      'IdentityAgent=none',
      'BatchMode=yes',
      'StrictHostKeyChecking=yes',
      `UserKnownHostsFile=${known}`,
      'GlobalKnownHostsFile=/dev/null',
      'LogLevel=ERROR',
      ...extra,
    ].flatMap((o) => ['-o', o]),
  ].join(' ');
}

/** git's environment to reach the relay with `keyFile`. */
function sshEnv(keyFile: string, ssh = 'ssh', extra: string[] = []): NodeJS.ProcessEnv {
  return { GIT_SSH_COMMAND: sshCommand(keyFile, ssh, extra), GIT_SSH_VARIANT: 'ssh' };
}

const url = (repo: string, fs = 1) => `ssh://git@127.0.0.1:${port}/${fs}/${repo}.git`;

const keys: Record<string, { file: string; pub: string }> = {};

/** The member's identity, from their device file. */
function identityOf(who: string): SigningIdentity {
  const d = JSON.parse(readFileSync(t.w.user(who).deviceFile, 'utf8')) as { identity_seed: string };
  return zw.SigningIdentity.fromSeed(bytes.fromHex(d.identity_seed));
}

/** Write a row of `ssh_keys` as `who` (a writer), unchecked: for forged rows. */
async function putRow(who: string, row: SshKeyRow): Promise<void> {
  const w = await t.signIn(who);
  try {
    const db = await w.open('git', DB_OPTS);
    await db.transaction((tx) => tx.table<SshKeyRow>('ssh_keys').put(row));
  } finally {
    await w.close();
  }
}

/** git as `who`, run in the background: its stderr as it comes. */
function spawnGit(
  who: string,
  args: string[],
  cwd: string,
  env: NodeJS.ProcessEnv,
): { proc: ChildProcess; err: () => string; exited: Promise<number> } {
  const m = t.member(who);
  const proc = spawn('git', args, {
    cwd: join(m.home, cwd),
    env: { ...m.env, ...env },
    stdio: ['ignore', 'ignore', 'pipe'],
  });
  let err = '';
  proc.stderr!.on('data', (d: Buffer) => {
    err += d.toString();
  });
  const exited = new Promise<number>((r) =>
    proc.once('exit', (code, sig) => r(code ?? (sig ? 128 : 1))),
  );
  return { proc, err: () => err, exited };
}

/** The relay whose log names the command first among those after `since` lines. */
async function servingOf(cmd: string, since: Map<string, number>): Promise<Relay> {
  let found: Relay | undefined;
  await until(
    () => {
      for (const r of relays.values()) {
        if (r.lines.slice(since.get(r.who) ?? 0).some((l) => l.includes(cmd))) found = r;
      }
      return found !== undefined;
    },
    30_000,
    `a relay logging ${cmd}`,
  );
  return found!;
}

const marks = () => new Map([...relays.values()].map((r) => [r.who, r.lines.length]));

/** The VmRSS and VmHWM of a process, in kB. */
function rssOf(pid: number): { rss: number; hwm: number } {
  const s = readFileSync(`/proc/${pid}/status`, 'utf8');
  const kb = (k: string) => Number(new RegExp(`${k}:\\s+(\\d+)`).exec(s)?.[1] ?? 0);
  return { rss: kb('VmRSS'), hwm: kb('VmHWM') };
}

beforeAll(async () => {
  sw = await loadSvcWasm();
  t = await GitWorld.start({
    users: USERS,
    grantsOf: { carol: READ_ONLY, ci: READ_ONLY },
    writer: 'alice',
    reader: 'ci',
    services: [{ name: 'git', path: ['svc', 'git'], more: { window: 1_048_576, idle_secs: 600 } }],
  });
  port = t.w.servicePort('git');
  keyDir = join(t.dir, 'keys');
  mkdirSync(keyDir);
  for (const n of ['alice', 'alice2', 'bob', 'carol', 'dave', 'eve', 'mallory']) {
    keys[n] = keyPair(n);
  }
  // alice's handler makes the host keys; bob's reads them.
  await startRelay('alice');
  await startRelay('bob');
  known = join(t.dir, 'known_hosts');
  const rows = await t.db.table<HostKeyRow>('host_keys').query().all();
  expect(rows.map((r) => r.alg).sort()).toEqual([...HOST_ALGS].sort());
  const lines = rows.map((r) => sw.sshHostKeyLine(r.pem));
  writeFileSync(known, lines.map((l) => `[127.0.0.1]:${port} ${l}\n`).join(''));
  // Each handler prints the same keys at its start.
  for (const r of relays.values()) {
    for (const l of lines) expect(r.lines).toContain(`zen-git relay: host ${l}`);
  }
}, 240_000);

afterAll(async () => {
  for (const r of relays.values()) {
    r.proc.kill('SIGTERM');
    await r.exited;
  }
  await t?.stop();
});

const g = (...a: Parameters<GitWorld['g']>) => t.g(...a);

describe('keys (§8.2)', () => {
  it("a member's key, added by them, logs in; a forged row and an unknown key don't", async () => {
    const add = await t.zenGit('alice', [
      'key',
      'add',
      t.fsUrl,
      keys.alice!.pub,
      '--device',
      t.w.user('alice').deviceFile,
    ]);
    expect(add.code, add.stderr).toBe(0);
    const list = await t.zenGit('alice', ['key', 'list', t.fsUrl]);
    expect(list.stdout).toContain(bytes.hex(t.w.user('alice').fp));
    // An empty repo's ref listing: the login and the command went through.
    await t.newRepo('alice', 'r1');
    await g('alice', ['push', '-q', url('r1'), 'main'], 'r1', sshEnv(keys.alice!.file));
    expect(await t.zenRefs('r1')).toEqual({
      'refs/heads/main': await g('alice', ['rev-parse', 'HEAD'], 'r1'),
    });

    // eve's key in a row naming bob, signed by alice: refused.
    const alice = identityOf('alice');
    const forged = keyRecord(sw, alice, 1, readFileSync(keys.eve!.pub, 'utf8'));
    alice.free();
    await putRow('alice', { ...forged, member: t.w.user('bob').fp });
    // mallory's key, naming alice, with a signature that isn't hers.
    const m = keyRecord(sw, testUser(9).identity, 1, readFileSync(keys.mallory!.pub, 'utf8'));
    await putRow('alice', { ...m, member: t.w.user('alice').fp });
    for (const k of ['eve', 'mallory', 'alice2']) {
      const r = await t.run('alice', ['ls-remote', url('r1')], '.', sshEnv(keys[k]!.file));
      expect(r.code, k).not.toBe(0);
      expect(r.stderr, k).toMatch(/Permission denied/);
    }
    const logged = [...relays.values()].flatMap((r) => r.lines).join('\n');
    expect(logged).toMatch(/signature isn't its member's/);
  });

  it('the importing route for a read-only member; key remove refuses at the next login', async () => {
    // carol (fs read) can't write ssh_keys: she signs, alice imports.
    const out = join(t.dir, 'carol.key.json');
    const signed = await t.zenGit('carol', [
      'key',
      'add',
      t.fsUrl,
      keys.carol!.pub,
      '--device',
      t.w.user('carol').deviceFile,
      '--out',
      out,
    ]);
    expect(signed.code, signed.stderr).toBe(0);
    const imp = await t.zenGit('alice', ['key', 'import', t.fsUrl, out]);
    expect(imp.code, imp.stderr).toBe(0);
    expect(
      (await t.run('carol', ['ls-remote', url('r1')], '.', sshEnv(keys.carol!.file))).code,
    ).toBe(0);

    // alice2: added, used, removed.
    await t.zenGit('alice', [
      'key',
      'add',
      t.fsUrl,
      keys.alice2!.pub,
      '--device',
      t.w.user('alice').deviceFile,
    ]);
    const env = sshEnv(keys.alice2!.file);
    expect((await t.run('alice', ['ls-remote', url('r1')], '.', env)).code).toBe(0);
    const fp = sw.sshPublicKey(readFileSync(keys.alice2!.pub, 'utf8')).fingerprint;
    const rm = await t.zenGit('alice', ['key', 'remove', t.fsUrl, fp]);
    expect(rm.code, rm.stderr).toBe(0);
    expect((await t.run('alice', ['ls-remote', url('r1')], '.', env)).code).not.toBe(0);
  });

  it("a member removed from the ACL can't log in with their key", async () => {
    const add = await t.zenGit('dave', [
      'key',
      'add',
      t.fsUrl,
      keys.dave!.pub,
      '--device',
      t.w.user('dave').deviceFile,
    ]);
    expect(add.code, add.stderr).toBe(0);
    const env = sshEnv(keys.dave!.file);
    expect((await t.run('dave', ['ls-remote', url('r1')], '.', env)).code).toBe(0);
    const fp = t.w.user('dave').fp;
    await t.w.admin.acl.update(testUser(1).identity, (doc) => {
      doc.members = doc.members.filter((x) => !bytes.equal(zw.fingerprint(x.identity), fp));
      doc.grants = doc.grants.filter((x) => !bytes.equal(x.subject, fp));
    });
    const r = await t.run('dave', ['ls-remote', url('r1')], '.', env);
    expect(r.code).not.toBe(0);
    expect(r.stderr).toMatch(/Permission denied/);
  });
});

describe('stock git through the relay (§8.2)', () => {
  it('clone, fetch and push with protocol v2; git-remote-zen both ways; fsck', async () => {
    const env = sshEnv(keys.alice!.file);
    const v2 = await t.run('alice', ['ls-remote', url('r1')], '.', {
      ...env,
      GIT_TRACE_PACKET: '1',
    });
    expect(v2.code, v2.stderr).toBe(0);
    expect(v2.stderr).toMatch(/< version 2/);
    // bob clones through the helper, pushes; alice fetches through the relay.
    await g('bob', ['clone', '-q', t.url('r1'), 'r1']);
    const bobs = await t.commit('bob', 'r1', 'bob through the helper');
    await g('bob', ['push', '-q', 'origin', 'main'], 'r1');
    await g('alice', ['pull', '-q', '--ff-only', url('r1'), 'main'], 'r1', env);
    expect(await g('alice', ['rev-parse', 'HEAD'], 'r1')).toBe(bobs);
    // alice pushes a tag through the relay; bob's helper fetch sees it.
    await g('alice', ['tag', 'v1'], 'r1');
    await g('alice', ['push', '-q', url('r1'), 'v1'], 'r1', env);
    await g('bob', ['fetch', '-q', '--tags'], 'r1');
    expect(await g('bob', ['rev-parse', 'v1^{commit}'], 'r1')).toBe(bobs);
    await g('alice', ['clone', '-q', url('r1'), 'r1-clone'], '.', env);
    expect(await g('alice', ['rev-parse', 'HEAD'], 'r1-clone')).toBe(bobs);
    expect(await g('alice', ['tag'], 'r1-clone')).toBe('v1');
    await g('alice', ['fsck', '--strict', '--no-dangling'], 'r1-clone');
  });

  it("a push's event names the handler's device and the member (field 6)", async () => {
    const seen: Map<number, unknown>[] = [];
    const h = t.db.consume(
      { group: 'relay-ci', topic: pushesTopic(t.db, 'ev'), mode: 'sequential', waitMs: 500 },
      (msg) => {
        if (msg.type === PUSH_EVENT) seen.push(msg.body as Map<number, unknown>);
      },
    );
    try {
      // alice's key pushes, through whichever handler.
      await t.newRepo('alice', 'ev', 1);
      const since = marks();
      await g('alice', ['push', '-q', url('ev'), 'main'], 'ev', sshEnv(keys.alice!.file));
      const r = await servingOf('receive-pack 1/ev', since);
      await until(() => seen.length >= 1, 30_000, 'the push event');
      const e = seen[0]!;
      expect(bytes.equal(e.get(6) as Uint8Array, t.w.user('alice').fp)).toBe(true);
      // The device is the handler's: its member's device.
      const dev = testUser(USERS.indexOf(r.who) + 2).device.fingerprint;
      expect(bytes.equal(e.get(2) as Uint8Array, dev)).toBe(true);
    } finally {
      await h.stop();
    }
  });
});

describe('rights (§8.2)', () => {
  it("carol (fs read) clones; her push is refused before git runs, and zen doesn't change", async () => {
    const env = sshEnv(keys.carol!.file);
    await g('carol', ['clone', '-q', url('r1'), 'r1-carol'], '.', env);
    const before = await readState(t.db, 'r1');
    await t.commit('carol', 'r1-carol', 'carol tries');
    const r = await t.run(
      'carol',
      ['push', '-q', 'origin', 'HEAD:refs/heads/carol'],
      'r1-carol',
      env,
    );
    expect(r.code).not.toBe(0);
    expect(r.stderr).toMatch(/zen: forbidden: receive-pack needs fs write/);
    const after = await readState(t.db, 'r1');
    expect(after.refs).toEqual(before.refs);
    expect(after.repo?.next_seq).toBe(before.repo?.next_seq);
  });

  it('a path naming another fs, a shell and another command are refused', async () => {
    const env = sshEnv(keys.alice!.file);
    const other = await t.run('alice', ['ls-remote', url('r1', 2)], '.', env);
    expect(other.code).not.toBe(0);
    expect(other.stderr).toMatch(/zen: 2\/r1: this service serves fs 1/);
    const cmd = sshCommand(keys.alice!.file).split(' ');
    for (const extra of [[], ['ls']]) {
      let code = 0;
      let err = '';
      try {
        execFileSync(cmd[0]!, [...cmd.slice(1), '-p', String(port), 'git@127.0.0.1', ...extra], {
          stdio: ['ignore', 'pipe', 'pipe'],
        });
      } catch (e) {
        code = (e as { status: number }).status;
        err = String((e as { stderr: Buffer }).stderr);
      }
      expect(code, extra.join(' ')).toBe(128);
      expect(err).toMatch(/^zen: /m);
    }
  });
});

describe('takeover (§8.2)', () => {
  /** Kill the relay serving `cmd` once git's stderr shows `progress`, then start it again. */
  async function killMid(
    who: string,
    args: string[],
    cwd: string,
    cmd: string,
    progress: RegExp,
  ): Promise<{ code: number; err: string }> {
    const since = marks();
    const run = spawnGit(who, args, cwd, sshEnv(keys[who]!.file));
    const r = await servingOf(cmd, since);
    await until(() => progress.test(run.err()) || run.proc.exitCode !== null, 60_000, 'progress');
    r.proc.kill('SIGKILL');
    await r.exited;
    relays.delete(r.who);
    const code = await run.exited;
    await startRelay(r.who);
    return { code, err: run.err() };
  }

  it('a clone cut mid-transfer fails with the message, or finishes; again, it succeeds', async () => {
    await t.newRepo('alice', 'big', 1);
    writeFileSync(join(t.member('alice').home, 'big', 'blob'), randomBytes(3 << 20));
    await g('alice', ['add', 'blob'], 'big');
    await g('alice', ['commit', '-q', '-m', 'three megabytes'], 'big');
    const env = sshEnv(keys.alice!.file);
    await g('alice', ['push', '-q', url('big'), 'main'], 'big', env);
    const tip = await g('alice', ['rev-parse', 'HEAD'], 'big');
    const r = await killMid(
      'alice',
      ['clone', '--progress', url('big'), 'big-cut'],
      '.',
      'upload-pack 1/big',
      /Receiving objects/,
    );
    if (r.code !== 0) expect(r.err).toContain(`zen: ${ORPHANED}`);
    console.log(`the cut clone: exit ${r.code}`);
    await g('alice', ['clone', '-q', url('big'), 'big-again'], '.', env);
    expect(await g('alice', ['rev-parse', 'HEAD'], 'big-again')).toBe(tip);
    await g('alice', ['fsck', '--strict', '--no-dangling'], 'big-again');
    // The next commands, each a connection of its own, work.
    expect((await t.run('alice', ['ls-remote', url('big')], '.', env)).code).toBe(0);
    await g('alice', ['fetch', '-q', url('big')], 'big-again', env);
  }, 180_000);

  it("a push cut mid-transfer leaves zen's ref old or new; the retry lands", async () => {
    const env = sshEnv(keys.alice!.file);
    const old = (await t.zenRefs('big'))['refs/heads/main'];
    writeFileSync(join(t.member('alice').home, 'big', 'blob2'), randomBytes(3 << 20));
    await g('alice', ['add', 'blob2'], 'big');
    await g('alice', ['commit', '-q', '-m', 'three more'], 'big');
    const tip = await g('alice', ['rev-parse', 'HEAD'], 'big');
    const r = await killMid(
      'alice',
      ['push', '--progress', url('big'), 'main'],
      'big',
      'receive-pack 1/big',
      /Writing objects/,
    );
    console.log(`the cut push: exit ${r.code}`);
    // Its hook may still be landing it: zen's ref is the old tip or the new one.
    const now = (await t.zenRefs('big'))['refs/heads/main'];
    expect([old, tip]).toContain(now);
    const again = await t.run('alice', ['push', url('big'), 'main'], 'big', env);
    expect(again.code, again.stderr).toBe(0);
    await until(
      async () => (await t.zenRefs('big'))['refs/heads/main'] === tip,
      30_000,
      'the new tip in zen',
    );
    await g('alice', ['clone', '-q', url('big'), 'big-after'], '.', env);
    expect(await g('alice', ['rev-parse', 'HEAD'], 'big-after')).toBe(tip);
    await g('alice', ['fsck', '--strict', '--no-dangling'], 'big-after');
  }, 180_000);
});

describe('host keys and memory', () => {
  it('both handlers serve the same host key; each one idle and at its peak', async () => {
    // StrictHostKeyChecking against the one known_hosts: each handler alone.
    const env = sshEnv(keys.alice!.file);
    for (const stop of ['alice', 'bob']) {
      const r = relays.get(stop)!;
      r.proc.kill('SIGTERM');
      await r.exited;
      relays.delete(stop);
      const ls = await t.run('alice', ['ls-remote', url('r1')], '.', env);
      expect(ls.code, `${stop} stopped: ${ls.stderr}`).toBe(0);
      await startRelay(stop);
    }
    // Memory: both fresh; alice's alone serves a clone of the 3 MB repo.
    const bob = relays.get('bob')!;
    bob.proc.kill('SIGTERM');
    await bob.exited;
    relays.delete('bob');
    const a = relays.get('alice')!;
    await new Promise((r) => setTimeout(r, 2000));
    const idle = rssOf(a.proc.pid!);
    const t0 = performance.now();
    await g('alice', ['clone', '-q', url('big'), 'big-mem'], '.', env);
    const cloneMs = Math.round(performance.now() - t0);
    const peak = rssOf(a.proc.pid!);
    // For comparison: git-remote-zen into carol's empty cache.
    const t1 = performance.now();
    await g('carol', ['clone', '-q', t.url('big'), 'big-helper']);
    const helperMs = Math.round(performance.now() - t1);
    console.log(
      `zen-git relay memory and time: ${JSON.stringify({ idleKb: idle.rss, peakKb: peak.hwm, cloneMs, helperMs, bytes: 6 << 20 })}`,
    );
    await startRelay('bob');
    expect(idle.rss).toBeGreaterThan(0);
  }, 120_000);
});

describe('OpenSSH 10.6p1, a hybrid user key', () => {
  const ssh = process.env.ZEN_TEST_SSH;
  it.skipIf(!ssh)('ssh-mldsa44-ed25519 for the user and the host: clones', async () => {
    const keygen = join(ssh!, '..', 'ssh-keygen');
    const k = keyPair('alice-pq', 'mldsa44-ed25519', keygen);
    const add = await t.zenGit('alice', [
      'key',
      'add',
      t.fsUrl,
      k.pub,
      '--device',
      t.w.user('alice').deviceFile,
    ]);
    expect(add.code, add.stderr).toBe(0);
    const env = sshEnv(k.file, ssh, ['HostKeyAlgorithms=ssh-mldsa44-ed25519']);
    await g('alice', ['clone', '-q', url('r1'), 'r1-pq'], '.', env);
    await g('alice', ['fsck', '--strict', '--no-dangling'], 'r1-pq');
  });
});
