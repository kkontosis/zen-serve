// The git bench (milestone 10 step 9; docs/STATS.md §5.8): push, clone and
// fetch through each way in (git-remote-zen, `zen-git serve` over SSH and
// over HTTP, `zen-git relay`) against plain git to a local bare repo, on
// this repository's history and on a large synthetic repo. It logs time,
// peak memory and disk; it asserts only that each clone is right.
//
//   ZEN_BENCH=1 ZEN_SERVE_BIN=target/release/zen-serve \
//     npx vitest run packages/git/test/bench.test.ts
//
// ZEN_GIT_BENCH_REPO=<a repo> picks the real history (default: this checkout,
// skipped when it is shallow); ZEN_GIT_BENCH_MB sizes the synthetic repo
// (default 100); ZEN_GIT_BENCH_RUNS the repeats (default 3);
// ZEN_GIT_BENCH_PATHS a subset of the paths (`relay,helper`); ZEN_GIT_BENCH_WINDOW
// the relayed service's input window (default 1 MiB); and
// ZEN_GIT_BENCH_KEEP=<file> keeps a copy of the server's store at the end.
import { spawnSync } from 'node:child_process';
import {
  closeSync,
  copyFileSync,
  mkdirSync,
  openSync,
  readFileSync,
  writeFileSync,
  writeSync,
} from 'node:fs';
import { join } from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { ROOT_DIR, until } from '../../../apps/shared/harness.js';
import { type TestSshKeys, testSshKeys } from '../../client/src/testing/index.js';
import {
  checkDisk,
  du,
  keystream,
  MiB,
  peakRss,
  prng,
  quantile,
  resetPeak,
} from '../../client/test/benchkit.js';
import { readState } from '../src/store.js';
import { GitWorld } from './world.js';

const ON = !!process.env.ZEN_BENCH;
const RUNS = Number(process.env.ZEN_GIT_BENCH_RUNS ?? 3);
const SYNTH_MB = Number(process.env.ZEN_GIT_BENCH_MB ?? 100);
const READ_ONLY = [{ rights: ['read' as const] }];
const ALL_PATHS = ['plain', 'helper', 'ssh', 'http', 'relay'] as const;
type Path = (typeof ALL_PATHS)[number];
/** `ZEN_GIT_BENCH_PATHS=relay,helper` runs only those. */
const PATHS: readonly Path[] = process.env.ZEN_GIT_BENCH_PATHS
  ? ALL_PATHS.filter((p) => process.env.ZEN_GIT_BENCH_PATHS!.split(',').includes(p))
  : ALL_PATHS;
/** `ZEN_GIT_BENCH_KEEP=<file>`: a copy of the server's store at the end, for inspection. */
const KEEP = process.env.ZEN_GIT_BENCH_KEEP;
/** The relayed service's input `window` (svc.md §2): 1 MiB, GIT.md's advice, unless `ZEN_GIT_BENCH_WINDOW`. */
const WINDOW = Number(process.env.ZEN_GIT_BENCH_WINDOW ?? 1_048_576);

let t: GitWorld;
let keys: TestSshKeys;
let serve: ReturnType<GitWorld['spawnZenGit']>;
let relay: ReturnType<GitWorld['spawnZenGit']>;
let sshPort = 0;
let httpPort = 0;
let relayPort = 0;

const home = (who: string) => t.member(who).home;
const g = (...a: Parameters<GitWorld['g']>) => t.g(...a);

/** OpenSSH for git: the test key only, `known` as the only known hosts. */
function sshEnv(known: string): NodeJS.ProcessEnv {
  const o = [
    'IdentitiesOnly=yes',
    'IdentityAgent=none',
    'BatchMode=yes',
    'StrictHostKeyChecking=yes',
    `UserKnownHostsFile=${known}`,
    'GlobalKnownHostsFile=/dev/null',
    'LogLevel=ERROR',
  ].flatMap((x) => ['-o', x]);
  return {
    GIT_SSH_COMMAND: ['ssh', '-F', '/dev/null', '-i', keys.userKeyFile, ...o].join(' '),
    GIT_SSH_VARIANT: 'ssh',
  };
}

/** Where `path` pushes and clones `repo`, and git's environment for it. */
function remote(path: Path, repo: string): { url: string; env: NodeJS.ProcessEnv } {
  switch (path) {
    case 'plain':
      return { url: `file://${join(home('alice'), 'plain', `${repo}.git`)}`, env: {} };
    case 'helper':
      return { url: t.url(repo), env: {} };
    case 'ssh':
      return {
        url: `ssh://git@127.0.0.1:${sshPort}/1/${repo}.git`,
        env: sshEnv(join(home('alice'), 'known_serve')),
      };
    case 'http':
      return { url: `http://127.0.0.1:${httpPort}/1/${repo}.git`, env: {} };
    case 'relay':
      return {
        url: `ssh://git@127.0.0.1:${relayPort}/1/${repo}.git`,
        env: sshEnv(join(home('alice'), 'known_relay')),
      };
  }
}

/** The member who clones through `path`: bob's empty cache for the helper. */
const cloner = (path: Path) => (path === 'helper' ? 'bob' : 'alice');

/** The long-running process that serves `path`, if any. */
function serverPid(path: Path): number | undefined {
  if (path === 'ssh' || path === 'http') return serve.proc.pid;
  if (path === 'relay') return relay.proc.pid;
  return undefined;
}

interface Measured {
  ms: number;
  /** Peak RSS in KiB: the helper and the hook (each the largest), the serving process, zen-serve. */
  helperKb?: number;
  hookKb?: number;
  serverKb?: number;
  zenServeKb?: number;
}

/** The largest maxRSS (KiB) of the Node processes in the RSS log whose line has `what`. */
function rssOf(log: string, what: string): number | undefined {
  const ks = log
    .split('\n')
    .filter((l) => l.includes(what))
    .map((l) => Number(l.split(' ').pop()));
  return ks.length ? Math.max(...ks) : undefined;
}

/** A process's current RSS, in bytes. */
function rss(pid: number): number {
  const m = /VmRSS:\s+(\d+) kB/.exec(readFileSync(`/proc/${pid}/status`, 'utf8'));
  return m ? Number(m[1]) * 1024 : Number.NaN;
}

/** Time `f` and the peaks of every process it ran. */
async function measure(path: Path, f: () => Promise<unknown>): Promise<Measured> {
  const pid = serverPid(path);
  writeFileSync(t.rssLog, '');
  if (pid) resetPeak(pid);
  resetPeak(t.w.server.pid);
  const t0 = performance.now();
  await f();
  const ms = Math.round(performance.now() - t0);
  const log = readFileSync(t.rssLog, 'utf8');
  const m: Measured = { ms, zenServeKb: Math.round(peakRss(t.w.server.pid) / 1024) };
  const helper = rssOf(log, 'git-remote-zen');
  const hook = rssOf(log, 'zen-git.mjs hook ');
  if (helper !== undefined) m.helperKb = helper;
  if (hook !== undefined) m.hookKb = hook;
  if (pid) m.serverKb = Math.round(peakRss(pid) / 1024);
  return m;
}

/** A bare clone's refs/heads/main and fsck: the bench's only assertions. */
async function check(who: string, dir: string, tip: string): Promise<void> {
  expect(await g(who, ['rev-parse', 'refs/heads/main'], dir)).toBe(tip);
  await g(who, ['fsck', '--strict', '--no-dangling'], dir);
}

/**
 * A synthetic repo in `dir` (bare), deterministic from its seed: 2,000
 * commits over 2,000 source-like files (each commit edits a few lines of
 * three), and `bins` incompressible 4 MiB files added along the way. Built
 * through `git fast-import`, then repacked as a pushed repo would be.
 */
async function synthetic(who: string, dir: string, bins: number): Promise<void> {
  const rnd = prng(0x5eed);
  const int = (n: number) => Math.floor(rnd() * n);
  const FILES = 2000;
  const COMMITS = 2000;
  const line = (f: number, j: number) =>
    `fn f${f}_${j}(x: u64) -> u64 { x.wrapping_mul(${int(1e9)}).rotate_left(${int(64)}) ^ ${int(1e9)} }`;
  const files = Array.from({ length: FILES }, (_, f) =>
    Array.from({ length: 80 }, (_, j) => line(f, j)),
  );
  const path = (f: number) => `src/m${f % 40}/f${f}.rs`;
  await g(who, ['init', '-q', '--bare', dir]);
  const stream = join(t.dir, 'synthetic.fi');
  const fd = openSync(stream, 'w');
  const put = (s: string | Uint8Array) => writeSync(fd, typeof s === 'string' ? Buffer.from(s) : s);
  const data = (b: Buffer) => {
    put(`data ${b.length}\n`);
    put(b);
    put('\n');
  };
  const every = bins ? Math.floor(COMMITS / bins) : 0;
  let bin = 0;
  for (let c = 0; c < COMMITS; c++) {
    const when = 1_700_000_000 + c * 60;
    put(`commit refs/heads/main\nmark :${c + 1}\n`);
    put(`author Bench <bench@zen.test> ${when} +0000\n`);
    put(`committer Bench <bench@zen.test> ${when} +0000\n`);
    data(Buffer.from(`commit ${c}\n`));
    if (c > 0) put(`from :${c}\n`);
    const touched = c === 0 ? files.map((_, f) => f) : [int(FILES), int(FILES), int(FILES)];
    for (const f of touched) {
      if (c > 0) {
        for (let k = 0; k < 2; k++) files[f]![int(80)] = line(f, int(1000));
      }
      put(`M 100644 inline ${path(f)}\n`);
      data(Buffer.from(`${files[f]!.join('\n')}\n`));
    }
    if (every && c % every === every - 1 && bin < bins) {
      put(`M 100644 inline assets/b${bin}.bin\ndata ${4 * MiB}\n`);
      for (const b of keystream(bin + 1, 0, 4 * MiB)) put(b);
      put('\n');
      bin++;
    }
  }
  closeSync(fd);
  const cwd = join(home(who), dir);
  const r = spawnSync('git', ['fast-import', '--quiet'], {
    cwd,
    env: t.member(who).env,
    stdio: [openSync(stream, 'r'), 'ignore', 'pipe'],
  });
  if (r.status !== 0) throw new Error(`fast-import: ${r.stderr}`);
  await g(who, ['repack', '-q', '-a', '-d', '-f'], dir);
}

/** `src` (bare) with 10 more commits on main, in a work tree `work`: their tip. */
async function tenMore(who: string, src: string, work: string): Promise<string> {
  await g(who, ['clone', '-q', '--no-local', src, work]);
  for (let i = 0; i < 10; i++) {
    const p = join(home(who), work, 'bench-more.txt');
    writeFileSync(p, `more ${i}\n${'y'.repeat(4000)}\n`, { flag: 'a' });
    await g(who, ['add', 'bench-more.txt'], work);
    await g(who, ['commit', '-q', '-m', `more ${i}`], work, {
      GIT_AUTHOR_DATE: `${1_800_000_000 + i} +0000`,
      GIT_COMMITTER_DATE: `${1_800_000_000 + i} +0000`,
    });
  }
  return g(who, ['rev-parse', 'HEAD'], work);
}

/** One run of one path on one repo: push (a new repo), clone, push 10 more, fetch. */
async function runOnce(
  label: string,
  path: Path,
  run: number,
  src: { dir: string; tip: string; work: string; tip10: string; branch: string },
) {
  const repo = `${label}-${path}-${run}`;
  const { url, env } = remote(path, repo);
  if (path === 'plain') await g('alice', ['init', '-q', '--bare', `plain/${repo}.git`]);
  const push = await measure(path, () =>
    g('alice', ['push', '-q', url, `${src.branch}:refs/heads/main`], src.dir, env),
  );
  const mirror =
    path === 'plain'
      ? du(join(home('alice'), 'plain', `${repo}.git`))
      : du(t.mirrorOf('alice', repo));
  const who = cloner(path);
  const into = `clone-${repo}.git`;
  const clone = await measure(path, () => g(who, ['clone', '-q', '--bare', url, into], '.', env));
  await check(who, into, src.tip);
  const push10 = await measure(path, () =>
    g('alice', ['push', '-q', url, 'HEAD:refs/heads/main'], src.work, env),
  );
  const fetch = await measure(path, () =>
    g(who, ['fetch', '-q', url, '+refs/heads/*:refs/heads/*'], into, env),
  );
  await check(who, into, src.tip10);
  // The packs zen holds for the repo (their plaintext bytes), and zen-serve's RSS now.
  const packs =
    path === 'plain'
      ? undefined
      : (await readState(t.db, repo)).packs.reduce((n, p) => n + p.size, 0);
  const zenServeKbAfter = Math.round(rss(t.w.server.pid) / 1024);
  // The store file's size after the run (redb keeps freed pages in its file).
  const storeFile = du(t.w.server.dataDir);
  const r = {
    label,
    path,
    run,
    push,
    clone,
    push10,
    fetch,
    packs,
    mirror,
    zenServeKbAfter,
    storeFile,
  };
  console.log(`git bench: ${JSON.stringify(r)}`);
  return r;
}

type Result = Awaited<ReturnType<typeof runOnce>>;

/** The median and range of each figure over the runs, one line per path. */
function summary(label: string, rs: Result[]): void {
  for (const path of PATHS) {
    const of = rs.filter((r) => r.path === path);
    const fig = (f: (r: Result) => number | undefined) => {
      const xs = of.map(f).filter((x): x is number => x !== undefined && Number.isFinite(x));
      if (!xs.length) return undefined;
      return { med: quantile(xs, 0.5), min: Math.min(...xs), max: Math.max(...xs) };
    };
    const out: Record<string, unknown> = { label, path, runs: of.length };
    for (const op of ['push', 'clone', 'push10', 'fetch'] as const) {
      out[`${op}Ms`] = fig((r) => r[op].ms);
      for (const k of ['helperKb', 'hookKb', 'serverKb', 'zenServeKb'] as const) {
        const v = fig((r) => r[op][k]);
        if (v) out[`${op}.${k}`] = v;
      }
    }
    out.packBytes = fig((r) => r.packs);
    out.zenServeKbAfter = fig((r) => r.zenServeKbAfter);
    out.mirrorBytes = fig((r) => r.mirror);
    console.log(`git bench summary: ${JSON.stringify(out)}`);
  }
}

async function benchRepo(label: string, dir: string): Promise<void> {
  const branch = await g('alice', ['symbolic-ref', '--short', 'HEAD'], dir);
  const tip = await g('alice', ['rev-parse', branch], dir);
  const work = `${label}-work`;
  const tip10 = await tenMore('alice', dir, work);
  const objects = await g('alice', ['count-objects', '-v'], dir);
  console.log(
    `git bench repo: ${JSON.stringify({ label, commits: Number(await g('alice', ['rev-list', '--count', branch], dir)), bytes: du(join(home('alice'), dir)), objects: objects.replace(/\n/g, ', ') })}`,
  );
  const rs: Result[] = [];
  // Path by path, so the server's disk growth (du moves in steps: redb grows
  // its file in regions) is taken over each path's runs together.
  const disk: Record<string, number> = {};
  for (const path of PATHS) {
    const before = du(t.w.server.dataDir);
    for (let run = 1; run <= RUNS; run++) {
      rs.push(await runOnce(label, path, run, { dir, tip, work, tip10, branch }));
    }
    disk[path] = Math.round((du(t.w.server.dataDir) - before) / RUNS);
  }
  console.log(`git bench disk: ${JSON.stringify({ label, serverBytesPerRun: disk })}`);
  summary(label, rs);
}

describe.skipIf(!ON)('git bench: the three ways in against plain git', () => {
  beforeAll(async () => {
    // Per run and path: the server's copy, the mirror and the clone; then the sources.
    checkDisk(SYNTH_MB * MiB * PATHS.length * RUNS * 3 + 1024 * MiB, 'the git bench');
    keys = testSshKeys();
    t = await GitWorld.start({
      users: ['alice', 'bob', 'ci'],
      grantsOf: { ci: READ_ONLY },
      writer: 'alice',
      reader: 'ci',
      services: [{ name: 'git', path: ['svc', 'git'], more: { window: WINDOW, idle_secs: 600 } }],
    });
    console.log(
      `git bench: zen-serve ${process.env.ZEN_SERVE_BIN ?? 'debug (the workspace build)'}`,
    );
    mkdirSync(join(home('alice'), 'plain'));
    // The local server: alice's key, its host keys, a token in her credential store.
    const serveDir = join(home('alice'), 'config', 'zen-git', 'serve');
    mkdirSync(serveDir, { recursive: true });
    writeFileSync(join(serveDir, 'authorized_keys'), `${keys.userLine}\n`);
    const base = `zen+http://localhost:${new URL(t.w.url).port}`;
    serve = t.spawnZenGit('alice', [
      'serve',
      base,
      '--ssh',
      '127.0.0.1:0',
      '--http',
      '127.0.0.1:0',
    ]);
    await until(() => serve.out.length >= 2 || serve.proc.exitCode !== null, 60_000);
    const port = (k: string) =>
      Number(
        serve.out
          .find((l) => l.startsWith(`${k} `))
          ?.split(':')
          .pop(),
      );
    sshPort = port('ssh');
    httpPort = port('http');
    writeFileSync(
      join(home('alice'), 'known_serve'),
      ['ssh_host_mldsa44-ed25519_key.pub', 'ssh_host_ed25519_key.pub']
        .map((f) => `[127.0.0.1]:${sshPort} ${readFileSync(join(serveDir, f), 'utf8').trim()}\n`)
        .join(''),
    );
    await g('alice', [
      'config',
      '--global',
      'credential.helper',
      `store --file=${join(home('alice'), 'credentials')}`,
    ]);
    const tok = await t.zenGit('alice', ['token', '--url', `http://127.0.0.1:${httpPort}`]);
    expect(tok.code, tok.stderr).toBe(0);
    // The relayed service: alice's handler alone, her key signed into ssh_keys.
    relayPort = t.w.servicePort('git');
    const add = await t.zenGit('alice', [
      'key',
      'add',
      t.fsUrl,
      `${keys.userKeyFile}.pub`,
      '--device',
      t.w.user('alice').deviceFile,
    ]);
    expect(add.code, add.stderr).toBe(0);
    relay = t.spawnZenGit('alice', ['relay', t.fsUrl]);
    await until(() => relay.out.includes('ready svc/git') || relay.proc.exitCode !== null, 60_000);
    const hostLines = relay.lines
      .filter((l) => l.startsWith('zen-git relay: host '))
      .map((l) => `[127.0.0.1]:${relayPort} ${l.slice('zen-git relay: host '.length)}\n`);
    expect(hostLines.length).toBeGreaterThan(0);
    writeFileSync(join(home('alice'), 'known_relay'), hostLines.join(''));
  }, 300_000);

  afterAll(async () => {
    for (const p of [serve, relay]) {
      if (p && p.proc.exitCode === null) {
        p.proc.kill('SIGTERM');
        await p.exited;
      }
    }
    if (t && KEEP) {
      await t.w.server.kill();
      copyFileSync(join(t.w.server.dataDir, 'data', 'zen.redb'), KEEP);
    }
    await t?.stop();
    keys?.cleanup();
  });

  it('this repository’s history', async () => {
    const repo = process.env.ZEN_GIT_BENCH_REPO ?? ROOT_DIR;
    const shallow = spawnSync('git', ['-C', repo, 'rev-parse', '--is-shallow-repository'], {
      encoding: 'utf8',
    }).stdout.trim();
    if (shallow === 'true') {
      console.log(
        `git bench: ${repo} is shallow; skipped (git fetch --unshallow, or ZEN_GIT_BENCH_REPO)`,
      );
      return;
    }
    await g('alice', ['clone', '-q', '--bare', '--no-local', repo, 'real-src.git']);
    await benchRepo('real', 'real-src.git');
  }, 7_200_000);

  it(`a synthetic repo of about ${SYNTH_MB} MB`, async () => {
    const bins = Math.max(0, Math.round((SYNTH_MB - 20) / 4));
    await synthetic('alice', 'synth-src.git', bins);
    await benchRepo('synth', 'synth-src.git');
  }, 7_200_000);
});
