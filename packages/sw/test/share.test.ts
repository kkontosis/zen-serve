// The worker's share routes (spec/sw.md §10) over a fake share: the
// handoff's checks, asking the pages after a restart, headers, ranges,
// live files, downloads and the error mapping.
import { bytes, type OpenedShare, type SharedEntry, ZenError } from '@zen/client';
import { encodeXattrs } from '@zen/fs';
import { describe, expect, it } from 'vitest';
import {
  askWindows,
  SANDBOX_HEADERS,
  type ShareWindow,
  shareFileUrl,
  shareMessage,
  shareSlots,
} from '../src/index.js';

const ORIGIN = 'https://view.example';
const SLOT = 'ab'.repeat(16);
const DATA = Uint8Array.from({ length: 1000 }, (_, i) => (i * 7) & 0xff);

const meta = (name: string, type: 'dir' | 'file' = 'file', xattrs?: Uint8Array) => ({
  type,
  name,
  mode: 0o644,
  mtimeMs: 0,
  ...(xattrs ? { xattrs } : {}),
});

/** A share of `entries`, every file holding `DATA`; `fault` makes its streams fail. */
function fakeShare(
  opts: { live?: boolean; expiresUnix?: bigint; fault?: () => unknown } = {},
): OpenedShare & { streams: { path: string; offset?: number; length?: number }[] } {
  const live = !!opts.live;
  const entries: SharedEntry[] = [
    { path: 'docs', meta: meta('docs', 'dir') },
    { path: 'docs/a b.txt', meta: meta('a b.txt'), ...(live ? {} : { size: DATA.length }) },
    {
      path: 'docs/typed.dat',
      meta: meta(
        'typed.dat',
        'file',
        encodeXattrs(new Map([['zen.content_type', bytes.utf8('audio/wav')]])),
      ),
      ...(live ? {} : { size: DATA.length }),
    },
    { path: 'page.html', meta: meta('page.html'), ...(live ? {} : { size: DATA.length }) },
  ];
  const streams: { path: string; offset?: number; length?: number }[] = [];
  const share = {
    fs: 1,
    live,
    expiresUnix: opts.expiresUnix ?? 4_000_000_000n,
    entries,
    streams,
    read: async () => DATA,
    size: (path: string) => (live ? undefined : entries.find((e) => e.path === path)?.size),
    stream: (path: string, o: { offset?: number; length?: number } = {}) => {
      streams.push({ path, ...o });
      if (live && (o.offset || o.length !== undefined)) {
        throw new ZenError(400, 'bad_request', 'live');
      }
      const from = o.offset ?? 0;
      const to = o.length === undefined ? DATA.length : from + o.length;
      return new ReadableStream<Uint8Array>({
        pull(c) {
          if (opts.fault) {
            c.error(opts.fault());
            return;
          }
          c.enqueue(DATA.slice(from, to));
          c.close();
        },
      });
    },
  };
  return share;
}

function slots(
  share: OpenedShare,
  ask: (slot: string) => Promise<string | undefined> = async () => undefined,
) {
  const opened: string[] = [];
  const errors: unknown[] = [];
  const s = shareSlots({
    open: async (link) => {
      opened.push(link);
      if (link === 'bad') throw new ZenError(401, 'unauthorized', 'no');
      return share;
    },
    ask,
    maxSlots: 2,
    onError: (e) => errors.push(e),
  });
  return { s, opened, errors };
}

const get = (path: string, headers: Record<string, string> = {}, method = 'GET') =>
  new Request(`${ORIGIN}${path}`, { method, headers });
const at = (p: string, slot = SLOT) => shareFileUrl(slot, p);

function sandboxed(r: Response): void {
  for (const [k, v] of SANDBOX_HEADERS) expect(r.headers.get(k), k).toBe(v);
}

describe('the handoff (sw.md §10)', () => {
  it('accepts zen-share from a window of the same origin only', () => {
    const win = { url: `${ORIGIN}/_zen/share.html`, type: 'window' };
    const msg = { type: 'zen-share', slot: SLOT, link: 'zs=x' };
    expect(shareMessage(msg, win, ORIGIN)).toEqual({ slot: SLOT, link: 'zs=x' });
    expect(shareMessage(msg, { ...win, url: 'https://app.example/x' }, ORIGIN)).toBeUndefined();
    expect(shareMessage(msg, { ...win, type: 'worker' }, ORIGIN)).toBeUndefined();
    expect(shareMessage(msg, null, ORIGIN)).toBeUndefined();
    expect(shareMessage({ ...msg, slot: 'AB'.repeat(16) }, win, ORIGIN)).toBeUndefined();
    expect(shareMessage({ ...msg, slot: 'ab' }, win, ORIGIN)).toBeUndefined();
    expect(shareMessage({ ...msg, link: 7 }, win, ORIGIN)).toBeUndefined();
    expect(shareMessage({ ...msg, type: 'zen-restart' }, win, ORIGIN)).toBeUndefined();
  });

  it("answers with the entries and their types, or the error's code", async () => {
    const { s } = slots(fakeShare());
    const a = await s.open(SLOT, 'zs=x');
    expect(a.ok && a.entries).toEqual([
      { path: 'docs', type: 'dir' },
      { path: 'docs/a b.txt', type: 'file', size: 1000, contentType: 'text/plain; charset=utf-8' },
      { path: 'docs/typed.dat', type: 'file', size: 1000, contentType: 'audio/wav' },
      { path: 'page.html', type: 'file', size: 1000, contentType: 'text/html; charset=utf-8' },
    ]);
    expect(await s.open(SLOT, 'bad')).toEqual({ ok: false, code: 'unauthorized' });
    expect(await s.open('zz', 'zs=x')).toEqual({ ok: false, code: 'bad_request' });
  });

  it('asks the windows of its origin; the first link wins, none or silence is undefined', async () => {
    const win = (
      url: string,
      answer?: string | null,
      delay = 0,
    ): ShareWindow & { asked: unknown[] } => {
      const asked: unknown[] = [];
      return {
        url,
        asked,
        postMessage(m, [port]) {
          asked.push(m);
          if (answer === undefined) return;
          setTimeout(() => (port as MessagePort).postMessage({ link: answer }), delay);
        },
      };
    };
    const other = win('https://evil.example/', 'zs=evil');
    const mine = win(`${ORIGIN}/_zen/share.html`, 'zs=mine', 20);
    expect(await askWindows([other, mine], ORIGIN, SLOT)).toBe('zs=mine');
    expect(other.asked).toEqual([]);
    expect(mine.asked).toEqual([{ type: 'zen-share-ask', slot: SLOT }]);
    expect(await askWindows([], ORIGIN, SLOT)).toBeUndefined();
    const t0 = Date.now();
    expect(
      await askWindows([win(`${ORIGIN}/a`, null), win(`${ORIGIN}/b`, null)], ORIGIN, SLOT),
    ).toBeUndefined();
    expect(Date.now() - t0).toBeLessThan(500);
    expect(await askWindows([win(`${ORIGIN}/a`)], ORIGIN, SLOT, 50)).toBeUndefined();
  });
});

describe('/~share/<slot>/<path> (sw.md §10)', () => {
  it('serves a snapshot file with ranges, validators and the sandbox', async () => {
    const share = fakeShare();
    const { s } = slots(share);
    await s.open(SLOT, 'zs=x');
    const url = at('docs/a b.txt');
    expect(url).toBe(`/~share/${SLOT}/docs/a%20b.txt`);
    const r = await s.serve(get(url));
    expect(r.status).toBe(200);
    sandboxed(r);
    expect(r.headers.get('Content-Type')).toBe('text/plain; charset=utf-8');
    expect(r.headers.get('Accept-Ranges')).toBe('bytes');
    expect(r.headers.get('Content-Length')).toBe('1000');
    expect(r.headers.get('Content-Disposition')).toBeNull();
    const etag = r.headers.get('ETag')!;
    expect(etag).toBe(`"${SLOT}.1"`);
    expect(bytes.equal(new Uint8Array(await r.arrayBuffer()), DATA)).toBe(true);

    const p = await s.serve(get(url, { Range: 'bytes=10-19' }));
    expect(p.status).toBe(206);
    sandboxed(p);
    expect(p.headers.get('Content-Range')).toBe('bytes 10-19/1000');
    expect(p.headers.get('Content-Length')).toBe('10');
    expect(bytes.equal(new Uint8Array(await p.arrayBuffer()), DATA.slice(10, 20))).toBe(true);
    expect(share.streams.at(-1)).toEqual({ path: 'docs/a b.txt', offset: 10, length: 10 });

    const tail = await s.serve(get(url, { Range: 'bytes=-5' }));
    expect(tail.headers.get('Content-Range')).toBe('bytes 995-999/1000');
    const u = await s.serve(get(url, { Range: 'bytes=1000-' }));
    expect(u.status).toBe(416);
    sandboxed(u);
    expect(u.headers.get('Content-Range')).toBe('bytes */1000');
    expect((await s.serve(get(url, { Range: 'bytes=1-2', 'If-Range': '"other"' }))).status).toBe(
      200,
    );
    expect((await s.serve(get(url, { Range: 'bytes=1-2', 'If-Range': etag }))).status).toBe(206);
    const nm = await s.serve(get(url, { 'If-None-Match': etag }));
    expect(nm.status).toBe(304);
    sandboxed(nm);
    const head = await s.serve(get(url, {}, 'HEAD'));
    expect(head.status).toBe(200);
    expect(head.headers.get('Content-Length')).toBe('1000');
    expect(await head.text()).toBe('');

    // The xattr's type, and a download.
    const typed = await s.serve(get(`${at('docs/typed.dat')}?download=1`));
    expect(typed.headers.get('Content-Type')).toBe('audio/wav');
    expect(typed.headers.get('Content-Disposition')).toBe("attachment; filename*=UTF-8''typed.dat");
    const sp = await s.serve(get(`${url}?download=1`));
    expect(sp.headers.get('Content-Disposition')).toBe("attachment; filename*=UTF-8''a%20b.txt");
    const html = await s.serve(get(at('page.html')));
    expect(html.headers.get('Content-Type')).toBe('text/html; charset=utf-8');
    sandboxed(html);
  });

  it('serves a live file whole, with no ranges', async () => {
    const share = fakeShare({ live: true });
    const { s } = slots(share);
    await s.open(SLOT, 'zs=x');
    const r = await s.serve(get(at('docs/a b.txt'), { Range: 'bytes=10-19' }));
    expect(r.status).toBe(200);
    sandboxed(r);
    expect(r.headers.get('Accept-Ranges')).toBe('none');
    expect(r.headers.get('Content-Length')).toBeNull();
    expect(r.headers.get('Content-Range')).toBeNull();
    expect(r.headers.get('ETag')).toBeNull();
    expect(bytes.equal(new Uint8Array(await r.arrayBuffer()), DATA)).toBe(true);
    expect(share.streams.at(-1)).toEqual({ path: 'docs/a b.txt' });
  });

  it('refuses what the share does not hold, and bad paths and methods', async () => {
    const { s } = slots(fakeShare());
    await s.open(SLOT, 'zs=x');
    const status = async (path: string, method = 'GET') => {
      const r = await s.serve(get(path, {}, method));
      sandboxed(r);
      return [r.status, r.headers.get('Zen-Reason')];
    };
    expect(await status(at('docs'))).toEqual([404, null]);
    expect(await status(at('nope.txt'))).toEqual([404, null]);
    expect(await status(`/~share/${SLOT}/`)).toEqual([400, null]);
    expect(await status(`/~share/${SLOT}`)).toEqual([404, null]);
    expect(await status(`/~share/${SLOT}/docs%2Fa%20b.txt`)).toEqual([400, null]);
    expect(await status(`/~share/${SLOT}/%ff`)).toEqual([400, null]);
    expect(await status('/~share/xyz/page.html')).toEqual([404, null]);
    expect(await status(at('page.html'), 'POST')).toEqual([405, null]);
  });

  it('asks the pages for an unknown slot, and is gone when none answers', async () => {
    const share = fakeShare();
    const asked: string[] = [];
    const known = new Map([[SLOT, 'zs=x']]);
    const { s, opened } = slots(share, async (slot) => {
      asked.push(slot);
      return known.get(slot);
    });
    // A restarted worker: nothing held, but the page answers.
    const r = await s.serve(get(at('page.html')));
    expect(r.status).toBe(200);
    expect(asked).toEqual([SLOT]);
    expect(opened).toEqual(['zs=x']);
    await s.serve(get(at('page.html')));
    expect(asked).toEqual([SLOT]);
    // No page holds this one.
    const other = 'cd'.repeat(16);
    const g = await s.serve(get(at('page.html', other)));
    expect([g.status, g.headers.get('Zen-Reason')]).toEqual([404, 'share-gone']);
    sandboxed(g);
    // Past `maxSlots`, the least recently used is dropped and asked for again.
    await s.open('01'.repeat(16), 'zs=x');
    await s.open('02'.repeat(16), 'zs=x');
    expect(s.size).toBe(2);
    await s.serve(get(at('page.html')));
    expect(asked).toEqual([SLOT, other, SLOT]);
  });

  it('maps the share’s errors', async () => {
    const cases: [unknown, number, string | null][] = [
      [new ZenError(401, 'unauthorized', 'revoked'), 410, 'share-ended'],
      [new ZenError(0, 'key_changed', 're-keyed'), 410, 'share-ended'],
      [new ZenError(403, 'forbidden', 'no read'), 403, 'forbidden'],
      [new ZenError(0, 'format', 'bad page'), 502, 'integrity'],
      [Object.assign(new Error('x'), { name: 'ZenCryptoError' }), 502, 'integrity'],
      [new ZenError(0, 'network', 'down'), 503, 'offline'],
      [new ZenError(404, 'not_found', 'chunk missing'), 404, null],
      [new Error('boom'), 500, null],
    ];
    for (const [err, st, reason] of cases) {
      const { s, errors } = slots(fakeShare({ fault: () => err }));
      await s.open(SLOT, 'zs=x');
      const r = await s.serve(get(at('page.html')));
      expect([r.status, r.headers.get('Zen-Reason')], String(err)).toEqual([st, reason]);
      sandboxed(r);
      expect(errors.length).toBe(st === 500 ? 1 : 0);
    }
    // Expired by the clock, before anything is fetched.
    const share = fakeShare({ expiresUnix: 1n });
    const { s } = slots(share);
    await s.open(SLOT, 'zs=x');
    const r = await s.serve(get(at('page.html')));
    expect([r.status, r.headers.get('Zen-Reason')]).toEqual([410, 'share-ended']);
    expect(share.streams).toEqual([]);
  });
});
