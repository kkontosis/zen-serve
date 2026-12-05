// `zen-git serve` (spec/git.md §8.1): the local server. SSH through the SSH
// engine on a local socket, smart HTTP through `git http-backend`, both on
// the mirrors that git-remote-zen uses, signed in through the vault.
import { createHash, randomBytes } from 'node:crypto';
import {
  appendFileSync,
  chmodSync,
  existsSync,
  mkdirSync,
  readFileSync,
  writeFileSync,
} from 'node:fs';
import type { Server } from 'node:http';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { type LocalServer, listen, loadSvcWasm, type SshStep, ssh } from '@zen/svc';
import { gitHttp } from './serve-http.js';
import { gitSsh, type ServeContext } from './serve-ssh.js';
import { Sessions } from './sessions.js';
import { openVault } from './signin.js';
import { GitError } from './url.js';

/** The server's directory: `$XDG_CONFIG_HOME/zen-git/serve` (§8.1). */
export function serveDir(env: NodeJS.ProcessEnv = process.env): string {
  const config = env.XDG_CONFIG_HOME || join(homedir(), '.config');
  return join(config, 'zen-git', 'serve');
}

/** An address: `ADDR:PORT`, `[v6]:PORT`, or `off` (undefined). */
export function parseAddr(s: string): { host: string; port: number } | undefined {
  if (s === 'off') return undefined;
  const m = /^(\[[0-9a-fA-F:.]+\]|[^:]+):(\d{1,5})$/.exec(s);
  const port = m ? Number(m[2]) : Number.NaN;
  if (!m || port > 65_535) throw new GitError(`${s}: expected ADDR:PORT, or off`);
  const host = m[1]!.startsWith('[') ? m[1]!.slice(1, -1) : m[1]!;
  return { host, port };
}

/** The format an address is printed in. */
const show = (host: string, port: number) => `${host.includes(':') ? `[${host}]` : host}:${port}`;

/** Make the private directory and its host keys, once (§8.1). */
async function hostKeys(dir: string): Promise<string[]> {
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  const sw = await loadSvcWasm();
  const keys: string[] = [];
  for (const [file, alg] of [
    ['ssh_host_mldsa44-ed25519_key', 'ssh-mldsa44-ed25519'],
    ['ssh_host_ed25519_key', 'ssh-ed25519'],
  ] as const) {
    const p = join(dir, file);
    if (!existsSync(p)) {
      writeFileSync(p, sw.sshGenerateHostKey(alg), { mode: 0o600, flag: 'wx' });
      writeFileSync(`${p}.pub`, `${sw.sshHostKeyLine(readFileSync(p, 'utf8'))}\n`, { mode: 0o644 });
    }
    keys.push(readFileSync(p, 'utf8'));
  }
  return keys;
}

export interface ServeOptions {
  /** The zen server's origin (`https://…` or `http://…`). */
  server: string;
  ssh?: { host: string; port: number } | undefined;
  http?: { host: string; port: number } | undefined;
  allowHosts?: string[];
  dir?: string;
  env?: NodeJS.ProcessEnv;
  log?: (line: string) => void;
}

export interface Serving {
  ssh?: { host: string; port: number };
  http?: { host: string; port: number };
  /** Stop listening, wait up to `graceMs` for pushes in flight, then end. */
  stop(graceMs?: number): Promise<void>;
}

/** Start the local server. */
export async function serve(o: ServeOptions): Promise<Serving> {
  const env = o.env ?? process.env;
  const dir = o.dir ?? serveDir(env);
  const log = o.log ?? ((l: string) => process.stderr.write(`zen-git serve: ${l}\n`));
  const keys = await hostKeys(dir);
  const ctx: ServeContext = {
    server: o.server,
    sessions: new Sessions(o.server, openVault()),
    dir,
    env,
    log,
    pushes: 0,
  };
  let sshSrv: LocalServer | undefined;
  let httpSrv: Server | undefined;
  const out: Serving = { stop: async () => {} };
  try {
    if (o.ssh) {
      const sw = await loadSvcWasm();
      let wake = (_: string) => {};
      const g = gitSsh(ctx, sw, (k) => wake(k));
      sshSrv = await listen<SshStep>({
        layer: ssh({ hostKey: keys, env: ['GIT_PROTOCOL'] }),
        handler: g.handler,
        onClose: g.onClose,
        onError: (e) => log(`ssh: ${e instanceof Error ? e.message : String(e)}`),
        host: o.ssh.host,
        port: o.ssh.port,
      });
      wake = (k) => sshSrv!.wake(k);
      out.ssh = sshSrv.address;
    }
    if (o.http) {
      const s = gitHttp(ctx, o.allowHosts ?? []);
      httpSrv = s;
      await new Promise<void>((ok, fail) => {
        s.once('error', fail);
        s.listen(o.http!.port, o.http!.host, () => {
          s.off('error', fail);
          ok();
        });
      });
      const a = s.address();
      out.http = { host: o.http.host, port: typeof a === 'object' && a ? a.port : 0 };
    }
  } catch (e) {
    await sshSrv?.close();
    httpSrv?.close();
    await ctx.sessions.close();
    throw e;
  }
  let stopping: Promise<void> | undefined;
  out.stop = (graceMs = 30_000) => {
    stopping ??= (async () => {
      const closed = httpSrv ? new Promise<void>((r) => httpSrv!.close(() => r())) : undefined;
      await sshSrv?.unlisten();
      const end = Date.now() + graceMs;
      while (ctx.pushes > 0 && Date.now() < end) await new Promise((r) => setTimeout(r, 100));
      await sshSrv?.close();
      httpSrv?.closeAllConnections();
      await closed;
      await ctx.sessions.close();
    })();
    return stopping;
  };
  return out;
}

/** `zen-git serve`'s output lines, once it listens. */
export function listening(s: Serving): string {
  return [
    ...(s.ssh ? [`ssh ${show(s.ssh.host, s.ssh.port)}`] : []),
    ...(s.http ? [`http ${show(s.http.host, s.http.port)}`] : []),
  ]
    .map((l) => `${l}\n`)
    .join('');
}

/** A new token (§8.1): its hash added to `tokens`; the token returned. */
export function newToken(dir = serveDir()): string {
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  const token = randomBytes(32).toString('base64url');
  const file = join(dir, 'tokens');
  appendFileSync(file, `${createHash('sha256').update(token).digest('hex')}\n`, { mode: 0o600 });
  chmodSync(file, 0o600);
  return token;
}
