#!/usr/bin/env node
// zen-git (spec/git.md §1, §9, §10, §13): login, setup, head, worker, repack,
// publish, and the mirror's hook.
//
//   zen-git login --server URL --device FILE   put a device in the vault, once
//   zen-git setup zen://<host>/<fs> --device FILE
//                                              an admin's topic grants (§10)
//   zen-git head zen://<host>/<fs>/<repo> <branch>
//                                              set HEAD
//   zen-git worker zen://<host>/<fs> [--grace 24h] [--publish <repo>=<dir>]...
//                                              the fs's repack job, gc and publishing
//   zen-git repack zen://<host>/<fs>/<repo>    one roll-up now
//   zen-git publish zen://<host>/<fs>/<repo> <dir>
//                                              write <dir>/<repo>.git for dumb HTTP
//   zen-git serve zen://<host> [--ssh ADDR:PORT] [--http ADDR:PORT] [--allow-host NAME]...
//                                              the local server (§8.1)
//   zen-git token [--url http://127.0.0.1:PORT]
//                                              a token for the local server's HTTP
//   zen-git relay zen://<host>/<fs> [--service svc/git] [--lease-ttl 5s]
//                                              a handler of the relayed service (§8.2)
//   zen-git key add|import|list|remove zen://<host>/<fs> …
//                                              members' SSH keys for it
//   zen-git hook                               (the mirror's pre-receive hook)
//
// The vault is $ZEN_GIT_VAULT, else $XDG_CONFIG_HOME/zen-git/vault.
// Secrets never come from the command line: a device key file's path does.
import { execFileSync } from 'node:child_process';
import { readFile, writeFile } from 'node:fs/promises';
import { parseArgs } from 'node:util';
import { bytes, connect, zw } from '@zen/client';
import { loadSvcWasm } from '@zen/svc';
import { hook } from './hook.js';
import { checkKey, keyRecord, type SshKeyRow } from './keys.js';
import { main } from './main.js';
import { publish } from './publish.js';
import { runRelay } from './relay.js';
import { listening, newToken, parseAddr, serve, serveDir } from './serve.js';
import { setupGrants } from './setup.js';
import { openVault, signIn } from './signin.js';
import { repack, setHead } from './store.js';
import { GitError, parseFsUrl, parseRepoUrl, parseServerUrl } from './url.js';
import { runWorker } from './worker.js';

const HELP = `usage:
  zen-git login --server URL --device FILE
  zen-git setup zen://<host>/<fs> --device FILE   (an admin; ZEN_PASSPHRASE unlocks
                                                   the fs if this device has no keyslot)
  zen-git head zen://<host>/<fs>/<repo> <branch>
  zen-git worker zen://<host>/<fs> [--grace 24h] [--publish <repo>=<dir>]...
  zen-git repack zen://<host>/<fs>/<repo>
  zen-git publish zen://<host>/<fs>/<repo> <dir>
  zen-git serve zen://<host> [--ssh ADDR:PORT|off] [--http ADDR:PORT|off] [--allow-host NAME]...
  zen-git token [--url http://127.0.0.1:PORT]
  zen-git relay zen://<host>/<fs> [--service svc/git] [--lease-ttl 5s]
  zen-git key add zen://<host>/<fs> <pubfile> --device FILE [--out FILE]
  zen-git key import zen://<host>/<fs> FILE
  zen-git key list zen://<host>/<fs>
  zen-git key remove zen://<host>/<fs> <fingerprint>
the vault: $ZEN_GIT_VAULT, else $XDG_CONFIG_HOME/zen-git/vault`;

interface DeviceFile {
  identity_seed: string;
  device_seed: string;
  cert: string;
}

async function deviceFile(path: string | undefined): Promise<DeviceFile> {
  if (!path) throw new GitError(`--device FILE is needed\n${HELP}`);
  return JSON.parse(await readFile(path, 'utf8')) as DeviceFile;
}

async function login(args: string[]): Promise<number> {
  const { values } = parseArgs({
    args,
    options: { server: { type: 'string' }, device: { type: 'string' } },
  });
  if (!values.server) throw new GitError(`--server URL is needed\n${HELP}`);
  const d = await deviceFile(values.device);
  const v = openVault();
  const identity = zw.SigningIdentity.fromSeed(bytes.fromHex(d.identity_seed));
  await v.vault.saveDevice({
    identity,
    deviceSeed: bytes.fromHex(d.device_seed),
    cert: bytes.fromHex(d.cert),
  });
  identity.free();
  const session = await v.vault.signIn(await connect(values.server));
  const fp = session.deviceFp;
  process.stdout.write(`signed in; the device is in ${v.dir}${fp ? ` (${bytes.hex(fp)})` : ''}\n`);
  return 0;
}

async function setup(args: string[]): Promise<number> {
  const { values, positionals } = parseArgs({
    args,
    allowPositionals: true,
    options: { device: { type: 'string' } },
  });
  const u = parseFsUrl(positionals[0] ?? '');
  const d = await deviceFile(values.device);
  const identity = zw.SigningIdentity.fromSeed(bytes.fromHex(d.identity_seed));
  const device = zw.DeviceSecret.fromSeed(bytes.fromHex(d.device_seed));
  try {
    const client = await connect(u.server);
    const session = await client.signInDevice({ identity, device, cert: bytes.fromHex(d.cert) });
    const locked = session.fs(u.fs);
    const pass = process.env.ZEN_PASSPHRASE;
    const fs = await locked.unlock(pass ? { passphrase: pass } : { device });
    try {
      const r = await setupGrants(
        session,
        identity,
        u.fs,
        fs.topic('git').id,
        fs.topic('zen', 'db', 'git', 'sched').id,
        fs.topic('svc', 'git').id,
      );
      process.stdout.write(`fs ${u.fs}: ${r.added} grant(s) added\n`);
    } finally {
      fs.close();
    }
  } finally {
    identity.free();
    device.free();
  }
  return 0;
}

async function head(args: string[]): Promise<number> {
  const [url, branch] = args;
  if (!url || !branch) throw new GitError(HELP);
  const u = parseRepoUrl(url);
  const ref = branch.startsWith('refs/') ? branch : `refs/heads/${branch}`;
  const z = await signIn(u.server, u.fs);
  try {
    if (!(await setHead(z.db, u.repo, ref))) throw new GitError(`${u.url}: no such repo`);
  } finally {
    await z.close();
  }
  process.stdout.write(`HEAD is ${ref}\n`);
  return 0;
}

/** A duration: `30s`, `10m`, `24h`, `2d`, or milliseconds. */
function parseDuration(s: string): number {
  const m = /^(\d+)(ms|s|m|h|d)?$/.exec(s);
  if (!m) throw new GitError(`${s}: a duration is like 30s, 10m, 24h or 2d`);
  const unit = { ms: 1, s: 1e3, m: 6e4, h: 3.6e6, d: 8.64e7 }[m[2] ?? 'ms']!;
  return Number(m[1]) * unit;
}

async function worker(args: string[]): Promise<number> {
  const { values, positionals } = parseArgs({
    args,
    allowPositionals: true,
    options: { grace: { type: 'string' }, publish: { type: 'string', multiple: true } },
  });
  const u = parseFsUrl(positionals[0] ?? '');
  const pub = new Map<string, string>();
  for (const p of values.publish ?? []) {
    const at = p.indexOf('=');
    if (at <= 0) throw new GitError(`--publish ${p}: expected <repo>=<dir>`);
    pub.set(p.slice(0, at), p.slice(at + 1));
  }
  const ctl = new AbortController();
  for (const sig of ['SIGINT', 'SIGTERM'] as const) process.once(sig, () => ctl.abort());
  const die = process.env.ZEN_GIT_TEST_DIE_AFTER_UPLOAD;
  await runWorker({
    ...u,
    graceMs: values.grace ? parseDuration(values.grace) : undefined,
    publish: pub,
    signal: ctl.signal,
    ...(die ? { afterUpload: () => void process.kill(process.pid, 'SIGKILL') } : {}),
  });
  return 0;
}

async function repackCmd(args: string[]): Promise<number> {
  const u = parseRepoUrl(args[0] ?? '');
  const z = await signIn(u.server, u.fs);
  try {
    const r = await repack(z.db, z.fs, u.repo, { min: 1 });
    if (!r.ok) throw new GitError(`${u.url}: repack refused: ${r.why}`);
    process.stdout.write(
      r.rolled
        ? `${u.repo}: ${r.rolled} packs → 1 (${r.size} bytes); ${r.left} live\n`
        : `${u.repo}: nothing to repack (${r.left} live)\n`,
    );
  } finally {
    await z.close();
  }
  return 0;
}

async function publishCmd(args: string[]): Promise<number> {
  const [url, dir] = args;
  if (!url || !dir) throw new GitError(HELP);
  const u = parseRepoUrl(url);
  const z = await signIn(u.server, u.fs);
  try {
    process.stdout.write(`published to ${await publish(z, u, dir)}\n`);
  } finally {
    await z.close();
  }
  return 0;
}

async function serveCmd(args: string[]): Promise<number> {
  const { values, positionals } = parseArgs({
    args,
    allowPositionals: true,
    options: {
      ssh: { type: 'string' },
      http: { type: 'string' },
      'allow-host': { type: 'string', multiple: true },
    },
  });
  const u = parseServerUrl(positionals[0] ?? '');
  const s = await serve({
    server: u.server,
    ssh: parseAddr(values.ssh ?? '127.0.0.1:2422'),
    http: parseAddr(values.http ?? '127.0.0.1:2480'),
    allowHosts: values['allow-host'] ?? [],
  });
  process.stdout.write(listening(s));
  await new Promise<void>((r) => {
    for (const sig of ['SIGINT', 'SIGTERM'] as const) process.once(sig, () => r());
  });
  await s.stop();
  return 0;
}

async function token(args: string[]): Promise<number> {
  const { values } = parseArgs({ args, options: { url: { type: 'string' } } });
  const t = newToken(serveDir());
  if (values.url) {
    const u = new URL(values.url);
    if (u.protocol !== 'http:')
      throw new GitError(`--url ${values.url}: expected http://127.0.0.1:PORT`);
    // git's credential helpers keep it (§8.1); none configured, it is only printed.
    execFileSync('git', ['credential', 'approve'], {
      input: `protocol=http\nhost=${u.host}\nusername=zen\npassword=${t}\n\n`,
      stdio: ['pipe', 'inherit', 'inherit'],
    });
  }
  process.stdout.write(`${t}\n`);
  return 0;
}

async function relay(args: string[]): Promise<number> {
  const { values, positionals } = parseArgs({
    args,
    allowPositionals: true,
    options: { service: { type: 'string' }, 'lease-ttl': { type: 'string' } },
  });
  const u = parseFsUrl(positionals[0] ?? '');
  const service = (values.service ?? 'svc/git').split('/');
  if (service.some((p) => !p))
    throw new GitError(`--service ${values.service}: expected svc/<name>`);
  const ctl = new AbortController();
  for (const sig of ['SIGINT', 'SIGTERM'] as const) process.once(sig, () => ctl.abort());
  await runRelay({
    ...u,
    service,
    ...(values['lease-ttl'] ? { leaseTtlMs: parseDuration(values['lease-ttl']) } : {}),
    signal: ctl.signal,
    ready: () => process.stdout.write(`ready ${service.join('/')}\n`),
  });
  return 0;
}

/** A signed key record as a file (`key add --out`, `key import`). */
interface KeyFile {
  fs: number;
  fingerprint: string;
  member: string;
  key: string;
  sig: string;
}

async function keyCmd(args: string[]): Promise<number> {
  const [sub, ...rest] = args;
  const { values, positionals } = parseArgs({
    args: rest,
    allowPositionals: true,
    options: { device: { type: 'string' }, out: { type: 'string' } },
  });
  const u = parseFsUrl(positionals[0] ?? '');
  const arg = positionals[1];
  const sw = await loadSvcWasm();
  let row: SshKeyRow | undefined;
  if (sub === 'add') {
    if (!arg) throw new GitError(HELP);
    const d = await deviceFile(values.device);
    const identity = zw.SigningIdentity.fromSeed(bytes.fromHex(d.identity_seed));
    try {
      row = keyRecord(sw, identity, u.fs, await readFile(arg, 'utf8'));
    } finally {
      identity.free();
    }
    if (values.out) {
      const f: KeyFile = {
        fs: u.fs,
        fingerprint: row.fingerprint,
        member: bytes.hex(row.member),
        key: row.key,
        sig: bytes.hex(row.sig),
      };
      await writeFile(values.out, `${JSON.stringify(f)}\n`);
      process.stdout.write(`${row.fingerprint}: signed into ${values.out}\n`);
      return 0;
    }
  } else if (sub === 'import') {
    if (!arg) throw new GitError(HELP);
    const f = JSON.parse(await readFile(arg, 'utf8')) as KeyFile;
    if (f.fs !== u.fs) throw new GitError(`${arg}: a key for fs ${f.fs}, not ${u.fs}`);
    row = {
      fingerprint: f.fingerprint,
      member: bytes.fromHex(f.member),
      key: f.key,
      sig: bytes.fromHex(f.sig),
      added: Date.now(),
    };
  } else if (sub !== 'list' && sub !== 'remove') {
    throw new GitError(HELP);
  }
  const z = await signIn(u.server, u.fs);
  try {
    const keys = z.db.table<SshKeyRow>('ssh_keys');
    if (sub === 'list') {
      for (const r of await keys.query().all()) {
        process.stdout.write(`${r.fingerprint} ${bytes.hex(r.member)} ${r.key}\n`);
      }
    } else if (sub === 'remove') {
      if (!arg) throw new GitError(HELP);
      if (!(await z.db.transaction((tx) => tx.table('ssh_keys').delete(arg)))) {
        throw new GitError(`${arg}: no such key`);
      }
      process.stdout.write(`${arg}: removed\n`);
    } else {
      // A row a handler would refuse isn't written (§8.2).
      const why = checkKey(sw, row!, (await z.session.acl.head()).doc, u.fs);
      if (why) throw new GitError(`${row!.fingerprint}: refused: ${why}`);
      await z.db.transaction((tx) => tx.table<SshKeyRow>('ssh_keys').put(row!));
      process.stdout.write(`${row!.fingerprint}: added\n`);
    }
  } finally {
    await z.close();
  }
  return 0;
}

main(async (argv) => {
  const [cmd, ...rest] = argv;
  if (cmd === 'login') return login(rest);
  if (cmd === 'setup') return setup(rest);
  if (cmd === 'head') return head(rest);
  if (cmd === 'worker') return worker(rest);
  if (cmd === 'repack') return repackCmd(rest);
  if (cmd === 'publish') return publishCmd(rest);
  if (cmd === 'serve') return serveCmd(rest);
  if (cmd === 'token') return token(rest);
  if (cmd === 'relay') return relay(rest);
  if (cmd === 'key') return keyCmd(rest);
  if (cmd === 'hook') return hook();
  process.stderr.write(`${HELP}\n`);
  return cmd === '--help' || cmd === '-h' ? 0 : 2;
});
