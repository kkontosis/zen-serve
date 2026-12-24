// The local server's SSH side (spec/git.md §8.1): an `SshStep` handler for
// `ssh()`, served on a local socket by `listen()` (svc.md §7.3). Logins are
// answered from `authorized_keys`; each channel's `exec` of
// `git-upload-pack` or `git-receive-pack` syncs the mirror, as the helper
// does, and runs git's own service on it, its pipes joined to the channel.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { bytes } from '@zen/client';
import type { SshKey, SshStep, SvcWasm } from '@zen/svc';
import { GitChannel, type GitContext, parseCommand } from './channel.js';
import type { Sessions } from './sessions.js';

/** What the SSH and HTTP sides share. */
export interface ServeContext extends GitContext {
  sessions: Sessions;
  /** The server's directory: `authorized_keys`, `tokens`, the host keys. */
  dir: string;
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
