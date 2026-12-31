// The share viewer page (spec/sw.md §10): opens a share link from this
// page's fragment. On the content origin the worker serves the files
// (/~share/<slot>/…), so media plays and seeks and downloads stream; on
// the app origin the page reads them itself: a list, text previews and
// downloads. The DOM is built with createElement and textContent only.
import { type OpenedShare, openShare } from '@zen/client';
import { listed, newSlot, type ShareAnswer, type ShareListed, shareFileUrl } from '../src/index.js';
import { registerWorker, say } from './trusted.js';

/** Text previews up to this size. */
const TEXT_MAX = 1 << 20;

type Kind = 'text' | 'image' | 'audio' | 'video' | 'tab' | 'file';

function kindOf(type: string | undefined): Kind {
  const t = (type ?? '').split(';')[0]!.trim().toLowerCase();
  if (t === 'text/html' || t === 'image/svg+xml' || t === 'application/pdf') return 'tab';
  if (t.startsWith('text/') || t === 'application/json' || t === 'application/xml') return 'text';
  if (t.startsWith('image/')) return 'image';
  if (t.startsWith('audio/')) return 'audio';
  if (t.startsWith('video/')) return 'video';
  return 'file';
}

const ENDED = 'This link has ended: it was revoked or has expired, or it is not a valid link.';

function explain(code: string): string {
  switch (code) {
    case 'unauthorized':
    case 'expired':
    case 'key_changed':
      return ENDED;
    case 'forbidden':
      return 'The person who shared this can no longer read it.';
    case 'bad_link':
      return 'This is not a valid share link.';
    case 'network':
    case 'offline':
      return 'The server cannot be reached. Try again later.';
    default:
      return `The link could not be opened (${code}).`;
  }
}

/** The link in this page's fragment, which is then removed from the address bar. */
function takeLink(): string | undefined {
  const frag = location.hash.slice(1);
  if (location.hash) history.replaceState(null, '', location.pathname + location.search);
  return new URLSearchParams(frag).get('zs') ? frag : undefined;
}

/** On the content origin, `/_zen/config.json` is served (sw.md §8). */
async function onContentOrigin(): Promise<boolean> {
  try {
    const r = await fetch('/_zen/config.json', { cache: 'no-store' });
    if (!r.ok) return false;
    const c = (await r.json()) as { app_origins?: unknown } | null;
    return Array.isArray(c?.app_origins);
  } catch {
    return false;
  }
}

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  text?: string,
  cls?: string,
): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  if (text !== undefined) e.textContent = text;
  if (cls) e.className = cls;
  return e;
}

function sizeText(n: number | undefined): string {
  if (n === undefined) return '';
  if (n < 1024) return `${n} B`;
  if (n < 1 << 20) return `${(n / 1024).toFixed(1)} KiB`;
  if (n < 1 << 30) return `${(n / (1 << 20)).toFixed(1)} MiB`;
  return `${(n / (1 << 30)).toFixed(1)} GiB`;
}

/** How each home shows and saves a file. */
interface Backend {
  /** Fill `body` with the file, for the kinds this home shows. */
  show(e: ShareListed, kind: Kind, body: HTMLElement): Promise<void>;
  /** What this home can show. */
  shows(kind: Kind, e: ShareListed): boolean;
  /** The download control. */
  download(e: ShareListed): HTMLElement;
  /** A note under the status line. */
  note?: string;
}

function showIn(view: HTMLElement, e: ShareListed): HTMLElement {
  view.hidden = false;
  say('view-name', e.path);
  const body = document.getElementById('view-body')!;
  body.replaceChildren();
  return body;
}

function render(answer: Extract<ShareAnswer, { ok: true }>, b: Backend): void {
  const until = new Date(Number(answer.expiresUnix) * 1000).toLocaleString();
  say(
    'status',
    `${answer.live ? 'Live link, following the newest versions' : 'Shared files'}, until ${until}.`,
  );
  if (b.note) {
    const n = document.getElementById('note')!;
    n.textContent = b.note;
    n.hidden = false;
  }
  const view = document.getElementById('view')!;
  const sorted = [...answer.entries].sort((x, y) =>
    (x.type === 'dir') !== (y.type === 'dir')
      ? x.type === 'dir'
        ? -1
        : 1
      : x.path < y.path
        ? -1
        : x.path > y.path
          ? 1
          : 0,
  );
  const list = document.getElementById('entries')!;
  list.replaceChildren(
    ...sorted.map((e) => {
      const li = el('li');
      li.dataset.path = e.path;
      if (e.type === 'dir') {
        li.append(el('span', `${e.path}/`, 'name'));
        return li;
      }
      li.append(el('span', e.path, 'name'), ' ', el('span', sizeText(e.size), 'size'), ' ');
      const kind = kindOf(e.contentType);
      if (b.shows(kind, e)) {
        const show = el('button', kind === 'tab' ? 'Open' : 'Show', 'show');
        show.type = 'button';
        show.addEventListener('click', () => {
          b.show(e, kind, showIn(view, e)).catch((x: unknown) => say('status', String(x)));
        });
        li.append(show, ' ');
      }
      li.append(b.download(e));
      return li;
    }),
  );
  const files = sorted.filter((e) => e.type === 'file');
  const only = files[0];
  if (files.length === 1 && only) {
    const kind = kindOf(only.contentType);
    if (kind !== 'tab' && b.shows(kind, only)) {
      b.show(only, kind, showIn(view, only)).catch((x: unknown) => say('status', String(x)));
    }
  }
}

// ---- the content origin: the worker serves the files

async function controller(): Promise<ServiceWorker> {
  const sw = navigator.serviceWorker;
  if (sw.controller) return sw.controller;
  const changed = new Promise<void>((ok) =>
    sw.addEventListener('controllerchange', () => ok(), { once: true }),
  );
  const reg = await registerWorker();
  // Activated before, but this page isn't controlled (a hard reload): ask it to claim.
  if (!sw.controller) {
    reg.active?.postMessage({ type: 'zen-claim' });
    await changed;
  }
  return sw.controller!;
}

function post<T>(to: ServiceWorker, msg: unknown): Promise<T> {
  const ch = new MessageChannel();
  return new Promise((ok) => {
    ch.port1.onmessage = (m) => {
      ch.port1.close();
      ok(m.data as T);
    };
    to.postMessage(msg, [ch.port2]);
  });
}

async function viaWorker(link: string): Promise<void> {
  const slot = newSlot();
  const sw = navigator.serviceWorker;
  // A restarted worker asks for the link again (sw.md §10).
  sw.addEventListener('message', (m) => {
    const d = m.data as { type?: unknown; slot?: unknown } | null;
    if (d?.type !== 'zen-share-ask') return;
    m.ports[0]?.postMessage({ link: d.slot === slot ? link : null });
  });
  sw.startMessages();
  const handoff = async () =>
    post<ShareAnswer>(await controller(), { type: 'zen-share', slot, link });
  const answer = await handoff();
  if (!answer.ok) {
    say('status', explain(answer.code));
    return;
  }
  const url = (e: ShareListed) => shareFileUrl(slot, e.path);
  /** A file's response; once more after the worker lost the slot. */
  const get = async (e: ShareListed): Promise<Response> => {
    let r = await fetch(url(e));
    if (r.status === 404 && r.headers.get('Zen-Reason') === 'share-gone') {
      const again = await handoff();
      if (!again.ok) throw new Error(explain(again.code));
      r = await fetch(url(e));
    }
    if (r.status === 410) throw new Error(ENDED);
    if (!r.ok) throw new Error(`${e.path}: ${r.status} ${r.headers.get('Zen-Reason') ?? ''}`);
    return r;
  };
  render(answer, {
    shows: () => true,
    show: async (e, kind, body) => {
      if (kind === 'text') {
        const r = await get(e);
        body.append(el('pre', (await r.text()).slice(0, TEXT_MAX)));
      } else if (kind === 'image') {
        const img = el('img');
        img.alt = e.path;
        img.src = url(e);
        body.append(img);
      } else if (kind === 'audio' || kind === 'video') {
        const m = el(kind);
        m.controls = true;
        m.preload = 'metadata';
        m.src = url(e);
        body.append(m);
      } else if (kind === 'tab') {
        const a = el('a', `Open ${e.path} in a new tab`);
        a.href = url(e);
        a.target = '_blank';
        a.rel = 'noopener noreferrer';
        body.append(a);
        a.click();
      }
    },
    download: (e) => {
      const a = el('a', 'Download', 'download');
      a.href = `${url(e)}?download=1`;
      return a;
    },
  });
}

// ---- the app origin: the page reads the files itself

async function direct(link: string): Promise<void> {
  let share: OpenedShare;
  try {
    share = await openShare(location.origin, link, {
      wasm: new URL('zen_wasm_bg.wasm', import.meta.url),
    });
  } catch (e) {
    say('status', explain((e as { code?: string }).code ?? String(e)));
    return;
  }
  const answer: Extract<ShareAnswer, { ok: true }> = {
    ok: true,
    live: share.live,
    expiresUnix: share.expiresUnix,
    entries: listed(share),
  };
  const read = async (e: ShareListed): Promise<Uint8Array> => {
    try {
      return await share.read(e.path);
    } catch (x) {
      throw new Error(explain((x as { code?: string }).code ?? String(x)));
    }
  };
  render(answer, {
    note: 'Images and media are shown when the link is opened on the viewer site; here, save them.',
    shows: (kind, e) => kind === 'text' && (e.size === undefined || e.size <= TEXT_MAX),
    show: async (e, _kind, body) => {
      body.append(el('pre', new TextDecoder().decode(await read(e))));
    },
    download: (e) => {
      const b = el('button', 'Download', 'download');
      b.type = 'button';
      b.addEventListener('click', () => {
        read(e)
          .then((data) => {
            const href = URL.createObjectURL(
              new Blob([data as BlobPart], { type: e.contentType ?? 'application/octet-stream' }),
            );
            const a = el('a');
            a.href = href;
            a.download = e.path.split('/').at(-1)!;
            a.click();
            setTimeout(() => URL.revokeObjectURL(href), 60_000);
          })
          .catch((x: unknown) => say('status', String(x)));
      });
      return b;
    },
  });
}

async function main(): Promise<void> {
  const link = takeLink();
  if (!link) {
    say('status', 'This page opens share links: open the link you were given again.');
    return;
  }
  if ((await onContentOrigin()) && 'serviceWorker' in navigator) await viaWorker(link);
  else await direct(link);
}

main().catch((e: unknown) => say('status', `The link could not be opened: ${String(e)}`));
