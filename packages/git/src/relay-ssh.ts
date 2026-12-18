// The relayed service's SSH handler (spec/git.md §8.2): a `serve()` handler
// for `ssh()`. Logins are members' signed keys, checked against the signed
// ACL; each channel's command is checked against its member's fs rights,
// then runs as on the local server (channel.ts). A step may run again, and
// a successor may take the connection over, so each channel's progress is
// in the connection's state: the member, and per channel the command and
// its byte counts.
import { bytes } from '@zen/client';
import type { SshKey, SshStep } from '@zen/svc';
import { GitChannel, type GitContext, type GitService, parseCommand } from './channel.js';
import { errText } from './signin.js';

/** A channel's state (§8.2). */
interface ChanState {
  /** `GIT_PROTOCOL`, from its `env` request. */
  p?: string;
  /** The service and the repo, once its command came. */
  s?: GitService;
  r?: string;
  /** A command runs (or was refused). */
  run?: boolean;
  /** Its exit status and close were sent. */
  done?: boolean;
  in: number;
  out: number;
}

/** A connection's state. */
interface ConnState {
  v: 1;
  /** The member logged in, in hex. */
  m?: string;
  ch: Record<string, ChanState>;
}

/** What the relayed handler needs beyond a channel's context. */
export interface RelayContext extends GitContext {
  /** The service's fs. */
  fs: number;
  /** The member a key logs in as, or the reason it doesn't (checked at each login). */
  login(key: SshKey): Promise<{ member: Uint8Array } | { why: string }>;
  /** A member's fs rights now, from the ACL head. */
  rights(member: Uint8Array): Promise<Set<string>>;
}

/** What a successor tells a channel whose command ran in another handler (§8.2). */
export const ORPHANED = "the git service's handler changed mid-command; run it again";

const text = new TextDecoder();

function load(s: Uint8Array | null): ConnState {
  if (!s?.length) return { v: 1, ch: {} };
  const o = JSON.parse(text.decode(s)) as ConnState;
  if (o.v !== 1 || typeof o.ch !== 'object') throw new Error('a git channel state of another kind');
  return o;
}

/** A channel's state, made on its first event. */
function chan(st: ConnState, ch: number): ChanState {
  let cs = st.ch[ch];
  if (!cs) {
    cs = { in: 0, out: 0 };
    st.ch[ch] = cs;
  }
  return cs;
}

/** The relayed handler, and what to call when a connection is no longer held. */
export function gitRelay(
  ctx: RelayContext,
  wake: (key: string) => void,
): {
  handler: (c: SshStep) => Promise<void>;
  onRelease: (conn: Uint8Array) => void;
  /** Channels with a process here (tests and logs). */
  readonly running: number;
} {
  /** Each held connection's channels with a process here, by channel id. */
  const conns = new Map<string, Map<number, GitChannel>>();
  /** Connections with a step running, and those released during one. */
  const stepping = new Set<string>();
  const releasedMidStep = new Set<string>();

  const drop = (key: string) => {
    const chans = conns.get(key);
    conns.delete(key);
    for (const g of chans?.values() ?? []) g.close();
  };

  /** The command's service, or why it is refused. */
  const check = async (
    cmd: string,
    member: string | undefined,
  ): Promise<{ service: GitService; repo: string } | string> => {
    const p = parseCommand(cmd);
    if (typeof p === 'string') return p;
    if (p.fs !== ctx.fs) return `${p.fs}/${p.repo}: this service serves fs ${ctx.fs}`;
    if (!member) return 'forbidden: not logged in';
    const need = p.service === 'upload-pack' ? 'read' : 'write';
    let rights: Set<string>;
    try {
      rights = await ctx.rights(bytes.fromHex(member));
    } catch (e) {
      return `the ACL can't be read: ${errText(e)}`;
    }
    if (!rights.has(need)) return `forbidden: ${p.service} needs fs ${need} (spec/git.md §8.2)`;
    return { service: p.service, repo: p.repo };
  };

  const handler = async (c: SshStep): Promise<void> => {
    const key = bytes.hex(c.conn);
    stepping.add(key);
    try {
      await step(c, key);
    } finally {
      stepping.delete(key);
      // Released while this step ran (a lost lease): what it started has no holder.
      if (releasedMidStep.delete(key)) drop(key);
    }
  };

  const step = async (c: SshStep, key: string): Promise<void> => {
    c.wakeOn(key);
    const w = () => wake(key);
    const st = load(c.state);
    if (c.question) {
      const q = c.question;
      const r = await ctx.login(q.key);
      if ('why' in r) {
        ctx.log(`login refused: ${q.key.fingerprint}: ${r.why}`);
        c.answer(false);
      } else {
        c.answer(true);
        if (q.signed) st.m = bytes.hex(r.member);
      }
    }
    let chans = conns.get(key);
    if (!chans) {
      chans = new Map();
      conns.set(key, chans);
    }
    for (const e of c.events) {
      if (e.type === 'env') {
        if (e.name === 'GIT_PROTOCOL') chan(st, e.ch).p = e.value;
      } else if (e.type === 'exec' || e.type === 'shell' || e.type === 'subsystem') {
        const cs = chan(st, e.ch);
        // A step that runs again sees the event again: the channel is here.
        let g = chans.get(e.ch);
        if (!g) {
          const p =
            e.type === 'exec'
              ? await check(e.command, st.m)
              : 'no shell here: only git-upload-pack and git-receive-pack';
          const who = st.m ? st.m.slice(0, 16) : '-';
          if (typeof p === 'string') {
            ctx.log(`${who}: refused: ${p}`);
            g = GitChannel.refused(ctx, w, p);
          } else {
            ctx.log(`${who}: ${p.service} ${ctx.fs}/${p.repo}`);
            g = new GitChannel(ctx, w, p.service, ctx.fs, p.repo, cs.p, {
              env: { ZEN_GIT_MEMBER: st.m! },
            });
            void g.start();
          }
          chans.set(e.ch, g);
        }
        cs.s = g.service;
        cs.r = g.repo;
        cs.run = true;
      } else if (e.type === 'close') {
        chans.get(e.ch)?.close();
        chans.delete(e.ch);
        delete st.ch[e.ch];
      }
    }
    for (const ch of c.channels) {
      const cs = st.ch[ch.id];
      if (!cs?.run || cs.done) continue;
      let g = chans.get(ch.id);
      if (!g) {
        // Its command ran in another handler: it can't go on here.
        g = GitChannel.refused(ctx, w, ORPHANED, { in: cs.in, out: cs.out });
        chans.set(ch.id, g);
      }
      g.step(ch, cs);
    }
    c.state = bytes.utf8(JSON.stringify(st));
  };

  return {
    handler,
    onRelease: (conn) => {
      const key = bytes.hex(conn);
      if (stepping.has(key)) releasedMidStep.add(key);
      drop(key);
    },
    get running() {
      let n = 0;
      for (const m of conns.values()) n += m.size;
      return n;
    },
  };
}
