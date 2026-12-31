// Share links (auth.md §15, api.md §17, formats.md §15): snapshots of files
// and folders, live links, what a link can't reach, and tampering. The
// server's max_value_bytes is 2,048, so a few hundred KB make a paged file.
import type { FsKeys } from '@zen/wasm';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import {
  bytes,
  openShare,
  ROOT,
  shareLink,
  Transport,
  Tree,
  type UnlockedFs,
  ZenError,
  zw,
} from '../src/index.js';
import { type World, world } from './helpers.js';

let w: World;
let ufs: UnlockedFs;
let plain: UnlockedFs;
beforeAll(async () => {
  w = await world({
    auth: { share_links: true },
    limits: { max_value_bytes: 2048, max_commit_bytes: 60_000 },
  });
  const slot = (k: FsKeys) => [
    zw.createDeviceSlot(k, w.admin.device.devicePublic, w.admin.device.frodoPublic),
  ];
  ufs = await w.session.fs(1).init(slot);
  await ufs.setPolicy({ fileKeys: true });
  plain = await w.session.fs(2).init(slot);
});
afterAll(() => w?.server.stop());

function random(n: number): Uint8Array {
  const out = new Uint8Array(n);
  for (let i = 0; i < n; i += 65536) crypto.getRandomValues(out.subarray(i, i + 65536));
  return out;
}

async function refused(p: Promise<unknown>): Promise<ZenError> {
  const e = await p.then(
    () => undefined,
    (e: unknown) => e,
  );
  expect(e).toBeInstanceOf(ZenError);
  return e as ZenError;
}

/** The share-link bearer of a fragment, for calling routes by hand. */
function bearerOf(fragment: string): string {
  const s = bytes.fromB64url(new URLSearchParams(fragment).get('zs')!);
  return `zen_sh_${bytes.b64url(zw.shareToken(s))}`;
}

/** A `fetch` that lets `edit` change the body of responses to `path`. */
function tamper(path: string, edit: (body: Uint8Array) => Uint8Array): typeof fetch {
  return async (input, init) => {
    const r = await fetch(input, init);
    if (!String(input).endsWith(path) || !r.ok) return r;
    const body = edit(new Uint8Array(await r.arrayBuffer()));
    const headers = new Headers(r.headers);
    headers.delete('content-length');
    return new Response(body as BodyInit, { status: r.status, headers });
  };
}

describe('share links', () => {
  let t: Tree;
  let small: Uint8Array;
  let big: Uint8Array;
  let fixed: Uint8Array;
  let dir: Uint8Array;
  let f: Uint8Array;
  let g: Uint8Array;
  let h: Uint8Array;
  let sib: Uint8Array;
  beforeAll(async () => {
    t = ufs.tree(Tree.newId());
    small = random(5000);
    big = random(400_000);
    dir = await t.mkdir(ROOT, 'docs');
    f = await t.create(dir, 'small.txt');
    await t.writeFile(f, small);
    g = await t.create(dir, 'big.bin');
    await t.writeFile(g, big);
    const sub = await t.mkdir(dir, 'empty');
    void sub;
    sib = await t.create(ROOT, 'secret.txt');
    await t.writeFile(sib, random(3000));
    await ufs.setPolicy({ chunking: 'fixed' });
    fixed = random(9000);
    h = await t.create(ROOT, 'fixed.bin');
    await t.writeFile(h, fixed);
    await ufs.setPolicy({ chunking: 'cdc' });
    const [vg] = await t.versions(g);
    expect(vg!.pages.length).toBeGreaterThan(1);
    const [vh] = await t.versions(h);
    expect(vh!.manifest.version).toBe(2);
  });

  it('a snapshot of a folder and a file round-trips, pinned past edits', async () => {
    const link = await shareLink(t, [dir, h], { label: 'docs' });
    expect(link.fragment).toMatch(/^zs=[A-Za-z0-9_-]{43}$/);
    const s = await openShare(w.server.url, `https://viewer.example/#${link.fragment}`);
    expect(s.live).toBe(false);
    expect(s.expiresUnix).toBe(link.expiresUnix);
    const listed = s.entries.map((e) => [e.path, e.meta.type, e.size]);
    expect(listed[0]).toEqual(['docs', 'dir', undefined]);
    expect(listed.sort()).toEqual([
      ['docs', 'dir', undefined],
      ['docs/big.bin', 'file', 400_000],
      ['docs/empty', 'dir', undefined],
      ['docs/small.txt', 'file', 5000],
      ['fixed.bin', 'file', 9000],
    ]);
    expect(bytes.equal(await s.read('docs/small.txt'), small)).toBe(true);
    expect(bytes.equal(await s.read('docs/big.bin'), big)).toBe(true);
    expect(bytes.equal(await s.read('fixed.bin'), fixed)).toBe(true);
    expect((await refused(s.read('secret.txt'))).code).toBe('not_found');
    expect((await refused(s.read('docs'))).code).toBe('bad_request');
    // An edit releases the old chunks; the link still reads the snapshot.
    const [v] = await t.versions(f);
    await t.writeFile(f, random(100), { replaces: [v!.dot] });
    expect(bytes.equal(await s.read('docs/small.txt'), small)).toBe(true);
    // The sharer lists and revokes it: 401 from then on.
    const creds = await w.session.credentials();
    const c = creds.find((x) => bytes.equal(x.id, link.id))!;
    expect([c.method, c.label, c.share]).toEqual(['share_link', 'docs', { fs: 1, live: false }]);
    await w.session.removeCredential(link.id);
    const e = await refused(openShare(w.server.url, link.fragment));
    expect(e.status).toBe(401);
    expect((await refused(s.read('docs/big.bin'))).status).toBe(401);
  });

  it("a link reads nothing beyond its share: not a sibling's chunks, not the tree", async () => {
    const link = await shareLink(t, [g]);
    const bearer = bearerOf(link.fragment);
    const tr = new Transport(w.server.url);
    const [vs] = await t.versions(sib);
    const [vg] = await t.versions(g);
    const call = (path: string, enc: never, req: unknown) =>
      refused(tr.call(path, enc, (b) => b, req as never, bearer));
    expect(
      (await call('/v1/fs/chunks/get', zw.encodeChunksGet as never, { fs: 1, ids: vs!.chunks }))
        .status,
    ).toBe(403);
    // A pinned page's chunks only with the page; another page's chunks not with it.
    const page = await tr.call(
      '/v1/fs/pages/get',
      zw.encodePagesGet,
      zw.decodePages,
      { fs: 1, ids: [vg!.pages[0]!] },
      bearer,
    );
    const ids = zw.decodeAnyPage(page.pages[0]!.data!).ids.slice(0, 3);
    const ok = await tr.call(
      '/v1/fs/chunks/get',
      zw.encodeChunksGet,
      zw.decodeChunks,
      { fs: 1, ids, page: vg!.pages[0]! },
      bearer,
    );
    expect(ok.chunks.every((c) => c.data)).toBe(true);
    expect(
      (await call('/v1/fs/chunks/get', zw.encodeChunksGet as never, { fs: 1, ids })).status,
    ).toBe(403);
    const other = zw.decodeAnyPage(
      (
        await tr.call(
          '/v1/fs/pages/get',
          zw.encodePagesGet,
          zw.decodePages,
          { fs: 1, ids: [vg!.pages[1]!] },
          bearer,
        )
      ).pages[0]!.data!,
    ).ids[0]!;
    expect(
      (
        await call('/v1/fs/chunks/get', zw.encodeChunksGet as never, {
          fs: 1,
          ids: [other],
          page: vg!.pages[0]!,
        })
      ).status,
    ).toBe(403);
    expect(
      (
        await call('/v1/fs/tree/children', zw.encodeTreeChildren as never, {
          fs: 1,
          tree: t.id,
          parent: ROOT,
        })
      ).status,
    ).toBe(403);
    expect(
      (
        await call('/v1/fs/file/get', zw.encodeFileGet as never, {
          fs: 1,
          tree: t.id,
          node: g,
        })
      ).status,
    ).toBe(403);
  });

  it('a live link follows edits, and only its own files', async () => {
    const node = await t.create(ROOT, 'live.txt');
    await t.writeFile(node, utf8('one'));
    const link = await shareLink(t, [node], { mode: 'live' });
    const s = await openShare(w.server.url, link.fragment);
    expect(s.live).toBe(true);
    expect(s.entries.map((e) => [e.path, e.size])).toEqual([['live.txt', undefined]]);
    expect(bytes.fromUtf8(await s.read('live.txt'))).toBe('one');
    const [v] = await t.versions(node);
    await t.writeFile(node, big, { replaces: [v!.dot] });
    expect(bytes.equal(await s.read('live.txt'), big)).toBe(true);
    const e = await refused(
      new Transport(w.server.url).call(
        '/v1/fs/file/get',
        zw.encodeFileGet,
        (b) => b,
        { fs: 1, tree: t.id, node: sib },
        bearerOf(link.fragment),
      ),
    );
    expect(e.status).toBe(403);
    // Folders and too many files are refused before anything is sent.
    expect((await refused(shareLink(t, [dir], { mode: 'live' }))).code).toBe('bad_request');
    const many = Array.from({ length: 65 }, () => node);
    expect((await refused(shareLink(t, many, { mode: 'live' }))).code).toBe('bad_request');
  });

  it('a reordered, dropped or swapped part is detected', async () => {
    const link = await shareLink(t, [f, g, h]);
    const edits: [string, (s: ReturnType<typeof zw.decodeShare>) => void][] = [
      ['reordered', (s) => s.parts.reverse()],
      [
        'dropped',
        (s) => {
          s.parts.pop();
          s.n -= 1;
        },
      ],
      ['another fs', (s) => (s.fs = 2)],
    ];
    for (const [what, edit] of edits) {
      const fetchFn = tamper('/v1/share/get', (b) => {
        const s = zw.decodeShare(b);
        edit(s);
        return zw.encodeShare(s);
      });
      const e = await openShare(w.server.url, link.fragment, { fetch: fetchFn }).then(
        () => undefined,
        (e: unknown) => e,
      );
      expect(e, what).toBeDefined();
    }
    // A well-formed page that isn't the one the part's manifest names:
    // its first two chunks swapped, which every other check would accept.
    const s = await openShare(w.server.url, link.fragment, {
      fetch: tamper('/v1/fs/pages/get', (b) => {
        const p = zw.decodePages(b);
        const d = zw.decodeAnyPage(p.pages[0]!.data!);
        const e = d.ids.map((id, k) => ({ id, len: d.lens?.[k] ?? 0 }));
        [e[0], e[1]] = [e[1]!, e[0]!];
        p.pages[0]!.data = d.lens ? zw.encodePage2(e) : zw.encodePage(e.map((x) => x.id));
        return zw.encodePages(p);
      }),
    });
    const why = await refused(s.read('big.bin'));
    expect(why.code, why.message).toBe('format');
  });

  it('a wrong secret, a bad link, expiry and files under the fs keys', async () => {
    const wrong = `zs=${bytes.b64url(bytes.randomBytes(32))}`;
    expect((await refused(openShare(w.server.url, wrong))).status).toBe(401);
    expect((await refused(openShare(w.server.url, 'zs=abc'))).code).toBe('bad_link');
    expect((await refused(openShare(w.server.url, 'https://x/#y=1'))).code).toBe('bad_link');
    const link = await shareLink(t, [f], { ttlSecs: 1 });
    expect((await openShare(w.server.url, link.fragment)).entries.length).toBe(1);
    await new Promise((r) => setTimeout(r, 2100));
    expect((await refused(openShare(w.server.url, link.fragment))).status).toBe(401);
    const pt = plain.tree(Tree.newId());
    const p = await pt.create(ROOT, 'p');
    await pt.writeFile(p, random(100));
    expect((await refused(shareLink(pt, [p]))).code).toBe('no_file_key');
    expect((await refused(shareLink(t, [ROOT]))).code).toBe('not_found');
  });
});

function utf8(s: string): Uint8Array {
  return bytes.utf8(s);
}
