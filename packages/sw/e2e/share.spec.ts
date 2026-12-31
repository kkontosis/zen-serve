// Share links in Chromium (spec/sw.md §10, auth.md §15): the viewer page on
// the content origin, with the files served by the worker (previews, an
// image, audio that seeks, a streamed download, a shared page whose script
// doesn't run), a one-file link that can't reach its sibling, expired and
// revoked links, a live link, a worker restarted under an open page, and
// the viewer on the app origin. Each test has a fresh browser context: no
// account, no enrollment.
import { readFile } from 'node:fs/promises';
import { type BrowserContext, expect, type Page, test } from '@playwright/test';
import {
  bytes,
  ROOT,
  type ShareLink,
  shareLink,
  shareUrl,
  Transport,
  Tree,
  type UnlockedFs,
  zw,
} from '../../client/src/index.js';
import { PNG, type SwWorld, startSwWorld, wav } from './world.js';

let w: SwWorld;
let ufs: UnlockedFs;
let t: Tree;
let folder: Uint8Array;
let note: Uint8Array;
let sibling: Uint8Array;
const big = Uint8Array.from({ length: 300_000 }, (_, i) => (i * 13 + (i >> 9)) & 0xff);
const tone = wav(20);
/** A page whose script, if it ran, would say so in its title and a global. */
const PAGE =
  '<!doctype html><html><head><title>untouched</title>' +
  '<script>document.title = "ran"; window.ran = 1;</script></head>' +
  '<body><h1 id="h">shared page</h1><img id="dot" src="dot.png" alt=""></body></html>';

test.describe.configure({ mode: 'serial' });
test.beforeAll(async () => {
  w = await startSwWorld({ auth: { share_links: true } });
  ufs = await w.unlock();
  await ufs.setPolicy({ fileKeys: true });
  t = ufs.tree(Tree.newId());
  folder = await t.mkdir(ROOT, 'shared');
  const put = async (dir: Uint8Array, name: string, data: Uint8Array) => {
    const n = await t.create(dir, name);
    await t.writeFile(n, data);
    return n;
  };
  note = await put(folder, 'note.txt', bytes.utf8('hello shared'));
  await put(folder, 'dot.png', PNG);
  await put(folder, 'tone.wav', tone);
  await put(folder, 'page.html', bytes.utf8(PAGE));
  await put(folder, 'big.bin', big);
  sibling = await put(ROOT, 'secret.txt', bytes.utf8('not for the link'));
});
test.afterAll(async () => {
  ufs?.close();
  await w?.stop();
});

const viewer = () => `${w.content}/_zen/share.html`;

/** Open `link` in a fresh context's viewer page, once it has listed the share. */
async function open(
  ctx: BrowserContext,
  link: ShareLink,
  at = viewer(),
  ready = /Shared files|Live link/,
): Promise<Page> {
  const page = await ctx.newPage();
  await page.goto(shareUrl(at, link));
  await expect(page.locator('#status')).toHaveText(ready);
  return page;
}

const entry = (page: Page, path: string) => page.locator(`#entries li[data-path="${path}"]`);

/** The slot the page handed the worker, from a download link. */
async function slotOf(page: Page): Promise<string> {
  const href = await page.locator('#entries a.download').first().getAttribute('href');
  return href!.split('/')[2]!;
}

/** `fetch` from the page: status, a few headers and the body as text. */
function fetchIn(page: Page, path: string, headers: Record<string, string> = {}) {
  return page.evaluate(
    async ([p, h]) => {
      const r = await fetch(p, { headers: h, cache: 'no-store' });
      return {
        status: r.status,
        reason: r.headers.get('zen-reason'),
        csp: r.headers.get('content-security-policy'),
        ranges: r.headers.get('accept-ranges'),
        text: await r.text(),
      };
    },
    [path, headers] as const,
  );
}

test('a folder snapshot on the content origin: previews, media that seeks, a download, no scripts', async ({
  browser,
}) => {
  const link = await shareLink(t, [folder]);
  const ctx = await browser.newContext();
  const ranges: { status: number; sw: boolean }[] = [];
  ctx.on('response', (r) => {
    if (r.url().includes('/~share/') && r.url().endsWith('/tone.wav')) {
      ranges.push({ status: r.status(), sw: r.fromServiceWorker() });
    }
  });
  const page = await open(ctx, link);
  // The secret is gone from the address bar.
  expect(await page.evaluate(() => location.hash)).toBe('');
  expect(page.url()).toBe(viewer());
  expect(
    await page.locator('#entries li').evaluateAll((ls) => ls.map((l) => l.dataset.path)),
  ).toEqual([
    'shared',
    'shared/big.bin',
    'shared/dot.png',
    'shared/note.txt',
    'shared/page.html',
    'shared/tone.wav',
  ]);
  // Text.
  await entry(page, 'shared/note.txt').locator('button.show').click();
  await expect(page.locator('#view-body pre')).toHaveText('hello shared');
  // An image.
  await entry(page, 'shared/dot.png').locator('button.show').click();
  const img = page.locator('#view-body img');
  await expect.poll(() => img.evaluate((i: HTMLImageElement) => i.naturalWidth)).toBe(1);
  // Audio, seeking through ranges the worker answers.
  await entry(page, 'shared/tone.wav').locator('button.show').click();
  const audio = page.locator('#view-body audio');
  await expect.poll(() => audio.evaluate((a: HTMLAudioElement) => a.readyState)).toBeGreaterThan(0);
  expect(await audio.evaluate((a: HTMLAudioElement) => a.duration)).toBeCloseTo(20, 0);
  await audio.evaluate((a: HTMLAudioElement) => {
    a.currentTime = 15;
  });
  await expect.poll(() => audio.evaluate((a: HTMLAudioElement) => a.seeking)).toBe(false);
  expect(await audio.evaluate((a: HTMLAudioElement) => a.currentTime)).toBeCloseTo(15, 0);
  expect(ranges.some((r) => r.status === 206 && r.sw)).toBe(true);
  // A download, streamed by the worker.
  const dl = page.waitForEvent('download');
  await entry(page, 'shared/big.bin').locator('a.download').click();
  const d = await dl;
  expect(d.suggestedFilename()).toBe('big.bin');
  expect(Buffer.from(await readFile((await d.path())!)).equals(Buffer.from(big))).toBe(true);
  // Text is saved too, not shown: the worker says `attachment`.
  const dl2 = page.waitForEvent('download');
  await entry(page, 'shared/note.txt').locator('a.download').click();
  const d2 = await dl2;
  expect(d2.suggestedFilename()).toBe('note.txt');
  expect(await readFile((await d2.path())!, 'utf8')).toBe('hello shared');
  // A shared page opens in a tab of its own, under the sandbox: its image loads, its script doesn't run.
  const tab = ctx.waitForEvent('page');
  await entry(page, 'shared/page.html').locator('button.show').click();
  const p = await tab;
  await expect(p.locator('#h')).toHaveText('shared page');
  await expect
    .poll(() => p.locator('#dot').evaluate((i: HTMLImageElement) => i.naturalWidth))
    .toBe(1);
  expect(await p.title()).toBe('untouched');
  expect(await p.evaluate(() => (window as { ran?: number }).ran)).toBeUndefined();
  const slot = await slotOf(page);
  const r = await fetchIn(page, `/~share/${slot}/shared/page.html`);
  expect(r.csp).toContain("script-src 'none'");
  await ctx.close();
});

test("a one-file link shows only its file and can't reach the sibling", async ({ browser }) => {
  const link = await shareLink(t, [note]);
  const ctx = await browser.newContext();
  const page = await open(ctx, link);
  expect(
    await page.locator('#entries li').evaluateAll((ls) => ls.map((l) => l.dataset.path)),
  ).toEqual(['note.txt']);
  // A one-file share is shown at once.
  await expect(page.locator('#view-body pre')).toHaveText('hello shared');
  const slot = await slotOf(page);
  for (const path of ['secret.txt', 'shared/note.txt', 'shared/page.html']) {
    const r = await fetchIn(page, `/~share/${slot}/${path}`);
    expect(r.status, path).toBe(404);
  }
  // The server refuses the sibling's chunks to the link's bearer.
  const secret = bytes.fromB64url(new URLSearchParams(link.fragment).get('zs')!);
  const bearer = `zen_sh_${bytes.b64url(zw.shareToken(secret))}`;
  const [v] = await t.versions(sibling);
  const refused = await new Transport(w.server.url)
    .call('/v1/fs/chunks/get', zw.encodeChunksGet, (b) => b, { fs: 1, ids: v!.chunks }, bearer)
    .then(
      () => 200,
      (e: { status: number }) => e.status,
    );
  expect(refused).toBe(403);
  await ctx.close();
});

test('an expired link and a revoked one have ended', async ({ browser }) => {
  const short = await shareLink(t, [note], { ttlSecs: 1 });
  await new Promise((r) => setTimeout(r, 2100));
  const ctx = await browser.newContext();
  await open(ctx, short, viewer(), /This link has ended/);
  // Revoked while its page is open: the worker's next answer is 410.
  const link = await shareLink(t, [folder]);
  const page = await open(ctx, link);
  const slot = await slotOf(page);
  expect((await fetchIn(page, `/~share/${slot}/shared/note.txt`)).text).toBe('hello shared');
  await w.session.removeCredential(link.id);
  const r = await fetchIn(page, `/~share/${slot}/shared/note.txt`);
  expect([r.status, r.reason]).toEqual([410, 'share-ended']);
  await entry(page, 'shared/note.txt').locator('button.show').click();
  await expect(page.locator('#status')).toContainText('This link has ended');
  await open(ctx, link, viewer(), /This link has ended/);
  await ctx.close();
});

test('a live link shows the newest version, whole', async ({ browser }) => {
  const node = await t.create(ROOT, 'live.txt');
  await t.writeFile(node, bytes.utf8('one'));
  const link = await shareLink(t, [node], { mode: 'live' });
  const ctx = await browser.newContext();
  const page = await open(ctx, link);
  await expect(page.locator('#view-body pre')).toHaveText('one');
  const [v] = await t.versions(node);
  await t.writeFile(node, bytes.utf8('two'), { replaces: [v!.dot] });
  await entry(page, 'live.txt').locator('button.show').click();
  await expect(page.locator('#view-body pre')).toHaveText('two');
  const slot = await slotOf(page);
  const r = await fetchIn(page, `/~share/${slot}/live.txt`, { Range: 'bytes=1-1' });
  expect([r.status, r.ranges, r.text]).toEqual([200, 'none', 'two']);
  await ctx.close();
});

test('a worker stopped under an open page asks it for the link again', async ({ browser }) => {
  const link = await shareLink(t, [folder]);
  const ctx = await browser.newContext();
  const page = await open(ctx, link);
  await entry(page, 'shared/tone.wav').locator('button.show').click();
  const audio = page.locator('#view-body audio');
  await expect.poll(() => audio.evaluate((a: HTMLAudioElement) => a.readyState)).toBeGreaterThan(0);
  const slot = await slotOf(page);
  const cdp = await ctx.newCDPSession(page);
  await cdp.send('ServiceWorker.enable');
  await cdp.send('ServiceWorker.stopAllWorkers');
  // A fetch the page's script doesn't retry: the worker itself asks the page.
  const r = await fetchIn(page, `/~share/${slot}/shared/note.txt`);
  expect([r.status, r.text]).toEqual([200, 'hello shared']);
  await cdp.send('ServiceWorker.stopAllWorkers');
  await audio.evaluate((a: HTMLAudioElement) => {
    a.currentTime = 18;
  });
  await expect.poll(() => audio.evaluate((a: HTMLAudioElement) => a.seeking)).toBe(false);
  expect(await audio.evaluate((a: HTMLAudioElement) => a.currentTime)).toBeCloseTo(18, 0);
  // Another page of the origin, holding no slot, gets nothing for it.
  const other = await ctx.newPage();
  await other.goto(`${w.content}/_zen/share.html`);
  await expect(other.locator('#status')).toContainText('open the link you were given again');
  await page.close();
  await cdp.detach().catch(() => {});
  const cdp2 = await ctx.newCDPSession(other);
  await cdp2.send('ServiceWorker.enable');
  await cdp2.send('ServiceWorker.stopAllWorkers');
  const g = await fetchIn(other, `/~share/${slot}/shared/note.txt`);
  expect([g.status, g.reason]).toEqual([404, 'share-gone']);
  await ctx.close();
});

test('on the app origin: the list, a text preview and a download, with no worker', async ({
  browser,
}) => {
  const link = await shareLink(t, [folder]);
  const ctx = await browser.newContext();
  const seen: string[] = [];
  ctx.on('request', (r) => {
    seen.push(r.url());
  });
  const at = `${w.app}/unencrypted/share/share.html`;
  const page = await open(ctx, link, at);
  expect(await page.evaluate(() => location.hash)).toBe('');
  await expect(page.locator('#note')).toBeVisible();
  expect(await page.locator('#entries li').count()).toBe(6);
  await entry(page, 'shared/note.txt').locator('button.show').click();
  await expect(page.locator('#view-body pre')).toHaveText('hello shared');
  // Images and media aren't shown here: only saved.
  await expect(entry(page, 'shared/dot.png').locator('button.show')).toHaveCount(0);
  const dl = page.waitForEvent('download');
  await entry(page, 'shared/big.bin').locator('button.download').click();
  const d = await dl;
  expect(d.suggestedFilename()).toBe('big.bin');
  expect(Buffer.from(await readFile((await d.path())!)).equals(Buffer.from(big))).toBe(true);
  expect(await page.evaluate(() => !!navigator.serviceWorker?.controller)).toBe(false);
  expect(seen.filter((u) => u.includes('/~share/'))).toEqual([]);
  await ctx.close();
});
