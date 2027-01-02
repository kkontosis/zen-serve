// Viewing the board's attachments on the content origin (spec/sw.md §8):
// the member enrolls a viewer worker there, as a device of theirs. The
// member's identity certifies it: restored once from their recovery code
// (auth.md §16.2) and kept in the app's vault. A member who isn't an admin
// can't finish it (only admins sign ACL changes and write fs headers), so
// the viewer waits in the `viewers` table until an admin approves it.
import { bytes, type CredentialVault, type Session, type UnlockedFs, ZenError } from '@zen/client';
import type { Db } from '@zen/db';
import { approveViewer, enrollViewer, type PopupLike, type WindowLike } from '@zen/sw';
import type { SigningIdentity } from '@zen/wasm';
import type { Board } from './kanban.js';

/** A viewer waiting for an admin (table `viewers`). */
export type Viewer = {
  /** The device's fingerprint, hex. */
  fp: string;
  /** The member's login name, to show. */
  user: string;
  /** The member's user fingerprint, hex. */
  userFp: string;
  /** The content origin it was enrolled on. */
  origin: string;
  /** When, unix ms. */
  at: number;
};

/** What viewing needs of the signed-in app. */
export interface ViewingContext {
  db: Db;
  session: Session;
  fs: UnlockedFs;
  vault: CredentialVault;
  user: string;
}

/** The mount name the board's files are served under: `<content>/board/<card>/<file>`. */
export const MOUNT = 'board';

/** The server's content origin (`/v1/info`), if it has one. */
export async function contentOrigin(session: Session): Promise<string | undefined> {
  return (await session.client.info()).content_origins?.[0];
}

/** Whether the vault holds the member's identity (else a recovery code is needed). */
export async function hasIdentity(ctx: ViewingContext): Promise<boolean> {
  const id = await ctx.vault.identity(userFp(ctx.session));
  id?.free();
  return id !== undefined;
}

/** Whether the signed-in member is an admin (verified ACL head). */
export async function isAdmin(session: Session): Promise<boolean> {
  const me = userFp(session);
  return (await session.acl.head()).doc.admins.some((a) => bytes.equal(a, me));
}

/**
 * The member's identity: from the vault, or restored with `code` and then
 * kept there. `code_needed` when neither. The caller frees it.
 */
async function identity(ctx: ViewingContext, code?: string): Promise<SigningIdentity> {
  const kept = await ctx.vault.identity(userFp(ctx.session));
  if (kept) return kept;
  if (!code) throw new ZenError(0, 'code_needed', 'type your recovery code once');
  const id = await ctx.session.restoreIdentity(code);
  await ctx.vault.saveIdentity(id);
  return id;
}

/** Options of `enableViewing`. */
export interface EnableOptions {
  board: Board;
  /** The content origin (default: the server's). */
  content?: string;
  /** The recovery code, when the vault holds no identity yet. */
  code?: string;
  /** For tests: the window and the popup opener (`enrollViewer`'s). */
  win?: WindowLike;
  open?(url: string): PopupLike | null;
}

/**
 * Enroll a viewer of the board's files on the content origin. An admin's
 * is done at once; a member's waits for an admin (`pending`).
 */
export async function enableViewing(
  ctx: ViewingContext,
  o: EnableOptions,
): Promise<{ fp: string; pending: boolean }> {
  const content = o.content ?? (await contentOrigin(ctx.session));
  if (!content) throw new ZenError(0, 'not_found', 'the server has no content origin');
  const id = await identity(ctx, o.code);
  try {
    const admin = await isAdmin(ctx.session);
    const r = await enrollViewer({
      session: ctx.session,
      identity: id,
      ...(admin ? { admin: id } : {}),
      fs: [ctx.fs],
      mounts: [{ name: MOUNT, fs: ctx.fs.id, tree: bytes.fromHex(o.board.tree), base: '/' }],
      contentOrigin: content,
      ...(o.win ? { win: o.win } : {}),
      ...(o.open ? { open: o.open } : {}),
    });
    const fp = bytes.hex(r.fp);
    const pending = !(r.inAcl && r.slots);
    if (pending) {
      await ctx.db.table<Viewer>('viewers').put({
        fp,
        user: ctx.user,
        userFp: bytes.hex(userFp(ctx.session)),
        origin: content,
        at: Date.now(),
      });
    }
    return { fp, pending };
  } finally {
    id.free();
  }
}

/** The viewers waiting for an admin, oldest first. */
export async function pendingViewers(db: Db): Promise<Viewer[]> {
  const all = await db.table<Viewer>('viewers').query().all();
  return all.sort((a, b) => a.at - b.at);
}

/**
 * Approve a waiting viewer (an admin): its ACL entry and its keyslot, then
 * the row goes. `code` as for `enableViewing`.
 */
export async function approve(ctx: ViewingContext, v: Viewer, code?: string): Promise<void> {
  const id = await identity(ctx, code);
  try {
    await approveViewer({
      session: ctx.session,
      admin: id,
      user: bytes.fromHex(v.userFp),
      fp: bytes.fromHex(v.fp),
      fs: [ctx.fs],
    });
  } finally {
    id.free();
  }
  await ctx.db.table<Viewer>('viewers').delete(v.fp);
}

function userFp(s: Session): Uint8Array {
  const fp = s.userFp;
  if (!fp) throw new ZenError(0, 'param', 'the session names no member');
  return fp;
}
