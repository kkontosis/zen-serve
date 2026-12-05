// The local server's fs sessions (spec/git.md §8.1): one signed-in session
// per fs, opened on first use and shared by every connection to it, closed
// after 10 minutes unused. A use that fails on a session reopens it once.
import { type Opened, openVault, signIn, type Vault } from './signin.js';
import { GitError } from './url.js';

interface Entry {
  open: Promise<Opened>;
  users: number;
  last: number;
}

export class Sessions {
  private readonly map = new Map<number, Entry>();
  private readonly timer: NodeJS.Timeout;
  private closed = false;

  constructor(
    readonly server: string,
    readonly vault: Vault = openVault(),
    readonly idleMs = 600_000,
  ) {
    this.timer = setInterval(() => this.sweep(), Math.min(60_000, idleMs)).unref();
  }

  /** Open sessions (for tests and logs). */
  get size(): number {
    return this.map.size;
  }

  /**
   * Run `f` with fs `fs`'s session. A failure that isn't a `GitError` (a
   * dropped connection, an expired session) closes the session, and `f`
   * runs once more on a new one.
   */
  async use<T>(fs: number, f: (z: Opened) => Promise<T>): Promise<T> {
    for (let attempt = 0; ; attempt++) {
      const e = this.get(fs);
      e.users++;
      try {
        return await f(await e.open);
      } catch (err) {
        if (err instanceof GitError || attempt > 0 || this.closed) throw err;
        this.drop(fs, e);
      } finally {
        e.users--;
        e.last = Date.now();
      }
    }
  }

  private get(fs: number): Entry {
    if (this.closed) throw new GitError('the server is stopping');
    let e = this.map.get(fs);
    if (!e) {
      const open = signIn(this.server, fs, this.vault);
      e = { open, users: 0, last: Date.now() };
      const mine = e;
      // A failed sign-in isn't kept: the next use tries again.
      open.catch(() => {
        if (this.map.get(fs) === mine) this.map.delete(fs);
      });
      this.map.set(fs, e);
    }
    return e;
  }

  private drop(fs: number, e: Entry): void {
    if (this.map.get(fs) === e) this.map.delete(fs);
    void e.open.then(
      (z) => z.close(),
      () => {},
    );
  }

  private sweep(): void {
    const now = Date.now();
    for (const [fs, e] of this.map) {
      if (e.users === 0 && now - e.last >= this.idleMs) this.drop(fs, e);
    }
  }

  async close(): Promise<void> {
    this.closed = true;
    clearInterval(this.timer);
    const all = [...this.map.values()];
    this.map.clear();
    await Promise.all(all.map((e) => e.open.then((z) => z.close()).catch(() => {})));
  }
}
