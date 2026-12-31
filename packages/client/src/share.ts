// Share links (spec/auth.md §15, api.md §17, formats.md §15): make one for
// files or folders of a tree, and open one with nothing but its fragment.
import type { AnyPage, ManifestV2, ManifestV3, NodeMeta, SharePart } from '@zen/wasm';
import { b64url, concat, equal, fromB64url, hex, randomBytes } from './bytes.js';
import { ZenError } from './errors.js';
import { Transport, type TransportOptions } from './transport.js';
import {
  type FileVersion,
  layoutOf,
  type PageEntries,
  pageEntriesOf,
  ROOT,
  type Tree,
  type TreeNode,
} from './tree.js';
import { initWasm, zw } from './wasm.js';

/** Parts per share (formats.md §15). */
export const MAX_SHARE_PARTS = 1000;
/** Files per live link (auth.md §15). */
export const MAX_LIVE_FILES = 64;
const MAX_GET = 64;
const PREFIX = 'zen_sh_';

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
  /** A file's bytes, whole. */
  read(path: string): Promise<Uint8Array>;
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
  const byPath = new Map<string, SharePart>();
  for (const p of parts) byPath.set(p.path, p);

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

  /** A snapshot file: every page checked against the part's manifest, every chunk's length too. */
  const readSnapshot = async (m: ManifestV2 | ManifestV3): Promise<Uint8Array> => {
    const key = m.fileKey!;
    const epoch = m.keyEpoch ?? 0;
    const lay = layoutOf(m);
    const pieces: Uint8Array[] = [];
    const take = async (e: PageEntries, page?: Uint8Array) => {
      const data = await getChunks(e.ids, page, key, epoch);
      for (const [j, d] of data.entries()) {
        if (d.length !== e.lens[j]) {
          throw new ZenError(0, 'format', 'a chunk has the wrong size');
        }
        pieces.push(d);
      }
    };
    if (m.pages) {
      const bytes = await getPages(m.pages.map((p) => p.id));
      for (const [p, b] of bytes.entries()) {
        let d: AnyPage | undefined;
        try {
          d = equal(zw.pageDigest(b), m.pages[p]!.digest) ? zw.decodeAnyPage(b) : undefined;
        } catch {
          d = undefined;
        }
        const e = d && pageEntriesOf(m, lay, p, d);
        if (!e) throw new ZenError(0, 'format', `page ${p} doesn't match its manifest`);
        await take(e, m.pages[p]!.id);
      }
    } else if (m.version === 3) {
      const cs = m.chunks ?? [];
      await take({ ids: cs.map((c) => c.id), lens: cs.map((c) => c.len) });
    } else {
      const ids = m.chunks ?? [];
      await take({
        ids,
        lens: ids.map((_, i) => (i === m.n - 1 ? m.size - i * m.chunkSize : m.chunkSize)),
      });
    }
    const out = concat(...pieces);
    if (out.length !== m.size) throw new ZenError(0, 'format', 'the file has the wrong size');
    return out;
  };

  /** A live file: its newest version as the server lists it, which the link can't check. */
  const readLive = async (l: NonNullable<SharePart['live']>): Promise<Uint8Array> => {
    const r = await call('/v1/fs/file/get', zw.encodeFileGet, zw.decodeVersions, {
      fs,
      tree: l.tree,
      node: l.node,
    });
    const v = r.versions.at(-1);
    if (!v) return new Uint8Array(0);
    const pieces: Uint8Array[] = [];
    if (v.pages?.length) {
      const bytes = await getPages(v.pages);
      for (const [p, b] of bytes.entries()) {
        let ids: Uint8Array[];
        try {
          ids = zw.decodeAnyPage(b).ids;
        } catch {
          throw new ZenError(0, 'format', `page ${p} doesn't decode`);
        }
        pieces.push(...(await getChunks(ids, v.pages[p], l.fileKey, l.keyEpoch)));
      }
    } else {
      pieces.push(...(await getChunks(v.chunks ?? [], undefined, l.fileKey, l.keyEpoch)));
    }
    return concat(...pieces);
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
    read: async (path) => {
      const p = byPath.get(path);
      if (!p) throw new ZenError(404, 'not_found', `${path} is not in the share`);
      if (p.meta.type === 'dir') throw new ZenError(400, 'bad_request', `${path} is a folder`);
      if (p.manifest) return readSnapshot(p.manifest);
      if (p.live) return readLive(p.live);
      return new Uint8Array(0);
    },
  };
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
