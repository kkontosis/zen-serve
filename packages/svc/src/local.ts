// `listen()`: a layer served on a TCP listener of the application's own,
// with no relay (svc.md §7.3). Each accepted socket is one connection,
// whose steps run as `serve()`'s do (prepare, open, the handler, finish),
// on the bytes the socket delivered. The engine's state stays in memory:
// nothing is sealed, stored or taken over, and a step never runs twice.
// For a server on the user's own machine (git.md §8.1), bound to loopback.
import { randomBytes } from 'node:crypto';
import { createServer, type Socket } from 'node:net';
import type { SvcInfo, SvcPeer } from '@zen/wasm';
import { SVC_ABORT, SVC_CLOSE, SVC_FIN } from './flags.js';
import type { Engine, Finished, Layer, LayerConn } from './layer.js';

/** Options of `listen()`. */
export interface ListenOptions<S> {
  /** `raw()`, `tls(…)`, `starttls(…)` or `ssh(…)`. */
  layer: Layer<S>;
  /** Called at each step, as `serve()`'s handler (without a transaction). */
  handler: (step: S) => void | Promise<void>;
  /** The address to bind (default `127.0.0.1`). */
  host?: string;
  /** The port (default 0: a free one). */
  port?: number;
  /** Unacked input bytes per connection before the socket is paused (default 16 MiB). */
  window?: number;
  /** Most output bytes of one step, and queued in the socket before the next step waits (default 4 MiB). */
  outWindow?: number;
  /** A connection that hasn't finished its handshake (TLS) by then is closed (default 60 s). */
  handshakeSecs?: number;
  /** A handler's throw, or a layer's error: the connection is closed after it. */
  onError?: (e: unknown, conn: Uint8Array) => void;
  /** A connection ended (either side, or `close()`): what the handler keeps for it can go. */
  onClose?: (conn: Uint8Array) => void;
}

/** A running `listen()`. */
export interface LocalServer {
  /** Where it listens (the port chosen, for port 0). */
  readonly address: { readonly host: string; readonly port: number };
  /** Wake the connections whose handler registered `key` (`wakeOn`). */
  wake(key: string): void;
  /** Open connections. */
  readonly connections: number;
  /** Stop accepting connections; the open ones go on. */
  unlisten(): Promise<void>;
  /** Stop listening and end every connection. */
  close(): Promise<void>;
}

const MIB = 1 << 20;

/** Serve `layer` on a local socket, with `handler` at each step (svc.md §7.3). */
export async function listen<S>(opts: ListenOptions<S>): Promise<LocalServer> {
  const window = opts.window ?? 16 * MIB;
  const outWindow = opts.outWindow ?? 4 * MIB;
  const info = {
    mode: 'tcp',
    window,
    out_window: outWindow,
    resume: false,
    accept_wait_ms: 0,
    handshake_secs: opts.handshakeSecs ?? 60,
    idle_secs: 0,
  } as SvcInfo;
  const engine = await opts.layer.open(info);
  const conns = new Set<LocalConn<S>>();
  const server = createServer({ noDelay: true, allowHalfOpen: true }, (sock) => {
    const c = new LocalConn(sock, engine, opts, info, () => conns.delete(c));
    conns.add(c);
    c.start();
  });
  const host = opts.host ?? '127.0.0.1';
  try {
    await new Promise<void>((ok, fail) => {
      server.once('error', fail);
      server.listen(opts.port ?? 0, host, () => {
        server.off('error', fail);
        ok();
      });
    });
  } catch (e) {
    engine.close();
    throw e;
  }
  const a = server.address();
  const port = typeof a === 'object' && a ? a.port : 0;
  let closing: Promise<void> | undefined;
  let unlistening: Promise<void> | undefined;
  const unlisten = () => {
    unlistening ??= new Promise<void>((r) => server.close(() => r()));
    return unlistening;
  };
  return {
    address: { host, port },
    get connections() {
      return conns.size;
    },
    wake(key: string) {
      for (const c of conns) c.wake(key);
    },
    unlisten,
    close() {
      closing ??= (async () => {
        const done = unlisten();
        for (const c of [...conns]) c.stop();
        await done;
        // A step in progress finishes before the engine goes.
        await Promise.all([...conns].map((c) => c.idle()));
        engine.close();
      })();
      return closing;
    },
  };
}

/** Input not yet acked, as one growing buffer. */
class ByteQueue {
  private buf = new Uint8Array(0);
  private start = 0;
  private end = 0;

  get length(): number {
    return this.end - this.start;
  }

  push(b: Uint8Array): void {
    if (this.end + b.length > this.buf.length) {
      // A new buffer, never a move within this one: a step may still read
      // its view (an SSH step reads on as its handler acks, svc.md §7.2).
      const n = this.length + b.length;
      const size = n <= this.buf.length ? this.buf.length : Math.max(n, this.buf.length * 2);
      const next = new Uint8Array(Math.max(size, 65_536));
      next.set(this.buf.subarray(this.start, this.end));
      this.buf = next;
      this.end -= this.start;
      this.start = 0;
    }
    this.buf.set(b, this.end);
    this.end += b.length;
  }

  view(): Uint8Array {
    return this.buf.subarray(this.start, this.end);
  }

  consume(n: number): void {
    this.start += n;
    if (this.start === this.end) {
      this.start = this.end = 0;
      // Let a large buffer go once it is empty.
      if (this.buf.length > 4 * MIB) this.buf = new Uint8Array(0);
    }
  }
}

class LocalConn<S> {
  readonly id = new Uint8Array(randomBytes(16));
  private readonly peer: SvcPeer;
  private lc: LayerConn<S> | undefined;
  private readonly input = new ByteQueue();
  private eof = false;
  private app: Uint8Array | null = null;
  private keys = new Set<string>();
  private finSent = false;
  private ended = false;
  private busy: Promise<void> | undefined;
  private more = false;
  private woken = false;
  private paused = false;
  private established = false;
  private timer: NodeJS.Timeout | undefined;

  constructor(
    private readonly sock: Socket,
    private readonly engine: Engine<S>,
    private readonly opts: ListenOptions<S>,
    private readonly info: SvcInfo,
    private readonly forget: () => void,
  ) {
    this.peer = { addr: `${sock.remoteAddress ?? ''}:${sock.remotePort ?? 0}` };
  }

  start(): void {
    this.lc = this.engine.conn();
    try {
      this.lc.load(null, true);
    } catch (e) {
      this.fail(e);
      return;
    }
    this.sock.on('data', (b: Buffer) => {
      this.input.push(b);
      if (this.input.length >= this.info.window && !this.paused) {
        this.paused = true;
        this.sock.pause();
      }
      this.kick();
    });
    this.sock.on('end', () => {
      this.eof = true;
      this.kick();
    });
    this.sock.on('error', () => {});
    this.sock.on('close', () => this.stop());
    this.sock.on('end', () => {
      // The peer's FIN after ours: nothing more to do.
      if (this.finSent) this.stop(true);
    });
    this.timer = setTimeout(() => {
      if (!this.established) this.stop();
    }, this.info.handshake_secs * 1000);
    this.timer.unref();
    // The server may speak first (SSH's version line).
    this.woken = true;
    this.kick();
  }

  wake(key: string): void {
    if (this.ended || !this.keys.has(key)) return;
    this.woken = true;
    this.kick();
  }

  /** Resolves when no step is running. */
  async idle(): Promise<void> {
    while (this.busy) await this.busy;
  }

  /** End the connection: at once, or (`flush`) after the output queued. */
  stop(flush = false): void {
    if (this.ended) return;
    this.ended = true;
    clearTimeout(this.timer);
    this.forget();
    try {
      this.opts.onClose?.(this.id);
    } catch (e) {
      this.opts.onError?.(e, this.id);
    }
    if (flush) {
      this.sock.end();
      setTimeout(() => this.sock.destroy(), 10_000).unref();
    } else {
      this.sock.destroy();
    }
    // The layer is freed once a running step is over.
    void this.idle().then(() => {
      this.lc?.free();
      this.lc = undefined;
    });
  }

  private fail(e: unknown): void {
    this.opts.onError?.(e, this.id);
    this.stop();
  }

  private kick(): void {
    if (this.ended) return;
    if (this.busy) {
      this.more = true;
      return;
    }
    this.busy = this.run()
      .catch((e) => this.fail(e))
      .finally(() => {
        this.busy = undefined;
      });
  }

  private async drained(): Promise<void> {
    while (!this.ended && this.sock.writableLength > this.info.out_window) {
      await new Promise<void>((r) => {
        const done = () => {
          this.sock.off('drain', done);
          this.sock.off('close', done);
          r();
        };
        this.sock.once('drain', done);
        this.sock.once('close', done);
      });
    }
  }

  private async run(): Promise<void> {
    for (let again = true; again && !this.ended; ) {
      this.more = false;
      await this.drained();
      const lc = this.lc;
      if (this.ended || !lc) return;
      const wake = this.woken;
      this.woken = false;
      const p = lc.prepare(this.input.view(), this.eof, this.finSent, wake);
      if (p.established) this.established = true;
      if (p.error) this.opts.onError?.(p.error, this.id);
      const live = lc.open(p, {
        conn: this.id,
        peer: this.peer,
        state: this.app,
        finSent: this.finSent,
        outWindow: this.info.out_window,
      });
      let f: Finished;
      try {
        if (p.call) await this.opts.handler(live.view);
        f = live.finish();
        this.app = live.app();
      } finally {
        live.dispose();
      }
      if (this.ended) return;
      lc.committed(p, f, live);
      this.input.consume(f.inAck);
      if (this.paused && this.input.length < this.info.window) {
        this.paused = false;
        this.sock.resume();
      }
      if (f.wakeOn) this.keys = new Set(f.wakeOn);
      if (f.bytes.length) this.sock.write(f.bytes);
      if (f.endFlag === SVC_ABORT) {
        this.sock.resetAndDestroy();
        this.stop();
        return;
      }
      if (f.endFlag === SVC_CLOSE) {
        this.stop(true);
        return;
      }
      if (f.endFlag === SVC_FIN && !this.finSent) {
        this.finSent = true;
        this.sock.end();
      }
      if (this.finSent && this.eof && this.input.length === 0) {
        this.stop(true);
        return;
      }
      again = f.again || this.more || this.woken;
    }
  }
}
