// The relayed service's keys (spec/git.md §3, §8.2): members' SSH keys,
// signed by their user identity and checked against the signed ACL, and
// the service's host keys, shared by every handler.
import { bytes, zw } from '@zen/client';
import type { Db, Fields } from '@zen/db';
import type { SvcWasm } from '@zen/svc';
import type { AclDoc, SigningIdentity } from '@zen/wasm';
import { GitError } from './url.js';

/** A row of `ssh_keys` (§3). */
export interface SshKeyRow extends Fields {
  /** `SHA256:…`. */
  fingerprint: string;
  /** The member's user id. */
  member: Uint8Array;
  /** `<type> <base64>`. */
  key: string;
  sig: Uint8Array;
  added: number;
}

/** A row of `host_keys` (§3). */
export interface HostKeyRow extends Fields {
  alg: string;
  pem: string;
}

/** The host keys' kinds, offered in this order (the hybrid first). */
export const HOST_ALGS = ['ssh-mldsa44-ed25519', 'ssh-ed25519'] as const;

function lp(b: Uint8Array): Uint8Array {
  const out = new Uint8Array(4 + b.length);
  new DataView(out.buffer).setUint32(0, b.length);
  out.set(b, 4);
  return out;
}

/** What a key's `sig` signs: `u32(fs) ‖ lp(fingerprint) ‖ lp(key)` (§8.2). */
export function keyMessage(fs: number, fingerprint: string, key: string): Uint8Array {
  const head = new Uint8Array(4);
  new DataView(head.buffer).setUint32(0, fs);
  return bytes.concat(head, lp(bytes.utf8(fingerprint)), lp(bytes.utf8(key)));
}

/** A public key line (a `.pub` file's, comment and all) as `<type> <base64>`, with its fingerprint. */
export function normalKey(sw: SvcWasm, line: string): { key: string; fingerprint: string } {
  let k: { algorithm: string; fingerprint: string; blob: Uint8Array };
  try {
    k = sw.sshPublicKey(line.trim());
  } catch (e) {
    throw new GitError(`not an SSH public key (${e instanceof Error ? e.message : String(e)})`);
  }
  return {
    key: `${k.algorithm} ${Buffer.from(k.blob).toString('base64')}`,
    fingerprint: k.fingerprint,
  };
}

/** A member's signed key record, for `ssh_keys`. */
export function keyRecord(
  sw: SvcWasm,
  identity: SigningIdentity,
  fs: number,
  line: string,
): SshKeyRow {
  const { key, fingerprint } = normalKey(sw, line);
  return {
    fingerprint,
    member: identity.fingerprint,
    key,
    sig: identity.sign(zw.label('SIG_GIT_SSH_KEY'), keyMessage(fs, fingerprint, key)),
    added: Date.now(),
  };
}

/** A member's fs rights (§10): the fs grants naming them (formats.md §9.1). */
export function rightsOf(acl: AclDoc, member: Uint8Array, fs: number): Set<string> {
  const r = new Set<string>();
  for (const g of acl.grants) {
    if (g.fs === fs && g.topic === undefined && bytes.equal(g.subject, member)) {
      for (const x of g.rights) r.add(x);
    }
  }
  return r;
}

/**
 * Why a key row doesn't log in, or undefined when it does (§8.2): its key
 * must be the one offered (`fingerprint`), its member in the ACL, its
 * signature theirs, and they need fs `read`.
 */
export function checkKey(
  sw: SvcWasm,
  row: SshKeyRow,
  acl: AclDoc,
  fs: number,
  fingerprint = row.fingerprint,
): string | undefined {
  let k: string;
  try {
    k = sw.sshPublicKey(row.key).fingerprint;
  } catch {
    return 'its row holds no valid key';
  }
  if (k !== fingerprint || row.fingerprint !== fingerprint) return "its row's key is another key";
  const m = acl.members.find((x) => bytes.equal(zw.fingerprint(x.identity), row.member));
  if (!m) return 'its member is not in the ACL';
  try {
    zw.verifySignature(
      m.identity,
      zw.label('SIG_GIT_SSH_KEY'),
      keyMessage(fs, row.fingerprint, row.key),
      row.sig,
    );
  } catch {
    return "its signature isn't its member's";
  }
  if (!rightsOf(acl, row.member, fs).has('read')) return 'its member has no fs read';
  return undefined;
}

/**
 * The service's host keys, one per kind (§8.2): the first handler makes
 * them, in one transaction; a conflict re-reads the winner's.
 */
export async function hostKeys(db: Db, sw: SvcWasm): Promise<string[]> {
  return db.transaction(async (tx) => {
    const t = tx.table<HostKeyRow>('host_keys');
    const pems: string[] = [];
    for (const alg of HOST_ALGS) {
      let row = await t.get(alg);
      if (!row) {
        row = { alg, pem: sw.sshGenerateHostKey(alg) };
        await t.put(row);
      }
      pems.push(row.pem);
    }
    return pems;
  });
}
