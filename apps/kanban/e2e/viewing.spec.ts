// Kanban's "Enable viewing" (spec/sw.md §8, TD-SW-IDENTITY option 1): a
// member signed in with a password restores their identity once from the
// recovery code, keeps it in the app's vault, and enrolls a viewer worker
// on the content origin; an admin approves it in their own browser, and the
// worker then serves the board's attachments.
import { type BrowserContext, expect, type Page, test } from '@playwright/test';
import { openApp, startWorld, type World } from '../../shared/harness.js';
import { GRANTS } from '../test/grants.js';

let w: World;

test.beforeAll(async () => {
  w = await startWorld({
    users: ['alice'],
    grants: GRANTS,
    content: true,
    recovery: ['alice', 'admin'],
  });
});

test.afterAll(async () => {
  await w?.stop();
});

const open: BrowserContext[] = [];
test.afterEach(async () => {
  for (const c of open.splice(0)) await c.close();
});

interface AppHandle {
  app: {
    view(): { cards: { id: string; title: string }[] }[];
    error(): string;
  };
}

/** `fetch` from a page of the content origin: status, the reason header, the body. */
function fetchIn(page: Page, path: string) {
  return page.evaluate(async (p) => {
    const r = await fetch(p, { cache: 'no-store' });
    return { status: r.status, reason: r.headers.get('zen-reason'), body: await r.text() };
  }, path);
}

test("a member's viewer: the code once, an admin approves, the worker serves the board", async ({
  browser,
}) => {
  const ca = await browser.newContext();
  open.push(ca);
  const pa = await ca.newPage();
  await openApp(pa, w, 'kanban', 'alice', { query: 'board=e2e-view' });

  // A card with an attachment.
  await pa.fill('#new-title', 'Photos');
  await pa.click('#new-add');
  await pa.locator('.card', { hasText: 'Photos' }).click();
  await pa.setInputFiles('#attach-input', {
    name: 'note.txt',
    mimeType: 'text/plain',
    buffer: Buffer.from('seen through the viewer'),
  });
  await expect(pa.locator('#attachments .attachment')).toHaveText(['note.txt (23 B)']);
  const cardId = await pa.evaluate(
    () =>
      (window as unknown as AppHandle).app
        .view()
        .flatMap((c) => c.cards)
        .find((c) => c.title === 'Photos')!.id,
  );

  // A mistyped code: an error, no popup, nothing kept.
  const code = w.recoveryCode('alice');
  const last = code.at(-1) === '0' ? '1' : '0';
  await pa.fill('#recovery-code', code.slice(0, -1) + last);
  await pa.click('#enable-viewing');
  await expect(pa.locator('#viewing-status')).toContainText(/code/i);
  await expect(pa.locator('#recovery-code')).toBeVisible();
  expect(ca.pages()).toHaveLength(1);

  // The code: the identity is restored and kept, and the popup offers the board.
  await pa.fill('#recovery-code', code);
  const popupP = ca.waitForEvent('page');
  await pa.click('#enable-viewing');
  const popup = await popupP;
  await expect(popup.locator('#origin')).toHaveText(w.origin);
  await popup.locator('#confirm').click();
  await expect(pa.locator('#viewing-status')).toContainText('waits for an admin');

  // Kept in the vault: after a reload, no code is asked for.
  await openApp(pa, w, 'kanban', 'alice', { query: 'board=e2e-view', log: false });
  await expect(pa.locator('#enable-viewing')).toBeVisible();
  await expect(pa.locator('#recovery-code')).toHaveCount(0);

  // Until an admin approves, the worker is locked.
  const view = await ca.newPage();
  await view.goto(`${w.content}/board/`);
  await view.waitForFunction(() => !!navigator.serviceWorker.controller);
  const path = `/board/${cardId}/note.txt`;
  expect(await fetchIn(view, path)).toMatchObject({ status: 503, reason: 'locked' });

  // The admin, in a browser of their own: the code once, then Approve.
  const cz = await browser.newContext();
  open.push(cz);
  const pz = await cz.newPage();
  await openApp(pz, w, 'kanban', 'admin', { query: 'board=e2e-view' });
  await expect(pz.locator('#pending-viewers li')).toHaveCount(1);
  await expect(pz.locator('#pending-viewers li')).toContainText('alice');
  await pz.fill('#recovery-code', w.recoveryCode('admin'));
  await pz.locator('#pending-viewers .approve').click();
  await expect(pz.locator('#viewing-status')).toContainText('approved');
  await expect(pz.locator('#pending-viewers li')).toHaveCount(0);

  // Alice's worker signs in and serves the attachment.
  await expect.poll(async () => (await fetchIn(view, path)).status, { timeout: 30_000 }).toBe(200);
  expect((await fetchIn(view, path)).body).toBe('seen through the viewer');

  for (const p of [pa, pz]) {
    expect(await p.evaluate(() => (window as unknown as AppHandle).app.error())).toBe('');
  }
});
