// The local server's smart HTTP side (spec/git.md §8.1): `git http-backend`
// as a CGI child on the mirrors, behind a `Host` check (DNS rebinding) and
// Basic auth with a token from `zen-git token`.
import { spawn } from 'node:child_process';
import { createHash, timingSafeEqual } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import { createServer, type IncomingMessage, type Server, type ServerResponse } from 'node:http';
import { dirname, join } from 'node:path';
import {
  lockMirror,
  mirrorPath,
  PROTOCOL,
  repoUrl,
  serviceEnv,
  settlePushed,
  syncRepo,
} from './mirror.js';
import type { ServeContext } from './serve-ssh.js';
import { errText } from './signin.js';
import { GitError, parseFsId, validRepoName } from './url.js';

/** The names `Host` may carry, without `--allow-host` (§8.1). */
const LOOPBACK = ['localhost', '127.0.0.1', '[::1]'];

/** `Host`'s name, lowercase, without the port. */
export function hostName(h: string | undefined): string | undefined {
  if (!h) return undefined;
  const m = /^(\[[0-9a-f:.]+\]|[a-z0-9.-]+)(?::\d{1,5})?$/i.exec(h.trim());
  return m ? m[1]!.toLowerCase() : undefined;
}

/** The tokens' hashes from `tokens` (hex SHA-256, one per line). */
function tokenHashes(file: string): Buffer[] {
  let text: string;
  try {
    text = readFileSync(file, 'utf8');
  } catch {
    return [];
  }
  return text
    .split('\n')
    .map((l) => l.trim())
    .filter((l) => /^[0-9a-f]{64}$/.test(l))
    .map((l) => Buffer.from(l, 'hex'));
}

/** Whether Basic auth's password is a token (§8.1), compared by hash in constant time. */
function authorized(header: string | undefined, file: string): boolean {
  const m = /^Basic\s+([A-Za-z0-9+/=]+)$/i.exec(header ?? '');
  if (!m) return false;
  const creds = Buffer.from(m[1]!, 'base64').toString('utf8');
  const at = creds.indexOf(':');
  if (at < 0) return false;
  const h = createHash('sha256')
    .update(creds.slice(at + 1))
    .digest();
  let ok = false;
  for (const t of tokenHashes(file)) if (timingSafeEqual(t, h)) ok = true;
  return ok;
}

const PATH = /^\/([0-9]+)\/([^/]+)\.git(\/info\/refs|\/git-upload-pack|\/git-receive-pack)$/;

/** A smart HTTP request's repo and what it asks, or undefined (§8.1). */
export function parseHttpPath(
  method: string,
  path: string,
  query: URLSearchParams,
): { fs: number; repo: string; what: 'refs' | 'upload-pack' | 'receive-pack' } | undefined {
  const m = PATH.exec(path);
  if (!m) return undefined;
  const fs = parseFsId(m[1]!);
  const repo = m[2]!;
  if (fs === undefined || !validRepoName(repo)) return undefined;
  if (m[3] === '/info/refs') {
    const s = query.get('service');
    if (method !== 'GET' || (s !== 'git-upload-pack' && s !== 'git-receive-pack')) return undefined;
    return { fs, repo, what: 'refs' };
  }
  if (method !== 'POST') return undefined;
  return { fs, repo, what: m[3] === '/git-upload-pack' ? 'upload-pack' : 'receive-pack' };
}

function plain(
  res: ServerResponse,
  code: number,
  text: string,
  headers: Record<string, string> = {},
): void {
  res.writeHead(code, { 'content-type': 'text/plain; charset=utf-8', ...headers });
  res.end(`${text}\n`);
}

/** The HTTP server (not listening yet). */
export function gitHttp(ctx: ServeContext, allowHosts: string[]): Server {
  const hosts = new Set([...LOOPBACK, ...allowHosts.map((h) => h.toLowerCase())]);
  const tokens = join(ctx.dir, 'tokens');
  return createServer((req, res) => {
    handle(ctx, hosts, tokens, req, res).catch((e) => {
      ctx.log(`http ${req.method} ${req.url}: ${errText(e)}`);
      if (!res.headersSent) plain(res, 500, `zen: ${errText(e)}`);
      else res.destroy();
    });
  });
}

async function handle(
  ctx: ServeContext,
  hosts: Set<string>,
  tokens: string,
  req: IncomingMessage,
  res: ServerResponse,
): Promise<void> {
  // DNS rebinding: only the names of this machine (§8.1), checked first.
  const name = hostName(req.headers.host);
  if (!name || !hosts.has(name)) {
    plain(res, 421, 'zen: this server answers only for localhost (spec/git.md §8.1)');
    return;
  }
  if (!authorized(req.headers.authorization, tokens)) {
    plain(res, 401, 'zen: a token from "zen-git token" is needed', {
      'www-authenticate': 'Basic realm="zen-git"',
    });
    return;
  }
  const url = new URL(req.url ?? '/', 'http://localhost');
  const p = parseHttpPath(req.method ?? '', url.pathname, url.searchParams);
  if (!p) {
    plain(res, 404, 'zen: not a repo path: /<fs>/<repo>.git/… (spec/git.md §8.1)');
    return;
  }
  const u = repoUrl(ctx.server, p.fs, p.repo);
  const m = mirrorPath(u, ctx.env);
  const push = p.what === 'receive-pack' || url.searchParams.get('service') === 'git-receive-pack';
  let release: (() => void) | undefined;
  if (p.what === 'refs' || p.what === 'receive-pack') {
    release = await lockMirror(m);
  }
  if (p.what === 'receive-pack') ctx.pushes++;
  try {
    if (release) {
      let state: Awaited<ReturnType<typeof syncRepo>>;
      try {
        state = await ctx.sessions.use(p.fs, (z) => syncRepo(m, z, p.repo, 'sha1'));
      } catch (e) {
        if (e instanceof GitError) {
          plain(res, 404, `zen: ${e.message}`);
          return;
        }
        throw e;
      }
      if (!state.repo && !push) {
        plain(res, 404, `zen: ${p.fs}/${p.repo}: no such repo (a first push creates it)`);
        return;
      }
      // info/refs syncs, then lets go (§8.1).
      if (p.what === 'refs') {
        release();
        release = undefined;
      }
    } else if (!existsSync(m)) {
      plain(res, 404, `zen: ${p.fs}/${p.repo}: no such repo`);
      return;
    }
    const protocol = req.headers['git-protocol'];
    await backend(
      ctx,
      req,
      res,
      dirname(dirname(m)),
      url,
      serviceEnv(
        u,
        m,
        typeof protocol === 'string' && PROTOCOL.test(protocol) ? protocol : undefined,
        ctx.env,
      ),
    );
    if (p.what === 'receive-pack') settlePushed(m);
  } finally {
    release?.();
    if (p.what === 'receive-pack') ctx.pushes--;
  }
}

/** Run `git http-backend` for the request: the body in, the CGI's headers parsed off its output. */
function backend(
  ctx: ServeContext,
  req: IncomingMessage,
  res: ServerResponse,
  root: string,
  url: URL,
  env: NodeJS.ProcessEnv,
): Promise<void> {
  return new Promise((ok, fail) => {
    const cgi: NodeJS.ProcessEnv = {
      ...env,
      GIT_PROJECT_ROOT: root,
      GIT_HTTP_EXPORT_ALL: '1',
      // http-backend refuses receive-pack without an authenticated user.
      REMOTE_USER: 'zen',
      REMOTE_ADDR: req.socket.remoteAddress ?? '',
      REQUEST_METHOD: req.method ?? 'GET',
      PATH_INFO: url.pathname,
      QUERY_STRING: url.search.slice(1),
      CONTENT_TYPE: req.headers['content-type'] ?? '',
      ...(req.headers['content-length'] ? { CONTENT_LENGTH: req.headers['content-length'] } : {}),
      ...(req.headers['content-encoding']
        ? { HTTP_CONTENT_ENCODING: req.headers['content-encoding'] }
        : {}),
    };
    const c = spawn('git', ['http-backend'], { env: cgi, stdio: ['pipe', 'pipe', 'pipe'] });
    let err = '';
    c.stderr!.on('data', (b: Buffer) => {
      if (err.length < 4096) err += b.toString();
    });
    c.stdin!.on('error', () => {});
    req.pipe(c.stdin!);
    let head = Buffer.alloc(0);
    let started = false;
    c.stdout!.on('data', (b: Buffer) => {
      if (started) {
        if (!res.write(b)) {
          c.stdout!.pause();
          res.once('drain', () => c.stdout!.resume());
        }
        return;
      }
      head = Buffer.concat([head, b]);
      const crlf = head.indexOf('\r\n\r\n');
      const lf = head.indexOf('\n\n');
      const at = crlf >= 0 && (lf < 0 || crlf < lf) ? crlf : lf;
      if (at < 0) {
        if (head.length > 65_536) c.kill('SIGKILL');
        return;
      }
      const sep = at === crlf ? 4 : 2;
      let status = 200;
      const headers: Record<string, string> = {};
      for (const line of head.subarray(0, at).toString('latin1').split(/\r?\n/)) {
        const i = line.indexOf(':');
        if (i <= 0) continue;
        const k = line.slice(0, i).trim().toLowerCase();
        const v = line.slice(i + 1).trim();
        if (k === 'status') status = Number.parseInt(v, 10) || 500;
        else headers[k] = v;
      }
      res.writeHead(status, headers);
      started = true;
      const rest = head.subarray(at + sep);
      if (rest.length) res.write(rest);
    });
    res.once('close', () => {
      if (c.exitCode === null) c.kill('SIGKILL');
    });
    c.once('error', fail);
    c.once('close', (code) => {
      if (!started) {
        ctx.log(`git http-backend exited ${code}: ${err.trim()}`);
        plain(res, 500, `zen: git http-backend: ${err.trim() || `exit ${code}`}`);
      } else {
        res.end();
      }
      ok();
    });
  });
}
