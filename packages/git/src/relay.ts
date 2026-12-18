// `zen-git relay` (spec/git.md §8.2): a handler of the fs's relayed git
// service. It signs in from the vault, serves the service's SSH with the
// shared host keys, and runs each step in the `git-svc` database.
import { bytes, isCode } from '@zen/client';
import { Db } from '@zen/db';
import { loadSvcWasm, type ServeHandle, type SshStep, serve, ssh } from '@zen/svc';
import { checkKey, hostKeys, rightsOf, type SshKeyRow } from './keys.js';
import { gitRelay, type RelayContext } from './relay-ssh.js';
import { errText, type Opened, signIn } from './signin.js';

/** Options of `runRelay`. */
export interface RelayOptions {
  /** The zen server's origin. */
  server: string;
  fs: number;
  /** The service's topic path (default `["svc", "git"]`). */
  service?: string[];
  /** The handler lease's lifetime (default 5,000 ms): how long a takeover waits. */
  leaseTtlMs?: number;
  /** Ends it: no more claims, the lease released, the session closed. */
  signal: AbortSignal;
  log?: (line: string) => void;
  /** Called once it serves (the CLI prints `ready`). */
  ready?: () => void;
  env?: NodeJS.ProcessEnv;
}

/** Open the steps' database (§8.2): `basic`, apart from the `git` database's pushes. */
function openSvcDb(z: Opened): Promise<Db> {
  return Db.open(z.fs, 'git-svc', {
    locks: null,
    channel: null,
    scheduler: false,
    integrity: 'basic',
    warn: () => {},
  });
}

/** Run a handler until `signal` fires. */
export async function runRelay(o: RelayOptions): Promise<void> {
  const log = o.log ?? ((l: string) => process.stderr.write(`zen-git relay: ${l}\n`));
  const env = o.env ?? process.env;
  const sw = await loadSvcWasm();
  const z = await signIn(o.server, o.fs);
  let svcDb: Db | undefined;
  let h: ServeHandle<SshStep> | undefined;
  const ctx: RelayContext = {
    server: o.server,
    fs: o.fs,
    env,
    log,
    pushes: 0,
    // One fs, one session: the service's.
    sessions: { use: (_fs, f) => f(z) },
    login: async (key) => {
      const row = await z.db.table<SshKeyRow>('ssh_keys').get(key.fingerprint);
      if (!row) return { why: 'no such key in ssh_keys' };
      const acl = await z.session.acl.head();
      const why = checkKey(sw, row, acl.doc, o.fs, key.fingerprint);
      return why ? { why } : { member: row.member };
    },
    rights: async (member) => rightsOf((await z.session.acl.head()).doc, member, o.fs),
  };
  try {
    svcDb = await openSvcDb(z);
    const keys = await hostKeys(z.db, sw);
    // For members' known_hosts (GIT.md §7.4).
    for (const pem of keys) log(`host ${sw.sshHostKeyLine(pem)}`);
    const r = gitRelay(ctx, (k) => h?.wake(k));
    const ttl = o.leaseTtlMs ?? 5000;
    h = serve(svcDb, {
      service: o.service ?? ['svc', 'git'],
      layer: ssh({ hostKey: keys, env: ['GIT_PROTOCOL'] }),
      handler: r.handler,
      onRelease: r.onRelease,
      leaseTtlMs: ttl,
      renewMs: Math.max(100, Math.floor(ttl / 5)),
      onError: (e, conn) => {
        // A connection a successor holds now is the usual end of a takeover.
        if (isCode(e, 'claim_lost') || isCode(e, 'conn_closed')) return;
        log(`${conn ? `${bytes.hex(conn).slice(0, 8)}: ` : ''}${errText(e)}`);
      },
    });
    o.ready?.();
    await new Promise<void>((done) => {
      if (o.signal.aborted) done();
      else o.signal.addEventListener('abort', () => done(), { once: true });
    });
  } finally {
    // The connections go to a successor; then the pushes in flight finish.
    await h?.stop();
    const end = Date.now() + 30_000;
    while (ctx.pushes > 0 && Date.now() < end) await new Promise((r) => setTimeout(r, 100));
    await svcDb?.close().catch(() => {});
    await z.close();
  }
}
