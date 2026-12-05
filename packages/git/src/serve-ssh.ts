// The local server's SSH side (spec/git.md §8.1): an `SshStep` handler for
// `ssh()`, served on a local socket by `listen()` (svc.md §7.3). Logins are
// answered from `authorized_keys`; each channel's `exec` of
// `git-upload-pack` or `git-receive-pack` syncs the mirror, as the helper
// does, and runs git's own service on it, its pipes joined to the channel.
import { type ChildProcess, spawn } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { bytes } from '@zen/client';
import type { SshChannel, SshKey, SshStep, SvcWasm } from '@zen/svc';
import { lockMirror, mirrorPath, repoUrl, serviceEnv, settlePushed, syncRepo } from './mirror.js';
import type { Sessions } from './sessions.js';
import { errText } from './signin.js';
import { GitError, parseFsId, validRepoName } from './url.js';

/** What the SSH and HTTP sides share. */
export interface ServeContext {
  /** The zen server's origin. */
  server: string;
  sessions: Sessions;
  /** The server's directory: `authorized_keys`, `tokens`, the host keys. */
  dir: string;
  /** The environment git and the hook run with (the mirrors' `XDG_CACHE_HOME`, the vault). */
  env: NodeJS.ProcessEnv;
  log(line: string): void;
  /** `receive-pack`s running: a stop waits for them. */
  pushes: number;
}

/** `/<fs>/<repo>[.git]` or `<fs>/<repo>[.git]` (git's scp form), or undefined (§8.1). */
export function parsePath(p: string): { fs: number; repo: string } | undefined {
  const parts = (p.startsWith('/') ? p.slice(1) : p).split('/');
  if (parts.length !== 2) return undefined;
  const fs = parseFsId(parts[0]!);
  const name = parts[1]!.endsWith('.git') ? parts[1]!.slice(0, -4) : parts[1]!;
  if (fs === undefined || !validRepoName(name)) return undefined;
  return { fs, repo: name };
}

const COMMAND = /^git[- ](upload-pack|receive-pack) '([^']*)'$/;

/** A command git's SSH transport sends, or the reason it is refused. */
export function parseCommand(
  cmd: string,
): { service: 'upload-pack' | 'receive-pack'; fs: number; repo: string } | string {
  const m = COMMAND.exec(cmd);
  if (!m) return 'only git-upload-pack and git-receive-pack are served (spec/git.md §8.1)';
  const p = parsePath(m[2]!);
  if (!p) return `${m[2]}: expected /<fs>/<repo>[.git] (spec/git.md §8.1)`;
  return { service: m[1] as 'upload-pack' | 'receive-pack', ...p };
}

/** The fingerprints of the keys in `authorized_keys` (OpenSSH's format; options ignored). */
function authorizedKeys(sw: SvcWasm, file: string): Set<string> | undefined {
  let text: string;
  try {
    text = readFileSync(file, 'utf8');
  } catch {
    return undefined;
  }
  const fps = new Set<string>();
  for (const raw of text.split('\n')) {
    const line = raw.trim();
    if (!line || line.startsWith('#')) continue;
    const t = line.split(/\s+/);
    const at = t.findIndex((w) => /^(ssh-|ecdsa-|sk-)/.test(w));
    if (at < 0 || !t[at + 1]) continue;
    try {
      fps.add(sw.sshPublicKey(`${t[at]} ${t[at + 1]}`).fingerprint);
    } catch {
      // A key type the engine doesn't take: never matches.
    }
  }
  return fps;
}

/** Output held for a channel before the child is paused. */
const HELD = 1 << 20;

/** One channel's git service: its sync, its child, and the pipes between. */
class GitChannel {
  private child: ChildProcess | undefined;
  private readonly out: { err: boolean; b: Uint8Array }[] = [];
  private outBytes = 0;
  private paused = false;
  private open = 2;
  private code: number | undefined;
  private error: string | undefined;
  private stdinBlocked = false;
  private stdinEnded = false;
  private gone = false;
  done = false;

  constructor(
    private readonly ctx: ServeContext,
    private readonly wake: () => void,
    readonly service: 'upload-pack' | 'receive-pack',
    readonly fs: number,
    readonly repo: string,
    readonly protocol: string | undefined,
  ) {}

  /** A channel refused at once. */
  static refused(ctx: ServeContext, wake: () => void, why: string): GitChannel {
    const g = new GitChannel(ctx, wake, 'upload-pack', 0, '', undefined);
    g.error = why;
    return g;
  }

  async start(): Promise<void> {
    const { ctx } = this;
    const u = repoUrl(ctx.server, this.fs, this.repo);
    const m = mirrorPath(u, ctx.env);
    const push = this.service === 'receive-pack';
    if (push) ctx.pushes++;
    let release: (() => void) | undefined;
    let settled = false;
    const settle = () => {
      if (settled) return;
      settled = true;
      release?.();
      if (push) ctx.pushes--;
    };
    try {
      release = await lockMirror(m);
      const state = await ctx.sessions.use(this.fs, (z) => syncRepo(m, z, this.repo, 'sha1'));
      if (!state.repo && !push) {
        throw new GitError(`${this.fs}/${this.repo}: no such repo (a first push creates it)`);
      }
      // upload-pack reads without the lock (§6).
      if (!push) {
        release();
        release = undefined;
      }
      if (this.gone) {
        settle();
        return;
      }
      const c = spawn('git', [this.service, m], {
        env: serviceEnv(u, m, this.protocol, ctx.env),
        stdio: ['pipe', 'pipe', 'pipe'],
      });
      this.child = c;
      c.stdin!.on('error', () => {});
      for (const [s, err] of [
        [c.stdout!, false],
        [c.stderr!, true],
      ] as const) {
        s.on('data', (b: Buffer) => this.held(err, b));
        s.on('end', () => {
          this.open--;
          this.wake();
        });
      }
      c.once('error', (e) => {
        this.error ??= errText(e);
        this.code ??= 128;
        this.open = 0;
        settle();
        this.wake();
      });
      c.once('close', (code, sig) => {
        this.code = code ?? (sig ? 128 : 1);
        if (push) settlePushed(m);
        settle();
        this.wake();
      });
    } catch (e) {
      settle();
      this.error = errText(e);
      if (!(e instanceof GitError)) ctx.log(`${this.fs}/${this.repo}: ${this.error}`);
    }
    this.wake();
  }

  private held(err: boolean, b: Uint8Array): void {
    if (this.gone) return;
    this.out.push({ err, b });
    this.outBytes += b.length;
    if (this.outBytes > HELD && !this.paused) {
      this.paused = true;
      this.child?.stdout?.pause();
      this.child?.stderr?.pause();
    }
    this.wake();
  }

  /** Move bytes between the channel and the child; end the channel once the child has. */
  step(ch: SshChannel): void {
    if (this.done) return;
    if (ch.closed) {
      this.close();
      return;
    }
    while (this.out.length) {
      const o = this.out[0]!;
      const n = o.err ? ch.stderr(o.b) : ch.write(o.b);
      this.outBytes -= n;
      if (n < o.b.length) {
        o.b = o.b.subarray(n);
        break;
      }
      this.out.shift();
    }
    if (this.paused && this.outBytes <= HELD / 2) {
      this.paused = false;
      this.child?.stdout?.resume();
      this.child?.stderr?.resume();
    }
    if (this.error !== undefined && !this.child) {
      ch.stderr(`zen: ${this.error}\n`);
      this.finish(ch, 128);
      return;
    }
    const c = this.child;
    if (c && !this.stdinEnded) {
      const d = ch.data;
      if (this.code !== undefined) {
        // The service is over: what the client still sends goes nowhere.
        if (d.length) ch.ack(d.length);
      } else if (d.length && !this.stdinBlocked) {
        const ok = c.stdin!.write(Buffer.from(d));
        ch.ack(d.length);
        if (!ok) {
          this.stdinBlocked = true;
          c.stdin!.once('drain', () => {
            this.stdinBlocked = false;
            this.wake();
          });
        }
      }
      if (ch.eof && ch.data.length === 0) {
        this.stdinEnded = true;
        c.stdin!.end();
      }
    }
    if (this.code !== undefined && this.open <= 0 && this.out.length === 0) {
      this.finish(ch, this.code);
    }
  }

  private finish(ch: SshChannel, code: number): void {
    ch.exit(code);
    ch.close();
    this.done = true;
  }

  /**
   * The channel or the connection is gone: `upload-pack` is killed;
   * `receive-pack`'s input ends, and a push already in its hook finishes
   * (its zen transaction is atomic).
   */
  close(): void {
    this.gone = true;
    this.done = true;
    this.out.length = 0;
    const c = this.child;
    if (!c || this.code !== undefined) return;
    if (this.service === 'upload-pack') c.kill('SIGKILL');
    else {
      c.stdout?.resume();
      c.stderr?.resume();
      c.stdin?.end();
    }
  }
}

/** The SSH handler and its connection hooks, for `listen()`. */
export function gitSsh(
  ctx: ServeContext,
  sw: SvcWasm,
  wake: (key: string) => void,
): { handler: (c: SshStep) => void; onClose: (conn: Uint8Array) => void } {
  const conns = new Map<string, { chans: Map<number, GitChannel>; env: Map<number, string> }>();
  const keysFile = join(ctx.dir, 'authorized_keys');
  let warned = false;
  const allowed = (k: SshKey): boolean => {
    const fps = authorizedKeys(sw, keysFile);
    if (!fps) {
      if (!warned) ctx.log(`no ${keysFile}: every SSH key is refused until it lists one`);
      warned = true;
      return false;
    }
    warned = false;
    return fps.has(k.fingerprint);
  };
  return {
    handler: (c) => {
      const key = bytes.hex(c.conn);
      c.wakeOn(key);
      if (c.question) c.answer(allowed(c.question.key));
      let conn = conns.get(key);
      if (!conn) {
        conn = { chans: new Map(), env: new Map() };
        conns.set(key, conn);
      }
      const w = () => wake(key);
      for (const e of c.events) {
        if (e.type === 'env' && e.name === 'GIT_PROTOCOL') conn.env.set(e.ch, e.value);
        else if (e.type === 'exec') {
          const p = parseCommand(e.command);
          if (typeof p === 'string') conn.chans.set(e.ch, GitChannel.refused(ctx, w, p));
          else {
            const g = new GitChannel(ctx, w, p.service, p.fs, p.repo, conn.env.get(e.ch));
            conn.chans.set(e.ch, g);
            void g.start();
          }
        } else if (e.type === 'shell' || e.type === 'subsystem') {
          conn.chans.set(
            e.ch,
            GitChannel.refused(ctx, w, 'no shell here: only git-upload-pack and git-receive-pack'),
          );
        } else if (e.type === 'close') {
          conn.chans.get(e.ch)?.close();
          conn.chans.delete(e.ch);
          conn.env.delete(e.ch);
        }
      }
      for (const ch of c.channels) {
        const g = conn.chans.get(ch.id);
        if (!g) continue;
        g.step(ch);
      }
    },
    onClose: (id) => {
      const key = bytes.hex(id);
      const conn = conns.get(key);
      conns.delete(key);
      for (const g of conn?.chans.values() ?? []) g.close();
    },
  };
}
