// A filesystem: its header (keyslots, epoch chain) and unlocking it
// (spec/formats.md §6, §12; api.md §4.4).
import type { DeviceSecret, FsHeader, FsKeys, FsPolicy } from '@zen/wasm';
import type { AclVersion } from './acl.js';
import { equal, utf8 } from './bytes.js';
import { isCode, ZenError } from './errors.js';
import { Integrity, IntegrityError, type IntegrityOptions } from './integrity.js';
import { Kv, type Transaction, type TxnOptions, transaction } from './kv.js';
import type { SealedStore } from './local/sealed.js';
import { type RetentionRule, setRetention, Topic } from './log.js';
import type { Argon2, Session } from './session.js';
import { Service } from './svc.js';
import { Tree, type TreeOptions } from './tree.js';
import { zw } from './wasm.js';

/** Keyslot types (formats.md §6). */
export const SlotType = {
  passphrase: 1,
  recovery: 2,
  device: 3,
  passkeyPrf: 4,
  opaqueExport: 5,
} as const;

/** How to open a keyslot. Without one, `unlock` uses what the sign-in gave. */
export type Unlock =
  | { passphrase: string }
  | { recoveryKey: Uint8Array }
  | { device: DeviceSecret }
  /** A passkey's PRF output; `credentialId` (store id) picks the slot, else every type-4 slot is tried. */
  | { prfOutput: Uint8Array; credentialId?: Uint8Array }
  /** An OPAQUE export key; `credentialId` picks the slot, else every type-5 slot is tried. */
  | { opaqueExportKey: Uint8Array; credentialId?: Uint8Array };

/** The header as stored: decoded, with its version for compare-and-set. */
export interface StoredHeader {
  header: FsHeader;
  version: Uint8Array;
  /** The signed form's chain position and signer (formats.md §12.1), when signed. */
  signed?: { version: bigint; hash: Uint8Array; signer: Uint8Array };
}

/** Where `unlock({local})` keeps the header of fs `id` (zendb.md §9.3). */
const headerStore = (id: number) => `fs/${id}`;
const HEADER_KEY = utf8('header');
const FS_LAYER = 2;

/**
 * The stored copy: `u32 len ‖ header ‖ u16 n ‖ n × (u32 len ‖ extra) ‖
 * version`, with the device slots' extras (formats.md §12.2).
 */
function packHeader(header: Uint8Array, version: Uint8Array, extras: Uint8Array[]): Uint8Array {
  const n = 6 + header.length + extras.reduce((a, e) => a + 4 + e.length, 0) + version.length;
  const out = new Uint8Array(n);
  const v = new DataView(out.buffer);
  v.setUint32(0, header.length);
  out.set(header, 4);
  let at = 4 + header.length;
  v.setUint16(at, extras.length);
  at += 2;
  for (const e of extras) {
    v.setUint32(at, e.length);
    out.set(e, at + 4);
    at += 4 + e.length;
  }
  out.set(version, at);
  return out;
}

function unpackHeader(
  b: Uint8Array,
): { header: Uint8Array; version: Uint8Array; extras: Uint8Array[] } | undefined {
  const v = new DataView(b.buffer, b.byteOffset, b.byteLength);
  if (b.length < 6) return undefined;
  const n = v.getUint32(0);
  if (6 + n > b.length) return undefined;
  let at = 4 + n;
  const count = v.getUint16(at);
  at += 2;
  const extras: Uint8Array[] = [];
  for (let i = 0; i < count; i++) {
    if (at + 4 > b.length) return undefined;
    const len = v.getUint32(at);
    if (at + 4 + len > b.length) return undefined;
    extras.push(b.subarray(at + 4, at + 4 + len));
    at += 4 + len;
  }
  return { header: b.subarray(4, 4 + n), version: b.subarray(at), extras };
}

/** Options of `unlock` and `header`. */
export interface HeaderOptions {
  /**
   * Keep the header on this local store, and fall back to it when the
   * server can't be reached, so the fs unlocks offline. It can't have the
   * fs layer, which needs the keys being unlocked.
   */
  local?: SealedStore;
  /**
   * A device fingerprint: also fetch the extras of its device slots
   * (formats.md §12.2), which a device slot needs to open.
   */
  device?: Uint8Array;
}

/** A filesystem, before unlocking. */
export class Fs {
  private attached: Promise<Integrity> | undefined;
  /** @internal The attached integrity, once `integrity` resolved. */
  integrityRef: Integrity | undefined;
  /** @internal The fs unlocked last (bound to the integrity). */
  unlockedRef: UnlockedFs | undefined;

  constructor(
    readonly session: Session,
    readonly id: number,
  ) {}

  /**
   * Attach integrity (formats.md §14; docs/CLIENT.md "Integrity"): pins,
   * checkpoints of `opts.device`, and the checks of what the server serves.
   * One per `Fs` object; later calls return the first (their options are
   * ignored). Attach it before unlocking, so the header is checked too.
   */
  integrity(opts: IntegrityOptions = {}): Promise<Integrity> {
    this.attached ??= Integrity.attach(this, opts).then((i) => {
      this.integrityRef = i;
      if (this.unlockedRef) i.bind(this.unlockedRef);
      return i;
    });
    return this.attached;
  }

  /**
   * The stored header, or undefined if the fs has none yet. With `local`,
   * the header is kept there, and read from there when the server can't be
   * reached.
   */
  async header(opts: HeaderOptions = {}): Promise<StoredHeader | undefined> {
    const local = opts.local;
    if (local && local.layers & FS_LAYER) {
      throw new TypeError(
        'the header store cannot have the fs layer: it needs the keys it unlocks',
      );
    }
    let r: { header?: Uint8Array; version?: Uint8Array; extras?: Uint8Array[] };
    try {
      r = await this.session.call('/v1/fs/header/get', zw.encodeHeaderGet, zw.decodeHeader, {
        fs: this.id,
        ...(opts.device ? { device: opts.device } : {}),
      });
    } catch (e) {
      if (!local || !isCode(e, 'network')) throw e;
      // Offline: the copy kept at the last unlock.
      const kept = await local.get(headerStore(this.id), HEADER_KEY);
      const u = kept && unpackHeader(kept);
      if (!u) throw e;
      return this.decodeHeader(u.header, u.version, u.extras, true);
    }
    if (!r.header || !r.version) {
      // No header at all after a pinned signed one: withheld.
      await this.integrityRef?.checkHeader(undefined);
      return undefined;
    }
    const extras = r.extras ?? [];
    const stored = await this.decodeHeader(r.header, r.version, extras);
    if (local) await this.keepHeader(local, r.header, r.version, extras);
    return stored;
  }

  /**
   * Decode a stored header. The signed form's signature must verify with an
   * admin of the verified ACL (formats.md §12.1); with integrity attached,
   * its chain position is checked against the pin.
   */
  private async decodeHeader(
    bytes: Uint8Array,
    version: Uint8Array,
    extras: Uint8Array[],
    offline = false,
  ): Promise<StoredHeader> {
    let inner = bytes;
    let signed: StoredHeader['signed'];
    if (zw.isSignedHeader(bytes)) {
      const info = zw.decodeSignedHeader(bytes);
      const adminIn = (acl: AclVersion | undefined) =>
        acl?.doc.admins.some((a) => equal(a, info.signer))
          ? acl.doc.members.find((m) => equal(zw.fingerprint(m.identity), info.signer))
          : undefined;
      // The verified ACL; refreshed when it doesn't name the signer (offline: as pinned).
      let admin = adminIn(this.session.acl.pinned());
      if (!admin && !offline) admin = adminIn(await this.session.acl.head());
      let ok = admin !== undefined && info.fs === this.id;
      if (ok) {
        try {
          zw.verifySignedHeader(bytes, admin!.identity);
        } catch {
          ok = false;
        }
      }
      if (!ok) {
        const alarm = {
          kind: 'invalid' as const,
          object: 'header' as const,
          detail: `header version ${info.version} isn't signed by an admin`,
        };
        throw this.integrityRef ? this.integrityRef.raise(alarm) : new IntegrityError(alarm);
      }
      inner = info.header;
      signed = { version: info.version, hash: info.hash, signer: info.signer };
    }
    await this.integrityRef?.checkHeader(signed && { version: signed.version, hash: signed.hash });
    const header = zw.FsHeader.decode(inner);
    if (header.fsId !== this.id) {
      header.free();
      throw new ZenError(0, 'format', `header of fs ${header.fsId} served for fs ${this.id}`);
    }
    // An extra no slot names is ignored; a tampered one fails its slot's open.
    if (extras.length) header.attachExtras(extras);
    return { header, version: version.slice(), ...(signed ? { signed } : {}) };
  }

  /** @internal Keep a copy of the header, with its extras, for offline unlocks. */
  async keepHeader(
    local: SealedStore,
    header: Uint8Array,
    version: Uint8Array,
    extras: Uint8Array[],
  ): Promise<void> {
    await local.put(headerStore(this.id), HEADER_KEY, packHeader(header, version, extras));
  }

  /** Delete the header `unlock({local})` kept (at sign-out). */
  async forget(local: SealedStore): Promise<void> {
    await local.clear(headerStore(this.id));
  }

  /**
   * Write the header (admins): `expect` is the version read, absent for a new
   * header. With `sign`, the signed form (formats.md §12.1) as the successor
   * of `sign.after` (absent: version 1), signed by the session's identity
   * (`useIdentity`).
   */
  async putHeader(
    header: FsHeader,
    expect?: Uint8Array,
    sign?: { after?: { version: bigint; hash: Uint8Array } },
  ): Promise<Uint8Array> {
    return (await this.writeHeader(header, expect, sign)).version;
  }

  /** @internal `putHeader`, with the bytes written and the signed position. */
  async writeHeader(
    header: FsHeader,
    expect?: Uint8Array,
    sign?: { after?: { version: bigint; hash: Uint8Array } },
  ): Promise<{ version: Uint8Array; bytes: Uint8Array; signed?: StoredHeader['signed'] }> {
    let bytes = header.encode();
    let next: { version: bigint; hash: Uint8Array } | undefined;
    if (sign) {
      const id = this.session.identity;
      if (!id) {
        throw new ZenError(0, 'signer_needed', 'a signed header needs session.useIdentity(admin)');
      }
      const v = (sign.after?.version ?? 0n) + 1n;
      bytes = id.signHeader(this.id, v, sign.after?.hash ?? new Uint8Array(32), bytes);
      next = { version: v, hash: zw.decodeSignedHeader(bytes).hash };
    }
    const r = await this.session.call(
      '/v1/fs/header/put',
      zw.encodeHeaderPut,
      zw.decodeHeaderVersion,
      {
        fs: this.id,
        header: bytes,
        ...(expect ? { expect } : {}),
        // The full device slots' extras; the server keeps those it holds.
        extras: header.extras(),
      },
    );
    if (!next) return { version: r.version, bytes };
    await this.integrityRef?.checkHeader(next);
    const signer = this.session.identity!.fingerprint;
    return { version: r.version, bytes, signed: { ...next, signer } };
  }

  /**
   * Create the fs's keys and header (admins), with the slots `slots` makes
   * for the new keys. Fails with 409 `version_mismatch` if a header exists.
   * With `signed`, the header is signed from version 1 (formats.md §12.1),
   * by the session's identity (`useIdentity`).
   */
  async init(
    slots: (keys: FsKeys) => Uint8Array[] | Promise<Uint8Array[]>,
    opts: { signed?: boolean } = {},
  ): Promise<UnlockedFs> {
    if (opts.signed && !this.session.identity) {
      throw new ZenError(0, 'signer_needed', 'a signed header needs session.useIdentity(admin)');
    }
    const keys = zw.FsKeys.generate(this.id);
    const header = zw.FsHeader.create(keys);
    for (const s of await slots(keys)) header.addSlot(s);
    const w = await this.writeHeader(header, undefined, opts.signed ? {} : undefined);
    return new UnlockedFs(this, keys, {
      header,
      version: w.version,
      ...(w.signed ? { signed: w.signed } : {}),
    });
  }

  /**
   * Open a keyslot of the header and return the unlocked fs. With
   * `opts.local`, it works offline from the header kept at the last
   * unlock (zendb.md §9.3).
   */
  async unlock(how?: Unlock, opts: HeaderOptions = {}): Promise<UnlockedFs> {
    // A recovery sign-in's device: its slot's extra comes with the header.
    if (!how && this.session.unlock.device) how = { device: this.session.unlock.device };
    const device = how && 'device' in how ? how.device.fingerprint : undefined;
    const stored = await this.header({ ...opts, ...(device ? { device } : {}) });
    if (!stored) throw new ZenError(404, 'not_found', `fs ${this.id} has no header`);
    let keys: FsKeys | undefined;
    try {
      keys = openHeader(stored.header, how ?? this.fromSession());
    } catch (e) {
      stored.header.free();
      throw e;
    }
    if (!keys) {
      stored.header.free();
      throw new ZenError(0, 'decrypt', 'no keyslot opens with this secret');
    }
    if (keys.fsId !== this.id) throw new ZenError(0, 'format', 'a keyslot of another fs');
    const u = new UnlockedFs(this, keys, stored);
    u.local = opts.local;
    u.device = device;
    return u;
  }

  private fromSession(): Unlock {
    const u = this.session.unlock;
    if (u.opaqueExportKey) {
      return { opaqueExportKey: u.opaqueExportKey, credentialId: this.session.deviceFp! };
    }
    if (u.prf) return { prfOutput: u.prf.output, credentialId: u.prf.credentialId };
    throw new ZenError(0, 'param', 'the sign-in gave nothing to unlock with');
  }
}

function slotsOf(h: FsHeader, type: number): Uint8Array[] {
  return h.slots().filter((s) => zw.slotInfo(s).slotType === type);
}

function tryEach(slots: Uint8Array[], open: (s: Uint8Array) => FsKeys): FsKeys | undefined {
  for (const s of slots) {
    try {
      return open(s);
    } catch {
      // the next slot
    }
  }
  return undefined;
}

/** Open the first slot of `h` that `how` opens. */
export function openHeader(h: FsHeader, how: Unlock): FsKeys | undefined {
  if ('passphrase' in how) {
    const pw = utf8(how.passphrase);
    return tryEach(slotsOf(h, SlotType.passphrase), (s) => zw.openPassphraseSlot(s, pw));
  }
  if ('recoveryKey' in how) {
    return tryEach(slotsOf(h, SlotType.recovery), (s) => zw.openRecoverySlot(s, how.recoveryKey));
  }
  if ('device' in how) {
    const fp = how.device.fingerprint;
    const mine = slotsOf(h, SlotType.device).filter((s) => equal(zw.deviceSlotRecipient(s), fp));
    const full = mine.filter((s) => zw.deviceSlotHasExtra(s));
    if (mine.length && !full.length) {
      // The server keeps each slot's FrodoKEM ciphertext beside the header
      // (formats.md §12.2): it withheld or altered this device's.
      throw new ZenError(
        0,
        'no_extra',
        "no keyslot extra of this device came with the header (withheld or altered): its slot can't open",
      );
    }
    return tryEach(full, (s) => zw.openDeviceSlot(s, how.device));
  }
  if ('prfOutput' in how) {
    const id = how.credentialId;
    const slots = slotsOf(h, SlotType.passkeyPrf).filter(
      (s) => !id || equal(zw.prfSlotParams(s).credentialId, id),
    );
    return tryEach(slots, (s) => zw.openPrfSlot(s, how.prfOutput));
  }
  const id = how.credentialId;
  const slots = slotsOf(h, SlotType.opaqueExport).filter(
    (s) => !id || equal(zw.opaqueSlotCredential(s), id),
  );
  return tryEach(slots, (s) => zw.openOpaqueSlot(s, how.opaqueExportKey));
}

/** PRF salts of a header's type-4 slots for `signInPasskey`, by credential store id (hex). */
export function prfSlotSalts(h: FsHeader): { credentialId: Uint8Array; prfSalt: Uint8Array }[] {
  return slotsOf(h, SlotType.passkeyPrf).map((s) => zw.prfSlotParams(s));
}

/**
 * An unlocked filesystem: its keys at the epoch the slot wrapped, and the
 * header for older epochs. Free it (`close`) to zeroize the keys.
 */
export class UnlockedFs {
  private readonly epochs = new Map<number, FsKeys>();
  private shut = false;
  private readonly epoch: number;
  /** @internal Where `unlock` keeps the header, refreshed when it changes. */
  local: SealedStore | undefined;
  /** @internal The device that unlocked it, whose slots' extras are fetched. */
  device: Uint8Array | undefined;
  /** KV access (stored keys are PRF tokens of path elements). */
  readonly kv: Kv;

  constructor(
    readonly fs: Fs,
    private readonly slotKeys: FsKeys,
    private stored: StoredHeader,
  ) {
    this.epoch = slotKeys.epoch;
    this.epochs.set(this.epoch, slotKeys);
    this.kv = new Kv(this);
    fs.unlockedRef = this;
    fs.integrityRef?.bind(this);
  }

  /** The attached integrity (`fs.integrity`), if any. */
  get integrity(): Integrity | undefined {
    return this.fs.integrityRef;
  }

  /** Whether the stored header (as last read or written here) is signed. */
  get signed(): boolean {
    return this.stored.signed !== undefined;
  }

  /** The keys the slot opened. After `close` it throws `closed`. */
  get keys(): FsKeys {
    if (this.shut) throw new ZenError(0, 'closed', 'the fs is closed');
    return this.slotKeys;
  }

  /** Whether `close` was called. */
  get closed(): boolean {
    return this.shut;
  }

  get id(): number {
    return this.fs.id;
  }

  get session(): Session {
    return this.fs.session;
  }

  /** The header this fs was unlocked with (or last written). */
  get header(): FsHeader {
    return this.stored.header;
  }

  /**
   * Whether new data may be sealed: the slot wrapped the header's current
   * epoch. A stale slot (an older epoch) only reads (formats.md §12).
   */
  get writable(): boolean {
    return this.epoch === this.stored.header.currentEpoch;
  }

  /**
   * The fs policy (formats.md §12, fs.md §4.2), from the header this fs was
   * unlocked with (so offline too, from the kept one).
   */
  get policy(): FsPolicy {
    return this.stored.header.policy;
  }

  /** Change the fs policy (admins). It applies to each file's next write. */
  async setPolicy(p: Partial<FsPolicy>): Promise<void> {
    await this.editHeader((h) => {
      const cur = h.policy;
      const next = { ...cur, ...p };
      if (
        next.fileKeys === cur.fileKeys &&
        next.rekeyAfterRotate === cur.rekeyAfterRotate &&
        (next.chunking ?? 'cdc') === (cur.chunking ?? 'cdc')
      ) {
        return false;
      }
      h.setPolicy(next);
      return true;
    });
  }

  /** The keys to seal new data with. Throws for a stale slot. */
  sealKeys(): FsKeys {
    const keys = this.keys;
    if (!this.writable) {
      throw new ZenError(
        0,
        'stale_slot',
        `keyslot wraps epoch ${this.epoch}; the fs is at ${this.stored.header.currentEpoch}`,
      );
    }
    return keys;
  }

  /** The keys of `epoch` (walking the chain back). Newer epochs need a new unlock. */
  keysAt(epoch: number): FsKeys {
    if (this.shut) throw new ZenError(0, 'closed', 'the fs is closed');
    const k = this.epochs.get(epoch);
    if (k) return k;
    if (epoch > this.keys.epoch) {
      throw new ZenError(
        0,
        'epoch_ahead',
        `data of epoch ${epoch}; these keys reach ${this.keys.epoch}: unlock again`,
      );
    }
    const older = this.stored.header.keysAt(this.keys, epoch);
    this.epochs.set(epoch, older);
    return older;
  }

  /** The keys that open a sealed object (by its header's epoch). */
  keysFor(sealed: Uint8Array): FsKeys {
    return this.keysAt(zw.peekSealed(sealed).epoch);
  }

  /** Zeroize every key. Later uses of them throw `closed`. */
  close(): void {
    this.shut = true;
    for (const k of this.epochs.values()) k.free();
    this.epochs.clear();
  }

  /** Run a transaction (`kv.ts`). */
  transaction<T>(fn: (tx: Transaction) => Promise<T>, opts?: TxnOptions): Promise<T> {
    return transaction(this, fn, opts);
  }

  /** A topic by path (`log.ts`). */
  topic(...path: (string | Uint8Array)[]): Topic {
    return new Topic(this, path);
  }

  /**
   * Set the admin's retention rule for the whole fs (admins only,
   * spec/api.md §7.3): it replaces the server's default on every topic
   * without an admin rule of its own, up to the forced caps. Neither limit
   * clears it.
   */
  async setRetention(rule: RetentionRule): Promise<void> {
    await setRetention(this.session, this.id, undefined, rule, true);
  }

  /** A relayed service by its topic path, e.g. `service('svc', 'echo')` (`svc.ts`). */
  service(...path: (string | Uint8Array)[]): Service {
    return new Service(this, this.topic(...path));
  }

  /** A filesystem tree by id (`tree.ts`). */
  tree(id: Uint8Array, opts?: TreeOptions): Tree {
    return new Tree(this, id, opts);
  }

  // ------------------------------------------------------------ keyslot admin

  /**
   * Change the header (admins): `edit` gets the freshly read header and
   * returns whether to write it. Retries on a concurrent change.
   */
  async editHeader(edit: (h: FsHeader) => boolean | Promise<boolean>, attempts = 3): Promise<void> {
    await this.edit(edit, false, attempts);
  }

  /**
   * Sign the header from now on (admins, formats.md §12.1), with the
   * session's identity (`useIdentity`). Later edits sign each successor.
   */
  async signHeader(): Promise<void> {
    await this.edit(() => true, true, 3);
  }

  private async edit(
    edit: (h: FsHeader) => boolean | Promise<boolean>,
    sign: boolean,
    attempts: number,
  ): Promise<void> {
    for (let i = 1; ; i++) {
      // With the unlocking device's extras, so the copy kept offline opens.
      const fresh = await this.fs.header(this.device ? { device: this.device } : {});
      if (!fresh) throw new ZenError(404, 'not_found', 'the header is gone');
      // Once signed, every successor is signed: check for the signer first.
      const signing = sign || fresh.signed !== undefined;
      if (signing && !this.session.identity) {
        fresh.header.free();
        throw new ZenError(0, 'signer_needed', 'the header is signed: session.useIdentity(admin)');
      }
      if (!(await edit(fresh.header))) return;
      try {
        const w = await this.fs.writeHeader(
          fresh.header,
          fresh.version,
          signing ? { ...(fresh.signed ? { after: fresh.signed } : {}) } : undefined,
        );
        this.stored = {
          header: fresh.header,
          version: w.version,
          ...(w.signed ? { signed: w.signed } : {}),
        };
        if (this.local) {
          await this.fs.keepHeader(this.local, w.bytes, w.version, fresh.header.extras());
        }
        return;
      } catch (e) {
        if (!(e instanceof ZenError && e.code === 'version_mismatch') || i >= attempts) throw e;
      }
    }
  }

  /** Add a keyslot (admins). Returns its id. */
  async addSlot(slot: Uint8Array): Promise<Uint8Array> {
    await this.editHeader((h) => {
      h.addSlot(slot);
      return true;
    });
    return zw.slotInfo(slot).slotId;
  }

  /** Add a passphrase slot. Argon2id defaults to the browser recommendation (256 MiB, t=3). */
  addPassphrase(passphrase: string, a: Argon2 = { m_cost_kib: 262144, t_cost: 3, p_cost: 1 }) {
    return this.addSlot(
      zw.createPassphraseSlot(this.sealKeys(), utf8(passphrase), a.m_cost_kib, a.t_cost, a.p_cost),
    );
  }

  /** Add a recovery-key slot; returns the key, to show the user once. */
  async addRecovery(): Promise<Uint8Array> {
    const r = zw.createRecoverySlot(this.sealKeys());
    await this.addSlot(r.slot);
    return r.recoveryKey;
  }

  /**
   * Add a slot for a device (its encoded public key, verified through the
   * ACL). Its FrodoKEM key is `kem`, or fetched from the server, where the
   * device published it at its first sign-in (`no_kem` until then). Either
   * way it must be the one the device's public key names.
   */
  async addDevice(devicePublic: Uint8Array, kem?: Uint8Array): Promise<Uint8Array> {
    kem ??= (await this.session.deviceKems([devicePublic]))[0]!;
    return this.addSlot(zw.createDeviceSlot(this.sealKeys(), devicePublic, kem));
  }

  /** Add a slot for a passkey's PRF output (`session.registerPasskey({prf: true})`). */
  addPasskey(credentialId: Uint8Array, prf: { salt: Uint8Array; output: Uint8Array }) {
    return this.addSlot(zw.createPrfSlot(this.sealKeys(), credentialId, prf.salt, prf.output));
  }

  /** Add a slot for an OPAQUE credential's export key. */
  addOpaque(credentialId: Uint8Array, exportKey: Uint8Array) {
    return this.addSlot(zw.createOpaqueSlot(this.sealKeys(), credentialId, exportKey));
  }

  /** Remove a keyslot by id. */
  async removeSlot(slotId: Uint8Array): Promise<boolean> {
    let removed = false;
    await this.editHeader((h) => {
      removed = h.removeSlot(slotId);
      return removed;
    });
    return removed;
  }

  /**
   * Rotate to a new epoch (revocation, formats.md §12): every old slot is
   * removed and `slots` makes the new ones for the new keys. Returns the fs
   * unlocked at the new epoch. Old data stays readable through the chain.
   * `slots` also gets the old slots, read with the header it replaces.
   */
  async rotate(
    slots: (keys: FsKeys, old: Uint8Array[]) => Uint8Array[] | Promise<Uint8Array[]>,
  ): Promise<UnlockedFs> {
    let next: FsKeys | undefined;
    await this.editHeader(async (h) => {
      next?.free();
      if (this.keys.epoch !== h.currentEpoch) {
        throw new ZenError(0, 'stale_slot', 'rotate from the current epoch');
      }
      next = h.rotate(this.keys);
      const old = h.slots();
      for (const s of old) h.removeSlot(zw.slotInfo(s).slotId);
      for (const s of await slots(next, old)) h.addSlot(s);
      return true;
    });
    return new UnlockedFs(this.fs, next!, this.stored);
  }
}
