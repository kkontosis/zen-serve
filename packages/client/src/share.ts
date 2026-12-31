// Share links (spec/auth.md §15, api.md §17, formats.md §15): make one for
// files or folders of a tree, and open one with nothing but its fragment.
import type { AnyPage, ManifestV2, ManifestV3, NodeMeta, SharePart } from '@zen/wasm';
import { b64url, concat, equal, fromB64url, hex, randomBytes } from './bytes.js';
import { ZenError } from './errors.js';
import { Transport, type TransportOptions } from './transport.js';
import {
  type FileVersion,
  type Layout,
  layoutOf,
  type PageEntries,
  pageEntriesOf,
  ROOT,
  type Tree,
  type TreeNode,
} from './tree.js';
import { initWasm, zw } from './wasm.js';
import { CHUNK_SIZE } from './writer.js';

/** Parts per share (formats.md §15). */
export const MAX_SHARE_PARTS = 1000;
/** Files per live link (auth.md §15). */
export const MAX_LIVE_FILES = 64;
const MAX_GET = 64;
const PREFIX = 'zen_sh_';
/** A stream's first window, doubling up to `STREAM_WINDOW` (as `Tree.readStream`). */
const FIRST_WINDOW = 64 << 10;
const STREAM_WINDOW = 4 << 20;
const READ_AHEAD = 3;
/** Checked pages kept per opened share. */
const PAGE_MEMO = 256;

/** Options of `shareLink`. */
export interface ShareOptions {
  /**
   * `snapshot` (default): the files as they are now, folders included,
   * pinned until the link ends, every byte authenticated by the link.
   * `live`: up to 64 files, each read at its newest version; the server
   * can serve an older version or leave chunks out (auth.md §15).
   */
  mode?: 'snapshot' | 'live';
  /** Lifetime in seconds: default 7 days, at most 365 days. */
  ttlSecs?: number;
  /** A label for the sharer's credential list (at most 128 bytes). */
  label?: string;
}

/** A link made by `shareLink`. */
export interface ShareLink {
  /** The URL fragment, `zs=<secret>`: append it to the viewer's URL after `#`. */
  fragment: string;
  /** The credential id, to revoke the link with `removeCredential`. */
  id: Uint8Array;
  /** When the link ends (Unix seconds). */
  expiresUnix: bigint;
}

/**
 * Share `nodes` of `tree` as a link. A snapshot takes each file's newest
 * version and each folder with everything under it; a live link takes
 * files only. Files must have a file key of their own (fs.md §4.2):
 * otherwise 400 `no_file_key`. The secret stays in the returned fragment:
 * the server sees only the token derived from it.
 */
export async function shareLink(
  tree: Tree,
  nodes: Uint8Array[],
  opts: ShareOptions = {},
): Promise<ShareLink> {
  const live = opts.mode === 'live';
  if (!nodes.length) throw new ZenError(400, 'bad_request', 'nothing to share');
  if (live && nodes.length > MAX_LIVE_FILES) {
    throw new ZenError(400, 'bad_request', `a live link holds at most ${MAX_LIVE_FILES} files`);
  }
  const parts: SharePart[] = [];
  const chunks: Uint8Array[] = [];
  const pages: Uint8Array[] = [];
  const add = (p: SharePart) => {
    if (parts.length >= MAX_SHARE_PARTS) {
      throw new ZenError(400, 'bad_request', `a link holds at most ${MAX_SHARE_PARTS} entries`);
    }
    parts.push(p);
  };
  const walk = async (n: TreeNode, path: string): Promise<void> => {
    const meta = metaOf(n);
    const here = path ? `${path}/${meta.name}` : meta.name;
    if (meta.type === 'dir') {
      if (live) throw new ZenError(400, 'bad_request', `${here}: a live link holds files only`);
      add({ path: here, meta });
      for (const c of await tree.list(n.id)) {
        if (c.meta) await walk(c, here);
      }
      return;
    }
    const v = meta.type === 'file' ? await tree.version(n.id) : undefined;
    if (!v) {
      if (live) throw new ZenError(400, 'bad_request', `${here}: no content to follow`);
      add({ path: here, meta });
      return;
    }
    const m = keyed(v, here);
    if (live) {
      add({
        path: here,
        meta,
        live: { tree: tree.id, node: n.id, fileKey: m.fileKey!, keyEpoch: m.keyEpoch ?? 0 },
      });
      return;
    }
    add({ path: here, meta, manifest: m });
    chunks.push(...v.chunks);
    pages.push(...v.pages);
  };
  const got = await tree.get(nodes);
  for (const [i, n] of got.entries()) {
    if (!n || equal(nodes[i]!, ROOT)) {
      throw new ZenError(404, 'not_found', `no node ${hex(nodes[i]!)}`);
    }
    await walk(n, '');
  }
  const fs = tree.fs.id;
  const secret = randomBytes(32);
  const sealed = parts.map((p, i) => zw.sealSharePart(secret, fs, i, parts.length, p));
  const r = await tree.fs.session.call(
    '/v1/share/create',
    zw.encodeShareCreate,
    zw.decodeShareCreated,
    {
      fs,
      token: zw.shareToken(secret),
      parts: sealed,
      ...(live
        ? { live: { tree: tree.id, nodes } }
        : { pins: { chunks: unique(chunks), pages: unique(pages) } }),
      ...(opts.ttlSecs !== undefined ? { ttl_secs: BigInt(opts.ttlSecs) } : {}),
      ...(opts.label !== undefined ? { label: opts.label } : {}),
    },
  );
  return { fragment: `zs=${b64url(secret)}`, id: r.id, expiresUnix: r.expires_unix };
}

function metaOf(n: TreeNode): NodeMeta {
  if (!n.meta) throw new ZenError(0, 'unreadable', `node ${hex(n.id)} has no readable meta`);
  return n.meta;
}

/** A version's manifest, which must carry a file key. */
function keyed(v: FileVersion, path: string): ManifestV2 | ManifestV3 {
  const m = v.manifest;
  if (m.version === 1 || !m.fileKey) {
    throw new ZenError(
      400,
      'no_file_key',
      `${path} is sealed under the fs keys: turn on file keys and write it again`,
    );
  }
  return m;
}

function unique(ids: Uint8Array[]): Uint8Array[] {
  const seen = new Map<string, Uint8Array>();
  for (const id of ids) seen.set(hex(id), id);
  return [...seen.values()];
}

/** An entry of an opened share. */
export interface SharedEntry {
  /** Its path in the share, `/`-separated, without a leading `/`. */
  path: string;
  meta: NodeMeta;
  /** The file size, for a snapshot file (a live file's size is known once read). */
  size?: number;
}

/** A share link, opened. */
export interface OpenedShare {
  fs: number;
  /** A live link (newest versions, weaker integrity) rather than a snapshot. */
  live: boolean;
  /** When the link ends (Unix seconds). */
  expiresUnix: bigint;
  /** Its folders and files, in the sharer's order. */
  entries: SharedEntry[];
  /** A file's bytes, whole, in memory: `stream` for large files. */
  read(path: string): Promise<Uint8Array>;
  /**
   * A file's bytes as a stream, fetched lazily in windows of whole chunks
   * (the first about 64 KiB, doubling to about 4 MiB, `readAhead` more
   * ahead, default 3), fetching only the pages a window touches, each
   * checked against the manifest. A live file is read whole: `offset` or
   * `length` on one throws `bad_request`. Throws `not_found` for a path
   * not in the share, `bad_request` for a folder.
   */
  stream(path: string, opts?: ShareStreamOptions): ReadableStream<Uint8Array>;
  /** A snapshot file's size; undefined for a live file. Throws as `stream`. */
  size(path: string): number | undefined;
}

/** Options of `OpenedShare.stream`. */
export interface ShareStreamOptions {
  /** First byte (default 0). */
  offset?: number;
  /** Bytes to read (default to the end). */
  length?: number;
  /** Windows fetched ahead (default 3). */
  readAhead?: number;
}

/**
 * Open a share link: `link` is the fragment (`zs=…`, with or without `#`)
 * or a whole URL carrying it. Needs no account; the secret never leaves
 * this client.
 */
export async function openShare(
  url: string,
  link: string,
  opts: TransportOptions & { wasm?: URL | string | Response | BufferSource } = {},
): Promise<OpenedShare> {
  await initWasm(opts.wasm);
  const secret = secretOf(link);
  const t = new Transport(url, opts);
  const bearer = PREFIX + b64url(zw.shareToken(secret));
  const call = <Req, Res>(
    path: string,
    enc: (v: Req) => Uint8Array,
    dec: (b: Uint8Array) => Res,
    req: Req,
  ) => t.call(path, enc, dec, req, bearer);
  const first = await call('/v1/share/get', zw.encodeShareGet, zw.decodeShare, {});
  const sealed = [...first.parts];
  while (sealed.length < first.n) {
    const more = await call('/v1/share/get', zw.encodeShareGet, zw.decodeShare, {
      from: sealed.length,
    });
    if (!more.parts.length || more.n !== first.n) {
      throw new ZenError(0, 'format', 'the share changed while it was read');
    }
    sealed.push(...more.parts);
  }
  if (sealed.length !== first.n || first.n === 0) {
    throw new ZenError(0, 'format', 'the share has the wrong number of parts');
  }
  const { fs, live } = first;
  const parts = sealed.map((s, i) => zw.openSharePart(secret, fs, i, first.n, s));
  const indexOf = new Map<string, number>();
  for (const [k, p] of parts.entries()) indexOf.set(p.path, k);

  const getChunks = async (
    ids: Uint8Array[],
    page: Uint8Array | undefined,
    fileKey: Uint8Array,
    keyEpoch: number,
  ): Promise<Uint8Array[]> => {
    const out: Uint8Array[] = [];
    for (let i = 0; i < ids.length; i += MAX_GET) {
      const batch = ids.slice(i, i + MAX_GET);
      const r = await call('/v1/fs/chunks/get', zw.encodeChunksGet, zw.decodeChunks, {
        fs,
        ids: batch,
        ...(page ? { page } : {}),
      });
      for (const [j, c] of r.chunks.entries()) {
        if (!c.data || !equal(c.id, batch[j]!)) {
          throw new ZenError(404, 'not_found', `chunk ${hex(batch[j]!)} is missing`);
        }
        try {
          out.push(zw.openFileChunk(fs, fileKey, keyEpoch, c.id, c.data));
        } catch {
          throw new ZenError(
            0,
            live ? 'key_changed' : 'format',
            live ? 'the file was re-keyed: ask for a new link' : `chunk ${hex(c.id)} doesn't open`,
          );
        }
      }
    }
    return out;
  };
  const getPages = async (ids: Uint8Array[]): Promise<Uint8Array[]> => {
    const out: Uint8Array[] = [];
    for (let i = 0; i < ids.length; i += MAX_GET) {
      const batch = ids.slice(i, i + MAX_GET);
      const r = await call('/v1/fs/pages/get', zw.encodePagesGet, zw.decodePages, {
        fs,
        ids: batch,
      });
      for (const [j, p] of r.pages.entries()) {
        if (!p.data) throw new ZenError(404, 'not_found', `page ${hex(batch[j]!)} is missing`);
        out.push(p.data);
      }
    }
    return out;
  };

  /** Each snapshot file's layout and checked pages, by part index and page (the page memo). */
  const layouts = new Map<number, Layout>();
  const memo = new Map<string, PageEntries>();
  const layout = (k: number, m: ManifestV2 | ManifestV3): Layout => {
    let l = layouts.get(k);
    if (!l) {
      // Its chunks and pages add up to its size: zen-core checks that when the part opens.
      l = layoutOf(m);
      layouts.set(k, l);
    }
    return l;
  };
  /** Pages `p0..=p1` of part `k`'s manifest, each checked against its digest and its place. */
  const pagesOf = async (
    k: number,
    m: ManifestV2 | ManifestV3,
    lay: Layout,
    p0: number,
    p1: number,
  ): Promise<PageEntries[]> => {
    const refs = m.pages!;
    const out: (PageEntries | undefined)[] = [];
    const todo: number[] = [];
    for (let p = p0; p <= p1; p++) {
      const key = `${k}.${p}`;
      const e = memo.get(key);
      if (e) {
        // Most recently used last.
        memo.delete(key);
        memo.set(key, e);
      } else {
        todo.push(p);
      }
      out.push(e);
    }
    const got = await getPages(todo.map((p) => refs[p]!.id));
    for (const [j, b] of got.entries()) {
      const p = todo[j]!;
      let d: AnyPage | undefined;
      try {
        d = equal(zw.pageDigest(b), refs[p]!.digest) ? zw.decodeAnyPage(b) : undefined;
      } catch {
        d = undefined;
      }
      const e = d && pageEntriesOf(m, lay, p, d);
      if (!e) throw new ZenError(0, 'format', `page ${p} doesn't match its manifest`);
      out[p - p0] = e;
      memo.set(`${k}.${p}`, e);
    }
    for (const key of memo.keys()) {
      if (memo.size <= PAGE_MEMO) break;
      memo.delete(key);
    }
    return out as PageEntries[];
  };
  /** The chunks bytes `a..e` of part `k` fall in, fetching only the pages they are listed in. */
  const spansOf = async (
    k: number,
    m: ManifestV2 | ManifestV3,
    a: number,
    e: number,
  ): Promise<Span[]> => {
    const lay = layout(k, m);
    const out: Span[] = [];
    if (m.pages) {
      const p0 = locate(lay.bytes, a);
      const p1 = locate(lay.bytes, e - 1);
      const pages = await pagesOf(k, m, lay, p0, p1);
      for (let p = p0; p <= p1; p++) {
        const pg = pages[p - p0]!;
        let start = lay.bytes[p]!;
        for (let i = 0; i < pg.ids.length && start < e; i++) {
          const len = pg.lens[i]!;
          if (start + len > a) out.push({ id: pg.ids[i]!, start, len, page: m.pages[p]!.id });
          start += len;
        }
      }
    } else if (m.version === 3) {
      const cs = m.chunks!;
      for (let i = locate(lay.bytes, a); i < cs.length && lay.bytes[i]! < e; i++) {
        out.push({ id: cs[i]!.id, start: lay.bytes[i]!, len: cs[i]!.len });
      }
    } else {
      const ids = m.chunks!;
      const cs = m.chunkSize;
      for (let i = Math.floor(a / cs); i < ids.length && i * cs < e; i++) {
        out.push({ id: ids[i]!, start: i * cs, len: i === m.n - 1 ? m.size - i * cs : cs });
      }
    }
    return out;
  };
  /** Bytes `a..b` from the chunks `spans` (which cover them), each chunk's length checked. */
  const readSpans = async (
    spans: Span[],
    a: number,
    b: number,
    key: Uint8Array,
    epoch: number,
  ): Promise<Uint8Array> => {
    const out = new Uint8Array(b - a);
    for (let i = 0; i < spans.length; ) {
      // Consecutive chunks of one page (or of none) go in one request.
      let j = i + 1;
      while (j < spans.length && spans[j]!.page === spans[i]!.page) j++;
      const group = spans.slice(i, j);
      const data = await getChunks(
        group.map((x) => x.id),
        group[0]!.page,
        key,
        epoch,
      );
      for (const [n, x] of group.entries()) {
        const plain = data[n]!;
        if (plain.length !== x.len) throw new ZenError(0, 'format', 'a chunk has the wrong size');
        const from = Math.max(a, x.start) - x.start;
        const to = Math.min(b, x.start + x.len) - x.start;
        out.set(plain.subarray(from, to), x.start + from - a);
      }
      i = j;
    }
    return out;
  };

  /** A snapshot file's bytes `offset..offset+length`, in windows of whole chunks. */
  const streamSnapshot = (
    k: number,
    m: ManifestV2 | ManifestV3,
    offset: number,
    length: number | undefined,
    ahead: number,
  ): ReadableStream<Uint8Array> => {
    const end = Math.min(m.size, length === undefined ? m.size : offset + length);
    let next = offset;
    let window = FIRST_WINDOW;
    return windowed(async () => {
      if (next >= end) return undefined;
      const a = next;
      const e = Math.min(end, a + window);
      window = Math.min(STREAM_WINDOW, window * 2);
      const spans = await spansOf(k, m, a, e);
      const last = spans.at(-1);
      // Whole chunks covering a..e, or the stream would stop short (or never advance).
      if (!last || spans[0]!.start > a || last.start + last.len < e) {
        throw new ZenError(0, 'format', 'the file has the wrong size');
      }
      const b = Math.min(end, last.start + last.len);
      next = b;
      return { read: readSpans(spans, a, b, m.fileKey!, m.keyEpoch ?? 0) };
    }, ahead);
  };

  /** A live file: its newest version as the server lists it, which the link can't check. */
  const streamLive = (l: NonNullable<SharePart['live']>, ahead: number) => {
    let v: { chunks?: Uint8Array[]; pages?: Uint8Array[] } | undefined;
    let started = false;
    let page: Uint8Array | undefined;
    let ids: Uint8Array[] = [];
    let lens: number[] | undefined;
    let nextPage = 0;
    let at = 0;
    let window = FIRST_WINDOW;
    return windowed(async () => {
      if (!started) {
        started = true;
        const r = await call('/v1/fs/file/get', zw.encodeFileGet, zw.decodeVersions, {
          fs,
          tree: l.tree,
          node: l.node,
        });
        v = r.versions.at(-1);
        if (v && !v.pages?.length) ids = v.chunks ?? [];
      }
      if (!v) return undefined;
      const pages = v.pages ?? [];
      while (at >= ids.length) {
        if (nextPage >= pages.length) return undefined;
        page = pages[nextPage]!;
        const [b] = await getPages([page]);
        let d: AnyPage;
        try {
          d = zw.decodeAnyPage(b!);
        } catch {
          throw new ZenError(0, 'format', `page ${nextPage} doesn't decode`);
        }
        nextPage++;
        ids = d.ids;
        lens = d.lens;
        at = 0;
      }
      // About `window` bytes of chunks, at least one; a length unknown counts as a fixed chunk.
      let n = 0;
      for (let sum = 0; at + n < ids.length && (n === 0 || sum < window); n++) {
        sum += lens?.[at + n] ?? CHUNK_SIZE;
      }
      window = Math.min(STREAM_WINDOW, window * 2);
      const take = ids.slice(at, at + n);
      at += n;
      return { read: getChunks(take, page, l.fileKey, l.keyEpoch).then((c) => concat(...c)) };
    }, ahead);
  };

  const partOf = (path: string): [number, SharePart] => {
    const k = indexOf.get(path);
    if (k === undefined) throw new ZenError(404, 'not_found', `${path} is not in the share`);
    const p = parts[k]!;
    if (p.meta.type === 'dir') throw new ZenError(400, 'bad_request', `${path} is a folder`);
    return [k, p];
  };
  const stream = (path: string, o: ShareStreamOptions = {}): ReadableStream<Uint8Array> => {
    const [k, p] = partOf(path);
    const offset = o.offset ?? 0;
    if (!Number.isSafeInteger(offset) || offset < 0) {
      throw new ZenError(400, 'bad_request', 'offset must be a whole number of bytes');
    }
    if (o.length !== undefined && (!Number.isSafeInteger(o.length) || o.length < 0)) {
      throw new ZenError(400, 'bad_request', 'length must be a whole number of bytes');
    }
    const ahead = Math.max(0, o.readAhead ?? READ_AHEAD);
    if (p.manifest) return streamSnapshot(k, p.manifest, offset, o.length, ahead);
    if (p.live) {
      if (offset !== 0 || o.length !== undefined) {
        throw new ZenError(400, 'bad_request', `${path} is live: it is read whole`);
      }
      return streamLive(p.live, ahead);
    }
    return new ReadableStream({ start: (c) => c.close() });
  };

  return {
    fs,
    live,
    expiresUnix: first.expires_unix,
    entries: parts.map((p) => ({
      path: p.path,
      meta: p.meta,
      ...(p.manifest ? { size: p.manifest.size } : {}),
    })),
    size: (path) => {
      const [, p] = partOf(path);
      return p.live ? undefined : (p.manifest?.size ?? 0);
    },
    stream,
    read: async (path) => collect(stream(path)),
  };
}

/** A chunk a range falls in: its id, where it starts, its plaintext length, and its page. */
interface Span {
  id: Uint8Array;
  start: number;
  len: number;
  page?: Uint8Array;
}

/** The last `i` with `starts[i] <= x`, below the final entry (the end). */
function locate(starts: number[], x: number): number {
  let lo = 0;
  let hi = Math.max(0, starts.length - 2);
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (starts[mid]! <= x) lo = mid;
    else hi = mid - 1;
  }
  return lo;
}

/**
 * A stream of windows: `plan` gives each window's read (boxed, so it
 * isn't awaited with the plan), or undefined at the end. Nothing is fetched until the first read, then the window read
 * and `ahead` more, so memory stays at a few windows.
 */
function windowed(
  plan: () => Promise<{ read: Promise<Uint8Array> } | undefined>,
  ahead: number,
): ReadableStream<Uint8Array> {
  const queue: Promise<Uint8Array>[] = [];
  let done = false;
  let cancelled = false;
  return new ReadableStream<Uint8Array>(
    {
      pull: async (ctl) => {
        while (!cancelled && !done && queue.length <= ahead) {
          const w = await plan();
          if (!w) {
            done = true;
            break;
          }
          w.read.catch(() => {});
          queue.push(w.read);
        }
        const p = queue.shift();
        if (!p) {
          ctl.close();
          return;
        }
        ctl.enqueue(await p);
      },
      cancel: () => {
        cancelled = true;
        queue.length = 0;
      },
    },
    // Pulled only when read: a buffered window would be one more ahead.
    { highWaterMark: 0 },
  );
}

async function collect(s: ReadableStream<Uint8Array>): Promise<Uint8Array> {
  const pieces: Uint8Array[] = [];
  const r = s.getReader();
  for (;;) {
    const x = await r.read();
    if (x.done) return concat(...pieces);
    pieces.push(x.value);
  }
}

/**
 * The URL that opens `link` in a viewer page (spec/sw.md §10): the
 * viewer's URL, without any fragment of its own, then `#zs=…`.
 */
export function shareUrl(viewer: string | URL, link: ShareLink | string): string {
  const u = new URL(viewer);
  u.hash = '';
  const frag = typeof link === 'string' ? link.replace(/^.*#/, '') : link.fragment;
  return `${u.href}#${frag}`;
}

/** The secret of a link: its `zs` fragment parameter. */
function secretOf(link: string): Uint8Array {
  const frag = link.includes('#') ? link.slice(link.indexOf('#') + 1) : link;
  const zs = new URLSearchParams(frag).get('zs');
  let s: Uint8Array | undefined;
  try {
    s = zs ? fromB64url(zs) : undefined;
  } catch {
    s = undefined;
  }
  if (s?.length !== 32) throw new ZenError(0, 'bad_link', 'the link has no valid secret');
  return s;
}
