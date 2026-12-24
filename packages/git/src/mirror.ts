// The mirror (spec/git.md §5, §6): a bare repository synced from zen and
// served by git's own upload-pack and receive-pack.
import { spawn } from 'node:child_process';
import {
  appendFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  renameSync,
  rmSync,
  writeFileSync,
} from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { bytes, type UnlockedFs } from '@zen/client';
import { cleanEnv, git } from './gitcmd.js';
import type { Opened } from './signin.js';
import { downloadPack, PackGone, type RepoState, readState } from './store.js';
import { GitError, type RepoUrl } from './url.js';

export { cleanEnv, git } from './gitcmd.js';

/** The mirror's path: `$XDG_CACHE_HOME/zen-git/<host>/<fs>/<repo>.git` (§6). */
export function mirrorPath(u: RepoUrl, env: NodeJS.ProcessEnv = process.env): string {
  const cache = env.XDG_CACHE_HOME || join(homedir(), '.cache');
  return join(cache, 'zen-git', encodeURIComponent(u.host), String(u.fs), `${u.repo}.git`);
}

/** The `RepoUrl` of a repo on `server` (an `https://` or `http://` origin), as `parseRepoUrl` gives it. */
export function repoUrl(server: string, fs: number, repo: string): RepoUrl {
  const u = new URL(server);
  const host = u.host.toLowerCase();
  const scheme = u.protocol === 'https:' ? 'zen' : 'zen+http';
  return {
    server: `${u.protocol}//${host}`,
    host,
    fs,
    repo,
    url: `${scheme}://${host}/${fs}/${repo}`,
  };
}

/** The `zen-git` bundle beside this one: the hook runs it. */
export function zenGitPath(): string {
  return fileURLToPath(new URL('./zen-git.mjs', import.meta.url));
}

/** A client's `GIT_PROTOCOL` that may be passed on (git.md §8.1). */
export const PROTOCOL = /^[a-z0-9=:.,]{1,64}$/;

/**
 * The environment of a git service on the mirror (§7): git's repository
 * variables removed, and what the hook needs. `protocol` is the client's
 * `GIT_PROTOCOL`, passed on when it is set and well-formed.
 */
export function serviceEnv(
  u: RepoUrl,
  m: string,
  protocol?: string,
  base: NodeJS.ProcessEnv = process.env,
): NodeJS.ProcessEnv {
  const env = cleanEnv(base);
  delete env.GIT_PROTOCOL;
  // Only the relayed service names a member (§8.2), in its own channels.
  delete env.ZEN_GIT_MEMBER;
  return {
    ...env,
    ZEN_GIT_URL: u.url,
    ZEN_GIT_MIRROR: m,
    ZEN_GIT_NODE: process.execPath,
    ZEN_GIT_HOOK: zenGitPath(),
    ...(protocol && PROTOCOL.test(protocol) ? { GIT_PROTOCOL: protocol } : {}),
  };
}

/** The hook script: it runs `zen-git hook` only under the helper (§7). */
const HOOK = `#!/bin/sh
# zen-git: a push is one zen transaction (spec/git.md §4). Only through git-remote-zen.
if [ -z "$ZEN_GIT_HOOK" ] || [ -z "$ZEN_GIT_URL" ]; then
  echo "zen: push to the zen:// URL, not into this mirror" >&2
  exit 1
fi
exec "$ZEN_GIT_NODE" "$ZEN_GIT_HOOK" hook
`;

/** Files the mirror keeps beside git's. */
const IMPORTED = 'zen-imported';
const TREE = 'zen-tree';
const PUSHED = 'zen-pushed';

/** Packs past which the mirror repacks itself (§6). */
export const LOCAL_REPACK = 16;

/** Create the mirror (or recreate it, if its format or zen's tree differs). */
export function initMirror(m: string, format: string, tree?: Uint8Array): void {
  if (existsSync(m)) {
    const fmt = git(['--git-dir', m, 'rev-parse', '--show-object-format']).trim();
    const t = readText(join(m, TREE));
    if (fmt === format && (!tree || !t || t === bytes.hex(tree))) {
      if (tree && !t) writeFileSync(join(m, TREE), bytes.hex(tree));
      return;
    }
    rmSync(m, { recursive: true, force: true });
  }
  mkdirSync(join(m, '..'), { recursive: true });
  git(['init', '-q', '--bare', `--object-format=${format}`, m]);
  for (const [k, v] of [
    ['uploadpack.allowFilter', 'true'],
    ['uploadpack.allowAnySHA1InWant', 'true'],
    ['receive.unpackLimit', '1'],
    ['receive.autogc', 'false'],
    ['gc.auto', '0'],
    ['core.logAllRefUpdates', 'false'],
  ] as const) {
    git(['--git-dir', m, 'config', k, v]);
  }
  writeFileSync(join(m, 'hooks', 'pre-receive'), HOOK, { mode: 0o755 });
  if (tree) writeFileSync(join(m, TREE), bytes.hex(tree));
}

function readText(p: string): string | undefined {
  try {
    return readFileSync(p, 'utf8').trim();
  } catch {
    return undefined;
  }
}

/** The pack hashes the mirror has imported (or pushed). */
export function imported(m: string): Set<string> {
  return new Set((readText(join(m, IMPORTED)) ?? '').split('\n').filter(Boolean));
}

function addImported(m: string, hash: string): void {
  appendFileSync(join(m, IMPORTED), `${hash}\n`);
}

/**
 * Sync the mirror to `state` (§5 steps 2–3): the missing packs in `seq`
 * order, each checked by `index-pack --strict`; then the refs and HEAD;
 * then a local repack past `LOCAL_REPACK` packs.
 */
export async function syncMirror(m: string, fs: UnlockedFs, state: RepoState): Promise<void> {
  const repo = state.repo;
  if (!repo) return;
  const have = imported(m);
  const tmp = join(m, 'zen-tmp');
  mkdirSync(tmp, { recursive: true });
  for (const p of state.packs) {
    if (have.has(p.hash)) continue;
    // A roll-up of packs the mirror has: their objects are here (§5 step 2).
    if (p.of?.length && p.of.every((h) => have.has(h))) {
      addImported(m, p.hash);
      have.add(p.hash);
      continue;
    }
    const pack = join(tmp, `${p.hash}.pack`);
    const idx = join(tmp, `${p.hash}.idx`);
    try {
      await downloadPack(fs, repo, p, pack);
      let got: string;
      try {
        got = git(['--git-dir', m, 'index-pack', '--strict', '-o', idx, pack])
          .trim()
          .split(/\s+/)
          .pop()!;
      } catch (e) {
        throw new GitError(`pack ${p.hash} (seq ${p.seq}) doesn't import: ${(e as Error).message}`);
      }
      if (got !== p.hash) throw new GitError(`pack ${p.hash}: its contents are pack ${got}`);
      const dst = join(m, 'objects', 'pack', `pack-${p.hash}`);
      renameSync(pack, `${dst}.pack`);
      renameSync(idx, `${dst}.idx`);
      addImported(m, p.hash);
      have.add(p.hash);
    } finally {
      rmSync(pack, { force: true });
      rmSync(idx, { force: true });
    }
  }
  setRefs(m, state);
  const packs = readdirSync(join(m, 'objects', 'pack')).filter((f) => f.endsWith('.pack'));
  if (packs.length > LOCAL_REPACK) git(['--git-dir', m, 'repack', '-a', '-d', '-q']);
}

/**
 * Read the state and sync the mirror to it (§5), creating the mirror if
 * needed (`format` for a repo zen doesn't have yet). A pack gone meanwhile
 * (a repack's gc) makes it read the state again, once.
 */
export async function syncRepo(
  m: string,
  z: Pick<Opened, 'db' | 'fs'>,
  repo: string,
  format: 'sha1' | 'sha256' = 'sha1',
  /** Tests: the first state to sync to (one read earlier). */
  first?: RepoState,
): Promise<RepoState> {
  for (let attempt = 0; ; attempt++) {
    const state = attempt === 0 && first ? first : await readState(z.db, repo);
    initMirror(m, state.repo?.format ?? format, state.repo?.tree);
    try {
      await syncMirror(m, z.fs, state);
      return state;
    } catch (e) {
      if (!(e instanceof PackGone) || attempt > 0) throw e;
    }
  }
}

/** The mirror's refs set to zen's, and HEAD (§5 step 3). */
function setRefs(m: string, state: RepoState): void {
  const have = refsOf(m);
  let cmds = '';
  for (const r of have.keys()) if (!state.refs.has(r)) cmds += `delete ${r}\n`;
  for (const [r, o] of state.refs) if (have.get(r) !== o) cmds += `update ${r} ${o}\n`;
  if (cmds) git(['--git-dir', m, 'update-ref', '--stdin'], { input: cmds });
  git(['--git-dir', m, 'symbolic-ref', 'HEAD', state.repo!.head]);
}

/** The mirror's refs: name → oid. */
export function refsOf(m: string, env?: NodeJS.ProcessEnv): Map<string, string> {
  const out = git(['--git-dir', m, 'for-each-ref', '--format=%(objectname) %(refname)'], {
    ...(env ? { env } : {}),
  });
  const refs = new Map<string, string>();
  for (const line of out.split('\n')) {
    const at = line.indexOf(' ');
    if (at > 0) refs.set(line.slice(at + 1), line.slice(0, at));
  }
  return refs;
}

/** The hook records the pack it pushed: its hash and the tips it brings. */
export function recordPushed(m: string, hash: string, tips: string[]): void {
  writeFileSync(join(m, PUSHED), [hash, ...tips].join('\n'));
}

/**
 * After `receive-pack`: a pack the hook pushed counts as imported when the
 * mirror has its tips (the quarantine was moved in), else it is left to the
 * next sync to download.
 */
export function settlePushed(m: string): void {
  const p = join(m, PUSHED);
  const lines = (readText(p) ?? '').split('\n').filter(Boolean);
  rmSync(p, { force: true });
  const [hash, ...tips] = lines;
  if (!hash) return;
  for (const t of tips) {
    try {
      git(['--git-dir', m, 'cat-file', '-e', t]);
    } catch {
      return;
    }
  }
  addImported(m, hash);
}

// ------------------------------------------------------------------ the lock

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

function alive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch (e) {
    return (e as NodeJS.ErrnoException).code === 'EPERM';
  }
}

/**
 * Hold the mirror exclusively (§6): a directory `<mirror>.lock` holding the
 * holder's pid, taken over when that pid is gone. Returns the release.
 */
export async function lockMirror(m: string, timeoutMs = 600_000): Promise<() => void> {
  const dir = `${m}.lock`;
  mkdirSync(join(m, '..'), { recursive: true });
  const end = Date.now() + timeoutMs;
  let since = 0;
  for (;;) {
    try {
      mkdirSync(dir);
      writeFileSync(join(dir, 'pid'), String(process.pid));
      let held = true;
      const release = () => {
        if (!held) return;
        held = false;
        process.off('exit', release);
        rmSync(dir, { recursive: true, force: true });
      };
      process.on('exit', release);
      return release;
    } catch (e) {
      if ((e as NodeJS.ErrnoException).code !== 'EEXIST') throw e;
    }
    const pid = Number(readText(join(dir, 'pid')));
    if (pid > 0) {
      since = 0;
      if (!alive(pid)) {
        rmSync(dir, { recursive: true, force: true });
        continue;
      }
    } else {
      // Made, its pid not written yet; a holder that died there leaves it so.
      since ||= Date.now();
      if (Date.now() - since > 10_000) {
        rmSync(dir, { recursive: true, force: true });
        continue;
      }
    }
    if (Date.now() > end) throw new GitError(`the mirror ${m} stays locked by pid ${pid || '?'}`);
    await sleep(50);
  }
}

/** Run a git service on the mirror with stdio inherited; resolves with its exit code. */
export function runService(
  service: 'upload-pack' | 'receive-pack',
  m: string,
  env: NodeJS.ProcessEnv,
): Promise<number> {
  return new Promise((ok, fail) => {
    const c = spawn('git', [service, m], { stdio: 'inherit', env });
    c.once('error', fail);
    c.once('exit', (code, sig) => ok(code ?? (sig ? 128 : 1)));
  });
}
