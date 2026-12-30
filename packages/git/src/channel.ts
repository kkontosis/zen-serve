// One SSH channel's git service (spec/git.md §8.1, §8.2): the mirror's sync,
// git's `upload-pack` or `receive-pack` on it, and the bytes between the
// child and the channel. Shared by the local server and the relayed
// service.
//
// The channel's progress is two byte counts: `in`, the client's input
// written to git's standard input, and `out`, git's output taken by the
// channel. Under `serve()` a step may run again from the last committed
// state (a conflict), so the relayed service keeps both in the
// connection's state: a step that runs again skips the input git already
// has and sends again the output an uncommitted attempt sent. The local
// server's steps always commit, so it keeps them here.
import { type ChildProcess, spawn } from 'node:child_process';
import type { SshChannel } from '@zen/svc';
import { lockMirror, mirrorPath, repoUrl, serviceEnv, settlePushed, syncRepo } from './mirror.js';
import { errText, type Opened } from './signin.js';
import { GitError, parseFsId, validRepoName } from './url.js';

/** The fs sessions a channel syncs with. */
export interface FsSessions {
  use<T>(fs: number, f: (z: Opened) => Promise<T>): Promise<T>;
}

/** What a channel's service needs from its server. */
export interface GitContext {
  /** The zen server's origin. */
  server: string;
  sessions: FsSessions;
  /** The environment git and the hook run with (the mirrors' `XDG_CACHE_HOME`, the vault). */
  env: NodeJS.ProcessEnv;
  log(line: string): void;
  /** `receive-pack`s running: a stop waits for them. */
  pushes: number;
}

export type GitService = 'upload-pack' | 'receive-pack';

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
): { service: GitService; fs: number; repo: string } | string {
  const m = COMMAND.exec(cmd);
  if (!m) return 'only git-upload-pack and git-receive-pack are served (spec/git.md §8.1)';
  const p = parsePath(m[2]!);
  if (!p) return `${m[2]}: expected /<fs>/<repo>[.git] (spec/git.md §8.1)`;
  return { service: m[1] as GitService, ...p };
}

/** A channel's progress: the byte counts, and whether its exit and close were sent. */
export interface Progress {
  in: number;
  out: number;
  done?: boolean;
}

/** Output held for a channel before the child is paused. */
const HELD = 1 << 20;
/** Bytes queued for git's stdin before a step stops writing and waits for `drain`. */
const STDIN_MAX = 1 << 20;

/** Options of a `GitChannel`. */
export interface ChannelOptions {
  /** The progress it starts from (a successor's channel). */
  base?: { in: number; out: number };
  /** Added to git's environment (the hook's `ZEN_GIT_MEMBER`). */
  env?: Record<string, string>;
}

/** One channel's git service: its sync, its child, and the pipes between. */
export class GitChannel {
  private child: ChildProcess | undefined;
  /** git's output from `outBase` on, standard output and error in the order they came. */
  private readonly out: { err: boolean; b: Uint8Array }[] = [];
  private outBase: number;
  private outEnd: number;
  /** Input bytes written to the child (from the start of the channel). */
  private inWritten: number;
  private paused = false;
  private open = 2;
  private code: number | undefined;
  private stdinBlocked = false;
  private stdinEnded = false;
  private gone = false;
  /** The local server's progress (`step(ch)` without one). */
  private readonly own: Progress;

  constructor(
    private readonly ctx: GitContext,
    private readonly wake: () => void,
    readonly service: GitService,
    readonly fs: number,
    readonly repo: string,
    readonly protocol: string | undefined,
    private readonly opts: ChannelOptions = {},
  ) {
    const base = opts.base ?? { in: 0, out: 0 };
    this.own = { ...base };
    this.inWritten = base.in;
    this.outBase = base.out;
    this.outEnd = base.out;
  }

  /** A channel refused at once: `zen: <why>` on standard error, exit status 128. */
  static refused(
    ctx: GitContext,
    wake: () => void,
    why: string,
    base?: { in: number; out: number },
  ): GitChannel {
    const g = new GitChannel(ctx, wake, 'upload-pack', 0, '', undefined, base ? { base } : {});
    g.fail(why);
    return g;
  }

  /** The local server's channel is over (its exit and close sent). */
  get done(): boolean {
    return this.own.done === true;
  }

  /** The service ended (or never started) with `zen: <why>` as its last output. */
  private fail(why: string): void {
    this.held(true, new TextEncoder().encode(`zen: ${why}\n`));
    this.code ??= 128;
    this.open = 0;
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
        env: { ...serviceEnv(u, m, this.protocol, ctx.env), ...this.opts.env },
        stdio: ['pipe', 'pipe', 'pipe'],
      });
      this.attach(c, () => {
        if (push) settlePushed(m);
        settle();
      });
    } catch (e) {
      settle();
      this.fail(errText(e));
      if (!(e instanceof GitError)) ctx.log(`${this.fs}/${this.repo}: ${errText(e)}`);
    }
    this.wake();
  }

  /** Join the service's process to the channel; `ended` runs once it exits. */
  attach(c: ChildProcess, onEnd: () => void = () => {}): void {
    this.child = c;
    let over = false;
    const ended = () => {
      if (over) return;
      over = true;
      onEnd();
    };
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
      ended();
      if (this.code === undefined) this.fail(errText(e));
      this.wake();
    });
    c.once('close', (code, sig) => {
      this.code ??= code ?? (sig ? 128 : 1);
      ended();
      this.wake();
    });
  }

  private held(err: boolean, b: Uint8Array): void {
    if (this.gone) return;
    this.out.push({ err, b });
    this.outEnd += b.length;
    if (this.outEnd - this.outBase > HELD && !this.paused) {
      this.paused = true;
      this.child?.stdout?.pause();
      this.child?.stderr?.pause();
    }
    this.wake();
  }

  /** Forget the output before `at`: the client has it (a committed `out`). */
  private drop(at: number): void {
    while (this.out.length && this.outBase + this.out[0]!.b.length <= at) {
      this.outBase += this.out.shift()!.b.length;
    }
  }

  /**
   * Move bytes between the channel and the child, from the progress `p`
   * (the committed one, under `serve()`), and update it; end the channel
   * once the child has ended and the client has all its output.
   */
  step(ch: SshChannel, p: Progress = this.own): void {
    if (p.done || this.gone) return;
    if (ch.closed) {
      this.close();
      return;
    }
    // Output, from the committed count.
    this.drop(p.out);
    let at = this.outBase;
    for (const o of this.out) {
      const end = at + o.b.length;
      if (end > p.out) {
        const b = o.b.subarray(Math.max(0, p.out - at));
        const n = o.err ? ch.stderr(b) : ch.write(b);
        p.out += n;
        if (n < b.length) break;
      }
      at = end;
    }
    if (this.paused && this.outEnd - this.outBase <= HELD / 2) {
      this.paused = false;
      this.child?.stdout?.resume();
      this.child?.stderr?.resume();
    }
    // Input, from the committed count.
    const c = this.child;
    if (c) {
      // Acking lets the step read on (svc.md §7.2), so `data` may refill:
      // go on while it does and git's stdin has room.
      for (let d = ch.data; d.length; d = ch.data) {
        // What an attempt that didn't commit wrote: git has it already.
        const had = Math.min(d.length, Math.max(0, this.inWritten - p.in));
        const over = this.code !== undefined || this.stdinEnded;
        if (had || over) {
          // Past the service's end, what the client still sends goes nowhere.
          const n = had || d.length;
          ch.ack(n);
          p.in += n;
          continue;
        }
        if (this.stdinBlocked) break;
        const stdin = c.stdin!;
        stdin.write(Buffer.from(d.buffer, d.byteOffset, d.byteLength));
        this.inWritten += d.length;
        ch.ack(d.length);
        p.in += d.length;
        if (stdin.writableLength >= STDIN_MAX) {
          this.stdinBlocked = true;
          stdin.once('drain', () => {
            this.stdinBlocked = false;
            this.wake();
          });
        }
      }
      if (!this.stdinEnded && ch.eof && ch.data.length === 0) {
        this.stdinEnded = true;
        c.stdin!.end();
      }
    }
    if (this.code !== undefined && this.open <= 0 && p.out === this.outEnd) {
      ch.exit(this.code);
      ch.close();
      p.done = true;
    }
  }

  /**
   * The channel or the connection is gone: `upload-pack` is killed;
   * `receive-pack`'s input ends, and a push already in its hook finishes
   * (its zen transaction is atomic).
   */
  close(): void {
    this.gone = true;
    this.out.length = 0;
    this.outBase = this.outEnd;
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
