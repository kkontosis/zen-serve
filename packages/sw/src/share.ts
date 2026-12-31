// Share links through the worker (spec/sw.md §10): the viewer page hands
// the worker a link under a slot, and the worker serves the share's files
// at /~share/<slot>/<path>, under §4's headers, with ranges for snapshot
// files. Links are kept in memory only.
import { bytes, type OpenedShare, type SharedEntry } from '@zen/client';
import { CONTENT_TYPE, decodeXattrs } from '@zen/fs';
import { fail, noneMatch, respond, started } from './handle.js';
import { sandboxHeaders } from './headers.js';
import { contentType } from './mime.js';
import { parseRange } from './range.js';

/** The worker's share URLs: `/~share/<slot>/<path>`. */
export const SHARE_PREFIX = '/~share/';
/** Shares kept open at once; the least recently used is dropped past it. */
export const MAX_SLOTS = 16;
/** How long the worker waits for a page to answer for an unknown slot. */
export const ASK_TIMEOUT_MS = 2_000;

const SLOT = /^[0-9a-f]{32}$/;

/** An entry as the worker tells the page (sw.md §10). */
export interface ShareListed {
  path: string;
  type: SharedEntry['meta']['type'];
  size?: number;
  contentType?: string;
}

/** The worker's answer to `zen-share`. */
export type ShareAnswer =
  | { ok: true; live: boolean; expiresUnix: bigint; entries: ShareListed[] }
  | { ok: false; code: string };

/** Options of `shareSlots`. */
export interface ShareSlotsOptions {
  /** Open a link (`openShare` against the content origin). */
  open(link: string): Promise<OpenedShare>;
  /** Ask the open pages for a slot's link (`askWindows`); undefined when none holds it. */
  ask(slot: string): Promise<string | undefined>;
  /** Slots kept (default `MAX_SLOTS`). */
  maxSlots?: number;
  /** The clock, in Unix seconds (tests). */
  now?(): number;
  /** Told of each error that becomes a 500. */
  onError?(e: unknown, req: Request): void;
}

/** The worker's open shares. */
export interface ShareSlots {
  /** Open `link` under `slot` (a `zen-share` message), for the page's answer. */
  open(slot: string, link: string): Promise<ShareAnswer>;
  /** Serve a request under `SHARE_PREFIX`. Never rejects. */
  serve(req: Request): Promise<Response>;
  /** Slots held now (tests). */
  readonly size: number;
}

/** A `zen-share` message's slot and link, if it is one and its sender may send it. */
export function shareMessage(
  data: unknown,
  source: { url: string; type?: string } | null | undefined,
  origin: string,
): { slot: string; link: string } | undefined {
  if (source?.type !== 'window' || new URL(source.url).origin !== origin) return;
  const d = data as { type?: unknown; slot?: unknown; link?: unknown } | null;
  if (d?.type !== 'zen-share' || typeof d.slot !== 'string' || typeof d.link !== 'string') return;
  if (!SLOT.test(d.slot) || d.link.length > 256) return;
  return { slot: d.slot, link: d.link };
}

/** A window client, as `askWindows` needs it. */
export interface ShareWindow {
  url: string;
  postMessage(message: unknown, transfer: Transferable[]): void;
}

/**
 * Ask the windows of `origin` for `slot`'s link (`zen-share-ask`): the first
 * link given wins; undefined once every window has answered without one,
 * or after `timeoutMs`.
 */
export function askWindows(
  windows: readonly ShareWindow[],
  origin: string,
  slot: string,
  timeoutMs = ASK_TIMEOUT_MS,
): Promise<string | undefined> {
  const mine = windows.filter((w) => new URL(w.url).origin === origin);
  if (!mine.length) return Promise.resolve(undefined);
  return new Promise((resolve) => {
    let left = mine.length;
    const ports: MessagePort[] = [];
    const done = (link: string | undefined) => {
      clearTimeout(timer);
      for (const p of ports) p.close();
      resolve(link);
    };
    const timer = setTimeout(() => done(undefined), timeoutMs);
    for (const w of mine) {
      const ch = new MessageChannel();
      ports.push(ch.port1);
      ch.port1.onmessage = (m: MessageEvent) => {
        const link = (m.data as { link?: unknown } | null)?.link;
        if (typeof link === 'string') done(link);
        else if (--left === 0) done(undefined);
      };
      w.postMessage({ type: 'zen-share-ask', slot }, [ch.port2]);
    }
  });
}

interface Held {
  share: OpenedShare;
  index: Map<string, number>;
}

function codeOf(e: unknown): string {
  const c = e instanceof Error ? (e as { code?: unknown }).code : undefined;
  return typeof c === 'string' ? c : 'error';
}

function typeOf(e: SharedEntry): string {
  const raw = decodeXattrs(e.meta.xattrs).get(CONTENT_TYPE);
  return contentType(e.meta.name, raw ? new TextDecoder().decode(raw) : undefined);
}

/** A share's entries as the page shows them, each file with its `Content-Type` (sw.md §5). */
export function listed(share: OpenedShare): ShareListed[] {
  return share.entries.map((e) => ({
    path: e.path,
    type: e.meta.type,
    ...(e.size !== undefined ? { size: e.size } : {}),
    ...(e.meta.type === 'file' ? { contentType: typeOf(e) } : {}),
  }));
}

/** sw.md §10's errors. */
function failShare(req: Request, e: unknown, onError?: (e: unknown, r: Request) => void) {
  const status = e instanceof Error ? (e as { status?: unknown }).status : undefined;
  if (e instanceof Error && e.name === 'ZenCryptoError') return fail(req, 'integrity');
  switch (codeOf(e)) {
    case 'unauthorized':
    case 'expired':
    case 'key_changed':
      return fail(req, 'share-ended');
    case 'forbidden':
      return fail(req, 'forbidden');
    case 'format':
    case 'integrity':
      return fail(req, 'integrity');
    case 'network':
    case 'offline':
      return fail(req, 'offline');
    case 'not_found':
      return fail(req, 404);
  }
  if (status === 401) return fail(req, 'share-ended');
  if (status === 403) return fail(req, 'forbidden');
  onError?.(e, req);
  return fail(req, 500);
}

/** The worker's share slots (sw.md §10). */
export function shareSlots(opts: ShareSlotsOptions): ShareSlots {
  const max = opts.maxSlots ?? MAX_SLOTS;
  const now = opts.now ?? (() => Date.now() / 1000);
  const held = new Map<string, Held>();
  const opening = new Map<string, Promise<Held | undefined>>();

  const keep = (slot: string, share: OpenedShare): Held => {
    const h: Held = { share, index: new Map(share.entries.map((e, i) => [e.path, i])) };
    held.delete(slot);
    held.set(slot, h);
    for (const k of held.keys()) {
      if (held.size <= max) break;
      held.delete(k);
    }
    return h;
  };
  /** A slot's share: held, or asked of the pages after a restart. */
  const get = (slot: string): Promise<Held | undefined> => {
    const h = held.get(slot);
    if (h) {
      // Most recently used last.
      held.delete(slot);
      held.set(slot, h);
      return Promise.resolve(h);
    }
    let p = opening.get(slot);
    if (!p) {
      p = (async () => {
        const link = await opts.ask(slot);
        return link === undefined ? undefined : keep(slot, await opts.open(link));
      })().finally(() => opening.delete(slot));
      opening.set(slot, p);
    }
    return p;
  };

  return {
    get size() {
      return held.size;
    },
    async open(slot, link) {
      try {
        if (!SLOT.test(slot)) return { ok: false, code: 'bad_request' };
        const share = await opts.open(link);
        keep(slot, share);
        return {
          ok: true,
          live: share.live,
          expiresUnix: share.expiresUnix,
          entries: listed(share),
        };
      } catch (e) {
        return { ok: false, code: codeOf(e) };
      }
    },
    async serve(req) {
      if (req.method !== 'GET' && req.method !== 'HEAD') {
        return fail(req, 405, { Allow: 'GET, HEAD' });
      }
      const url = new URL(req.url);
      const segs: string[] = [];
      for (const p of url.pathname.slice(SHARE_PREFIX.length).split('/')) {
        let d: string;
        try {
          d = decodeURIComponent(p);
        } catch {
          return fail(req, 400);
        }
        if (d === '' || d === '.' || d === '..' || /[/\0]/.test(d)) return fail(req, 400);
        segs.push(d);
      }
      const slot = segs.shift() ?? '';
      if (!SLOT.test(slot) || !segs.length) return fail(req, 404);
      try {
        const h = await get(slot);
        if (!h) return fail(req, 'share-gone');
        const s = h.share;
        if (Number(s.expiresUnix) <= now()) return fail(req, 'share-ended');
        const path = segs.join('/');
        const i = h.index.get(path);
        const e = i === undefined ? undefined : s.entries[i]!;
        if (e?.meta.type !== 'file') return fail(req, 404);
        const name = e.meta.name;
        const base: Record<string, string> = { 'Content-Type': typeOf(e) };
        if (url.searchParams.get('download') === '1') {
          base['Content-Disposition'] = `attachment; filename*=UTF-8''${encodeURIComponent(name)}`;
        }
        if (s.live) {
          // The size isn't known without the newest manifest: whole, no ranges.
          base['Accept-Ranges'] = 'none';
          const h2 = sandboxHeaders(base);
          if (req.method === 'HEAD') return respond(req, 200, h2, null);
          return respond(req, 200, h2, await started(s.stream(path)));
        }
        const size = s.size(path) ?? 0;
        const etag = `"${slot}.${i}"`;
        base['Accept-Ranges'] = 'bytes';
        base.ETag = etag;
        const inm = req.headers.get('If-None-Match');
        if (inm !== null && noneMatch(inm, etag)) {
          const { 'Content-Type': _, ...rest } = base;
          return respond(req, 304, sandboxHeaders(rest), null);
        }
        const rh = req.headers.get('Range');
        const ifRange = req.headers.get('If-Range');
        const applies = rh !== null && (ifRange === null || ifRange.trim() === etag);
        const range = applies ? parseRange(rh, size) : ({ kind: 'full' } as const);
        if (range.kind === 'unsatisfiable') {
          return fail(req, 416, { ...base, 'Content-Range': `bytes */${size}` });
        }
        const [status, first, last] =
          range.kind === 'part' ? [206, range.first, range.last] : [200, 0, size - 1];
        const hs = sandboxHeaders({
          ...base,
          'Content-Length': String(Math.max(0, last - first + 1)),
        });
        if (status === 206) hs.set('Content-Range', `bytes ${first}-${last}/${size}`);
        if (req.method === 'HEAD' || size === 0) return respond(req, status, hs, null);
        const body = s.stream(path, { offset: first, length: last - first + 1 });
        return respond(req, status, hs, await started(body));
      } catch (err) {
        return failShare(req, err, opts.onError);
      }
    },
  };
}

/** A share URL of the worker: `/~share/<slot>/<path>`, each segment percent-encoded. */
export function shareFileUrl(slot: string, path: string): string {
  return SHARE_PREFIX + [slot, ...path.split('/')].map(encodeURIComponent).join('/');
}

/** A new slot: 16 random bytes, in lowercase hex. */
export function newSlot(): string {
  return bytes.hex(bytes.randomBytes(16));
}
