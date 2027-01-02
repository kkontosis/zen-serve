# zen-db and the in-app broker

zen-db is a client-side database over the encrypted KV (DESIGN-3 §2.5). The in-app broker is a client-side message layer over topics and consumer groups (DESIGN-2 §2, DESIGN-4 §1). Both live in **one class**, `Db`, and both run inside the app's own process.

A `Db` transaction can do all of these together:
* read and write rows
* emit messages
* consume one delivered message
* schedule messages
* change files

It sends them as **one** `/v1/commit`, so everything applies or nothing does (api.md §6). This is the transactional outbox of DESIGN-2 §1, and its inbox as well.

The server is unchanged. Everything here is built from api.md §5–9 and §12. What the server lacks is listed in §18 and in TECH_DEBT.md.

Part A (§2–9) is the database. Part B (§10–13) is the broker. §14–15 cover integrity and leakage for both. §16 sketches the class API; it is **informative**, and every other section is normative. §17 plans the test vectors, which milestone 5 generates with the code. Part D (§19) adds CRDT tables, whose rows the server merges (api.md §13). §20 adds Loro documents, which merge on the client over a topic.

## 1. Conventions

* **Building blocks.** Byte layouts use formats.md conventions: `u32`, `lp`, `‖`, `PRF16` (formats.md §3), `KDF`, and `H(label, x) = BLAKE3.derive_key(label, x)`.
* **CBOR.** "CBOR" means **deterministic CBOR** (RFC 8949 §4.2.1, G3). Records use small integer map keys; rows use text field names. The exact rules, which the JS and Rust encoders share and the vectors check (§17):
  * **Values.** `null`, `false`, `true`, integers from −2^63 to 2^64−1, 64-bit floats, text (valid UTF-8), bytes, arrays and maps. No tags, no `undefined`, no other simple values.
  * **Lengths and arguments** use the shortest form, and lengths are definite.
  * **Numbers.** A number whose value is an integer in −2^53 … 2^53 is encoded as an integer, even if it was a float (so `3.0` is `3`, and `-0.0` is `0`). Any other finite float is encoded in 64 bits (`0xfb`), never shorter. NaN is refused. ±Infinity are 64-bit floats. (JavaScript can't tell `3.0` from `3`, so this is the rule both sides can follow.)
  * **Maps.** Keys are text in rows, message bodies and other app values, and small unsigned integers in records. A map is encoded with its keys sorted by the bytewise order of their encodings. Duplicate keys are refused.
  * **Decoding** accepts only these values and definite lengths, refuses duplicate keys, and returns integers outside −2^53 … 2^53 as big integers (JavaScript `bigint`).
  * **JavaScript mapping.** `Uint8Array` ↔ bytes, `Array` ↔ arrays, plain objects and `Map` → maps (decoded as plain objects for text keys, `Map` otherwise), `number` and `bigint` → numbers as above. An object property whose value is `undefined` is left out.
* **Paths.**
  * KV paths are lists of elements (formats.md §3.1, §3.2), written `("zen", "db", ns, …)`.
  * A text element is its UTF-8 bytes.
  * `u64(x)` as an element is 8 big-endian bytes.
* **Topic paths** are lists of segments (formats.md §3.3).
* **Reserved first elements.** The first KV element `"zen"` and the first topic segment `"zen"` are reserved for this spec and later zen libraries. Apps must not use them for their own data.
* **Storage.** Every stored value is a sealed kind-1 KV value (formats.md §4), so its AAD binds it to its stored key. The only sealed kind this spec adds is kind 7, the values of CRDT rows (§19.2).

---

# Part A: the database

## 2. Names, keys and secrets

### 2.1 Databases

A **database** is `(fs, ns)`, where `ns` is a text name chosen by the app. An fs can hold any number of databases. All of a database's keys sit under the KV path `("zen", "db", ns)`, written `D` below:

| KV path | Value (sealed CBOR) | What |
|---|---|---|
| `D ‖ ("cat", "db")` | DbRecord (§3.1) | format, schema version, integrity level |
| `D ‖ ("cat", "t", table_name)` | TableRecord (§3.2) | one per table: id, primary key, indexes, change topic |
| `D ‖ ("cat", "m", u64(step))` | MigrationRecord (§8) | the migration log |
| `D ‖ ("t", table_id, pk)` | Row (§4) | a row |
| `D ‖ ("o", table_id, pk, u32(i))` | raw bytes | part `i` of a row too large for one value (§4.2) |
| `D ‖ ("u", index_id, value)` | `{1: pk}` | unique-index entry (§5.2) |
| `D ‖ ("f", index_id, value, pk)` | `{1: pk}` | fast-index entry (§5.3) |
| `D ‖ ("r", index_id, u32(shard))` | RootRecord (§5.4) | root of a private index tree |
| `D ‖ ("n", index_id, node_id)` | Node (§5.4) | node of a private index tree; with `index_id = 0¹⁶`, of the state tree (§14.2) |
| `D ‖ ("ns")` | NsRoot (§14.4) | authenticated databases only: the namespace root |
| `D ‖ ("s", index_id)`, `D ‖ ("s", index_id, u32(i))` | SealedHead, raw bytes | a sealed index: its head and parts (§5.7) |
| `D ‖ ("p", index_id)`, `D ‖ ("p", index_id, u32(i))` | OHead, stash slots | an oblivious index: its head and stash (§5.8) |
| `D ‖ ("q", index_id, u32(bucket))` | Z slots | an oblivious index: one ORAM bucket (§5.8) |
| `D ‖ ("m", msg_id, u32(i))` | raw bytes | part `i` of a large message body (§10.3) |

* `table_id` and `index_id` are random 16-byte ids, assigned when the table or index is created. So renaming a table touches only the catalog, and a dropped-and-recreated table never meets its old keys.
* `pk` is the **pk element**, the CBOR encoding of the primary-key value (§4.1).
* `value` is the CBOR encoding of the indexed values (§5.1): an array with one item per indexed field.
* The server sees only PRF tokens of these elements (formats.md §3.2): 16 bytes each, one-way. So every value that needs a name or key back stores it inside (DESIGN-3 §2.2).
* **Key order is random.** A range over `D ‖ ("t", table_id)` returns the rows in **stored-key order**, which is random. Ordered reads need a private index (§5.4).

### 2.2 Secrets

Two secrets are derived per database from the fs naming key NK (formats.md §2):

```
K_db       = KDF("zen/v1/db", NK, u32(fs) ‖ lp(ns))
K_boundary = KDF("zen/v1/db-boundary", K_db, index_id)       (§5.4, per private index)
K_node     = KDF("zen/v1/db-node-id",  K_db, index_id)       (§5.4, per private index)
```

* They come from NK, not from an epoch key. Like key tokens they must stay stable across epoch rotation (G2): a private index can't be rebuilt on every revocation.
* A revoked member who kept NK can still compute them. That is the same exposure as key tokens (§15).

### 2.3 Topic paths used by the class

| Topic path | Use |
|---|---|
| `("zen", "db", ns, "changes", table_name)` | default change topic of a table (§12.7) |
| `("zen", "db", ns, "sched")` | the scheduler's wake and lease topic (§12.4) |
| `("zen", "inbox", instance)` | reply inbox of one app instance (§12.3); `instance` is random, 16 bytes |
| `("zen", "saga", ns, saga_name)` | replies and timeouts of one saga definition (§12.5) |

Apps choose every other topic path.

## 3. Catalog (G6)

The catalog is the set of `("cat", …)` keys. Clients cache it with each record's version. Every transaction that writes a table puts that table's TableRecord into its read set (§7.4). So a schema change and a concurrent write can't both commit on different schemas.

### 3.1 DbRecord

```
DbRecord = { 1: format = 1,
             2: schema: u32,                  // the app's schema version, 0 for a new database
             3: integrity: "basic" | "authenticated",   // §14
             4: created_hlc: u64 }
```

* **Opening a database:** the client reads the DbRecord and compares it with what it knows:
  * an unknown `format` → refuse (G4)
  * a `schema` newer than the app's → refuse with `schema_newer`
  * an older `schema` → migrate (§8)
  * no DbRecord → create one at schema 0, then migrate
* **The integrity level** (§14) is chosen by the app at creation (`integrity: "authenticated"`, default `"basic"`):
  * an `integrity` the client doesn't know → refuse (`format`)
  * the app asks for `"authenticated"` and the stored record says `"basic"` → refuse (`format`): a level never changes
  * the stored record says `"authenticated"` and the app didn't ask → open authenticated: the record is read again, verified (§14.6)
  * no DbRecord while integrity has a floor for the database (§14.7) → a rollback, not a new database
* **Opening offline.** With a local store (§9.3), every open keeps the server's info (`/v1/info`: limits and features), the DbRecord (at the schema it opened with) and the catalog. When the server can't be reached at open, the database opens from them if the format and integrity pass and the kept `schema` **equals** the app's; migrations wait for the next online open, so a due one makes the open fail with `offline`. Nothing kept: the network error stands. The instance reports it opened offline (`db.offline`).

### 3.2 TableRecord and IndexDef

```
TableRecord = { 1: name: text,
                2: id: bytes(16),
                3: pk: [text],                   // primary-key field names, ≥ 1
                4: indexes: [IndexDef],
                5: changes?: ChangeDef,          // §12.7
                6: pad: bool,                    // §4.3
                7: state: "active" | "dropping",
                8?: merge: "txn" | "crdt",       // default "txn"; "crdt": a CRDT table (§19)
                9?: crdt_fields: {text: "lww" | "counter" | "set"} }   // CRDT tables: field types, default "lww"

IndexDef    = { 1: name: text,
                2: id: bytes(16),
                3: fields: [[name: text, type: Type, desc: bool]],
                4: kind: "private" | "fast" | "none" | "sealed" | "oblivious",
                5: unique: bool,
                6: state: "building" | "active" | "dropping",
                7: fanout?: u32,                 // private: target entries per node, default 64
                8: shards?: u32,                 // private: number of trees, default 1 (§5.4.5)
                9: built_to?: bytes,             // building: the stored key the backfill reached (§8.2)
                10: decoys?: u32,                // private: decoy leaves re-salted per write, default 0 (§5.4.6)
                11: max_bytes?: u32,             // sealed: size cap of the index, default 1,048,576 (§5.7)
                12: blocks?: u32 }               // oblivious: ORAM capacity in blocks, a power of two (§5.8)

Type        = "text" | "bytes" | "int" | "float" | "bool"
ChangeDef   = { 1: topic: [bytes], 2: image: "keys" | "full" }
```

* **Mutability.** An index's `fields`, `kind`, `unique`, `fanout`, `shards`, `decoys`, `max_bytes` and `blocks` never change. To change them, build a new index and drop the old one.
* **Index kinds.**
  * `kind: "none"` with `unique: true` is an index used only for uniqueness and equality lookups through its unique entries.
  * `kind: "none"` with `unique: false` is invalid.
  * `kind: "sealed"` and `kind: "oblivious"` with `unique: true` check uniqueness inside the index itself, with no unique entries (§5.7, §5.8).
* **Visibility by state.**
  * Writers maintain every index whose state is `building` or `active`.
  * Queries use only `active` indexes.
* **CRDT tables** (`merge: "crdt"`, §19) are never padded, have no `unique` index (of any kind), and declare change events with `image: "keys"` only (§12.7). `createTable` refuses `pad: true`, and `crdt_fields` on a table that isn't a CRDT table; a pk field has no CRDT type.

## 4. Rows

### 4.1 Encoding

A row is a CBOR map of text field names to values:
* allowed values: `null`, booleans, integers (−2^63 … 2^64−1), floats (64-bit), text, bytes, arrays and maps
* dates: integers of unix milliseconds, by convention

The **primary key** is the value of the pk fields, which must be present and must not be null. With one pk field the key is that field's value; with several it is the array of their values. The **pk element** is the CBOR encoding of the key.

```
Row = { 1: pk,                 // the primary-key value, as above
        2: fields: map,        // every field, the pk fields included
        3?: parts: u32,        // §4.2
        4?: digest: bytes(32), // §4.2
        5?: pad: bytes }       // §4.3
```

`Row` is the plaintext of the sealed value at `D ‖ ("t", table_id, pk)`.

### 4.2 Large rows

A sealed value holds at most `max_value_bytes` − 48 bytes of plaintext (api.md §2, formats.md §4). When the CBOR of `fields` is larger than `max_value_bytes − 1024`:
* `F` = that CBOR is cut into parts of at most `max_value_bytes − 1024` bytes each.
* Each part `i` is stored at `D ‖ ("o", table_id, pk, u32(i))`.
* The Row itself holds `{1: pk, 2: {}, 3: parts, 4: H("zen/v1/db-parts-digest", F)}`.
* Readers fetch all parts at the same read version and check the digest. A mismatch is reported as a corrupt row, never returned.
* Writing or deleting the row writes or deletes all its parts in the same commit. A rewrite with fewer parts deletes the excess ones.

The size of a row is bounded by the commit: `max_commit_bytes` (8 MB by default) minus the rest of the transaction.

### 4.3 Padding

A table with `pad: true` pads every Row with `5: pad` (zero bytes) so its encoded size is the smallest bucket that fits:
* the buckets are 256 B, 1 KiB, 4 KiB, 16 KiB, then the multiples of 16 KiB
* rows with parts are padded as a Row, and their last part with zero bytes to a multiple of 16 KiB (at most the part size)
* a padded Row whose bucket would not fit one value (`max_value_bytes` − 48 bytes of plaintext) is stored with parts, even when its fields alone would fit
* the pad is the longest that keeps the Row within its bucket. Where CBOR's length heads make the bucket size itself unreachable (a pad of 24, 256 or 65,536 bytes needs a longer head), the Row ends one or two bytes short of it

This hides row sizes within a bucket (DESIGN-3 §2.3).

The digest of §4.2 covers `F` without the padding. `F` is one CBOR item, so a reader decodes the first item of the joined parts and requires every byte after it to be zero.

### 4.4 Operations

| Operation | Reads | Writes |
|---|---|---|
| `get(pk)` | the row (and its parts) | – |
| `insert(row)` | the row: it must be absent (`exists` otherwise) | row, parts, index entries (§5.5) |
| `put(row)` | the old row, if any | row, parts, index changes from the old row to the new one |
| `update(pk, fn)` | the row: it must exist (`not_found` otherwise) | as `put` |
| `delete(pk)` | the old row | deletes the row, its parts and its index entries |

* Every write reads the old row first: index maintenance needs the old values, and the read puts the row into the read set.
* A single operation outside an explicit transaction is a transaction of its own (§7).

## 5. Indexes

### 5.1 Indexed values and sort keys

An index has one or more fields. A row's **indexed value** is the array of those fields' values, with `null` for a missing field. A value whose type differs from the declared `Type` is refused at write time (`bad_type`); an `int` field also takes integers in float form with no fraction.

Unique and fast indexes use the indexed value's **CBOR** as a KV element (§2.1), so they compare values only for equality.

Private indexes need order, so they use an order-preserving **sort key**. For each field, its encoding below is concatenated; with `desc: true`, that field's bytes are inverted (each byte XOR 0xFF). Then the sort key of the pk is appended (encoded the same way, ascending, one component per pk field). So entries are unique and ties break by pk.

| Value | Encoding |
|---|---|
| null | `0x01` |
| false / true | `0x10` / `0x11` |
| int (i64 range) | `0x20 ‖ u64(x XOR 2^63)` |
| int above 2^63−1 | `0x21 ‖ u64(x)` |
| float | `0x28 ‖ u64(bits XOR 2^63)` if the sign bit is 0, else `0x28 ‖ u64(NOT bits)`; NaN is refused |
| text | `0x30 ‖ escape(UTF-8) ‖ 0x00` |
| bytes | `0x40 ‖ escape(bytes) ‖ 0x00` |

* `escape` replaces each `0x00` with `0x00 0xFF`, so the encoding is prefix-free and byte order equals value order.
* No encoding starts with `0x00` or `0xFF`, inverted or not. So after a text or bytes field's terminator (`0x00`, or `0xFF` inverted), the next field never starts with the escape's second byte, and a sort key of several fields still orders by its fields in turn. (This is why null is `0x01`: as `0x00`, a descending null after a text field read like an escaped zero, and `"a"` sorted after `"a\0"`.)
* **By declared type.** A field is encoded by its declared `Type`, not by the CBOR form of its value: a `float` field encodes every number (an integer included, §1) as a float, and an `int` field every number as an int. A pk component is encoded by the type of its value (integers as int, other numbers as float).
* Text compares by code point (binary UTF-8 order). There is no collation. An app wanting case-insensitive order stores and indexes a normalized copy of the field.
* A pk field of a type outside this table (an array or a map) can't be used in a table that has a private index.
* A sort key longer than 4,096 bytes is refused (`too_large`), so a node of §5.4 always fits one value.

### 5.2 Unique

* **Entry:** for every row whose indexed value contains no null, `D ‖ ("u", index_id, value) → {1: pk}`.
* **Insert:** reading the entry must find it absent, or holding the same pk. Otherwise the write fails with `unique_violation`.
  * In short mode the read is a read conflict.
  * In long mode it is an `expect` with version null.
* **Change of value:** a write deletes the old entry and writes the new one.
* **Equality lookup:** one `get` of the entry, then one of the row.
* **Leakage:** the server sees one key per row and index, and the token of a value. It can recognize a value that comes back after being freed. It learns nothing else, since values are unique (§15).

### 5.3 Fast

* **Entry:** for every row whose indexed value contains no null, `D ‖ ("f", index_id, value, pk) → {1: pk}`.
* **Equality lookup:** one range read of `D ‖ ("f", index_id, value)`, then the rows.
* **Leakage:** the server learns **how many rows share each value**, and when that count changes (DESIGN-3 §2.5). Fast indexes are opt-in, and the API documents this.

### 5.4 Private: a prolly tree

A private index is a **prolly tree**: a search tree whose node boundaries are chosen by a keyed hash of the entries. The same set of entries always gives the same tree, whatever order the writes came in (history independence).

#### 5.4.1 The canonical tree

The tree for a set of entries is defined level by level, so two clients with the same entries build byte-identical plaintext nodes:

1. **Level 0.** The entries are the sort keys (§5.1) of every row, in byte order. Rows with null indexed values are included.
2. **Boundaries.** Cut a level into nodes, left to right. An entry `e` at level `L` **ends a node** when either:
   * `u32_be(PRF16(K_boundary, u8(L) ‖ lp(key(e)))[0..4]) < 2^32 / fanout`, or
   * with `e`, the node reaches 1,024 entries, or 60,000 bytes of encoded Node (without `salt` and `pad`).
   
   The last entry of a level always ends a node.
3. **Levels above.** Level `L+1` has one entry per node of level `L`: `[first_key, child_id, count]`. Here `first_key` is the key of the node's first entry, and `count` is the number of level-0 entries under it.
4. **Root.** The first level with exactly one node is the root. An empty index has no root.

`key(e)` is the entry itself at level 0, and `first_key` above it.

#### 5.4.2 Nodes and ids

```
Node       = { 1: level: u8,
               2: entries: [bytes] (level 0) | [[first_key: bytes, child: bytes(16), count: u64]] (above),   // child: bytes(32) when authenticated (§14.3)
               3?: salt: bytes(16),     // only with decoys (§5.4.6)
               4?: pad: bytes }         // only with decoys: zero bytes up to the node size bucket
node_id    = PRF16(K_node, CBOR(Node))            // PRF32 in an authenticated database (§14.3)
RootRecord = { 1: root: bytes(16), 2: height: u8, 3: count: u64 }      // height = the root's level + 1; root: bytes(32) when authenticated
```

* A node is stored at `D ‖ ("n", index_id, node_id)`.
* Its id is a keyed hash of its content, so a node never changes once written: a different content is a different node.
* In one tree a given content appears at most once. Every entry occurs once, and a node's content fixes its position.
* The root is at `D ‖ ("r", index_id, u32(shard))`, absent when the shard is empty.

#### 5.4.3 Reading

* A reader reads the RootRecord, then descends to the nodes covering its key range.
* Nodes are immutable, so they are cached by id with no expiry, and the reader needs **no conflict range and no `expect` on nodes**. The RootRecord alone carries the snapshot:
  * in short mode it is a read conflict
  * in long mode it is an `expect`
* Every node reachable from a given root belongs to that root's tree. So a read that uses cached nodes is still a consistent snapshot of the root it started from.
* **A missing node** is fetched at the reader's read version. If it is absent, the root has changed since: the read restarts from a fresh RootRecord. Outside a transaction it restarts at once; inside one, the restart retries the transaction.
* **Cost:** about `height` node reads per lookup, minus the cached upper levels, plus one read per leaf scanned. With the default fanout of 64, 10^6 rows give a height of about 4.

#### 5.4.4 Writing

* A transaction that changes entries computes the new canonical tree from the old one. In practice it re-chunks the touched leaves until a boundary lines up with an old one, then repeats the same at each level up.
* It then, in the same commit:
  * writes every node of the new tree that the old one lacks
  * writes the RootRecord, or deletes it if the shard is now empty
  * deletes every node of the old tree that the new one lacks
* The RootRecord is in the read set, so this commit applies only if the old tree is still current. The deleted nodes are then unreachable from any root.
* **Concurrent readers.** A reader still descending an older root may find a node deleted. It restarts (§5.4.3).
* **Cost per changed entry:** about `height` new nodes, `height` deleted nodes and the root.

#### 5.4.5 Contention and sharding

Every writer of a shard rewrites its RootRecord. So **concurrent writers of one private index conflict**, and all but one retry, even when their entries are far apart. That is the price of a structure that hides values from the server.

* An index with `shards: K > 1` keeps K independent trees and puts each entry into shard `u32_be(PRF16(K_boundary, 0xFF ‖ lp(pk element))[0..4]) mod K`.
  * Writers of different shards don't conflict.
  * A range query reads all K roots and merges the K ordered streams.
* `shards` is fixed when the index is created. Choose it for the expected number of concurrent writers. The default of 1 suits a family-sized app.

#### 5.4.6 Decoy rewrites

A private index with `decoys: k > 0` blurs which leaves a write touches (the locality leak, §15). Every commit that changes the tree also **re-salts** `k` other leaves:

* **Choosing them.** Pick a uniformly random level-0 entry by descending with the `count` fields. Its leaf gets a fresh random `salt`. Its id changes, and so do the ids of its ancestors up to the root, exactly as for a real change.
* **Padding.** With decoys, every Node is padded with `4: pad` to the smallest size bucket that fits (1 KiB, 2 KiB, 4 KiB, then multiples of 4 KiB). Otherwise a changed entry count shows in the ciphertext size and tells a real leaf from a decoy.
* **Every node is salted.** Every node a decoy index writes, by a real change or a decoy, carries a fresh random `salt`. Otherwise a leaf whose entries return to an earlier state would get its earlier id back, and the server would see an old key come back.
* **Value size.** A padded node can reach 64 KiB (a node closes at 60,000 bytes with an entry of up to about 4.1 KB). So decoys need `max_value_bytes` of at least 65,584 (64 KiB plus the sealing overhead); the library refuses them (`bad_value`) on a server with less.
* **Canonical tree.** The tree stays canonical in its entries and boundaries (§5.4.1), but node ids are no longer history-independent. Test vectors use unsalted nodes.
* **Cost:** about `k × height` more node writes and deletes per commit.
* **What it doesn't hide.**
  * Splits and merges still change the node count.
  * Reads still show which leaves a query visits.
  * Over many writes a real hot region still stands out statistically.
  
  Decoys raise the cost of the analysis; they don't remove the leak. For that, use `sealed` or `oblivious`.

### 5.5 Maintenance on write

For each index in state `building` or `active`, a write compares the old row's indexed value with the new one:
* **Unchanged:** nothing.
* **Changed:**
  * unique: delete the old entry, check and write the new one (§5.2)
  * fast: delete the old entry, write the new one
  * private: remove the old sort key and add the new one in that index's tree (§5.4.4)
* **Insert:** add the new entries. **Delete:** remove the old ones.

Several changes to one private index in one transaction are applied to the tree together, at commit time. So a batch costs one rewrite of each touched path, not one per row.

### 5.6 Choosing an index

| Need | Index | Leaks |
|---|---|---|
| lookup by a unique value (email, slot) | `unique: true, kind: "none"` | existence of the value only |
| equality on a frequent value, fast | `kind: "fast"` | how many rows share each value |
| equality, ranges, ordering, paging | `kind: "private"` (default) | tree shape and write locality (§15) |
| the same, with locality blurred | `kind: "private", decoys: k` | as above, statistically weaker |
| the same for a small index, no locality leak | `kind: "sealed"` (§5.7) | the index's size class; every write rewrites it whole |
| the same for a larger index, no access-pattern leak | `kind: "oblivious"` (§5.8) | the capacity and the number of accesses; every access, even a read, rewrites ORAM paths |

### 5.7 Sealed: the whole index in one blob

A `sealed` index stores its entire entry list as one sealed blob, rewritten on every change. The server sees neither order nor locality, only how big the index is.

* **Content.** The entries are the sort keys of §5.1, in order: `Blob = { 1: entries: [bytes] }`. Its CBOR is cut into parts of at most `max_value_bytes − 1024` bytes.
* **Padding.** The number of parts is rounded up to a power of two, and the CBOR is padded with zero bytes to fill them all, so every part is exactly `max_value_bytes − 1024` bytes. The server learns only a size class. A reader decodes the first CBOR item of the joined parts and requires the rest to be zero, as for rows (§4.3).
* **Layout:**

  | KV path | Value |
  |---|---|
  | `D ‖ ("s", index_id)` | `SealedHead = {1: parts: u32, 2: digest: bytes(32), 3: count: u64}`, `digest = H("zen/v1/db-parts-digest", CBOR(Blob))` |
  | `D ‖ ("s", index_id, u32(i))` | part `i` |

* **Writing.** A transaction that changes the index reads the head (into its read set), applies its changes to the entry list and writes every part and the head. A change that would exceed `max_bytes` fails with `too_large`; the app then moves to `oblivious` or `private`.
  * Parts beyond the new number of parts are deleted.
  * An index that becomes empty keeps its head (`count: 0`) and one part, so it looks like any small index.
* **Reading.** A reader reads the head, then all parts, and checks the digest.
  * The head's version validates a cached copy (§7.7), so an unchanged index costs one `get`.
  * Every query reads the whole index, so the server can't tell queries apart.
* **Unique** is checked against the entry list. The head in the read set makes that serializable, and no unique entries (§5.2) are written.
* **Contention.** Every writer conflicts on the head, as with an unsharded private index.
* **Cost:** each write uploads the whole index. With the default `max_bytes` of 1 MiB, that suits up to roughly 10,000–20,000 short entries.

### 5.8 Oblivious: a B+tree inside Path ORAM

An `oblivious` index hides **which entries any access touches**, for reads as well as writes. It is a B+tree whose nodes are stored in a Path ORAM (Stefanov et al., "Path ORAM", CCS 2013). Parent nodes hold their children's positions, as in Wang et al., "Oblivious Data Structures" (CCS 2014), so no separate position map is needed.

#### 5.8.1 Layout

* **Parameters:**
  * block size `B = 2,048` bytes of plaintext
  * bucket size `Z = 4` blocks
  * `blocks` (a power of two, fixed at creation) blocks of capacity
  * a tree of `L = log2(blocks)` levels below its root: `2^L` leaves and `2^(L+1) − 1` buckets
* **Bucket** `b` (heap order, root = 1) is at `D ‖ ("q", index_id, u32(b))`. It holds `Z` slots, each a Block or a dummy, padded to exactly `B` bytes. So every bucket's ciphertext has the same size.

  ```
  Block = { 1: id: bytes(16),        // random, fixed for the node's life
            2: leaf: u32,            // the ORAM leaf the block is mapped to
            3: node: ONode }
  ONode = { 1: level: u8,
            2: entries: [bytes] (level 0) | [[first_key: bytes, child: bytes(16), child_leaf: u32, count: u64]] (above) }
  ```

  A dummy slot is a Block with an all-zero `id`.
* **Head** `D ‖ ("p", index_id)`:

  ```
  OHead = { 1: root: bytes(16), 2: root_leaf: u32, 3: height: u8, 4: count: u64 }
  ```

* **Stash** at `D ‖ ("p", index_id, u32(i))` for `i` in `0..2`: 64 slots in total, 32 per value, padded like buckets. It holds blocks that couldn't be written back yet.
  * The stash is shared by every client, so it is stored, not kept in memory.
  * A stash that would need more than 64 blocks fails the access with `oram_overflow`; the index must then be rebuilt. With `Z = 4` the probability is negligible (about 14 · 0.6^64).
* **Node size.** ONodes are B+tree nodes that fit one block. Leaves split when full. Deletes don't rebalance: a node may become underfull, and an empty leaf is removed from its parent.

#### 5.8.2 An access

One **operation** is a lookup, an insert, a delete, or a page of a range scan. Each one performs exactly `A` path accesses, where `A = height_max + 2` and `height_max = ⌈log_{fanout/2}(blocks)⌉ + 1`.

1. Read the head and the stash.
2. **Descend.** For each node on the way from the root:
   1. read every bucket on the path from the ORAM root to the node's leaf
   2. move the real blocks found into the in-memory stash
   3. take the node out of the stash, assign it a fresh uniformly random leaf, and record that leaf in its parent (or in the head, for the root)
3. **Pad.** If the operation needed fewer than `A` path accesses, read random paths until it has done `A`.
4. **Change.** Change the leaf node: insert or delete the entry, split it if needed.
   * New nodes from splits get random ids and leaves, and enter the stash.
   * A range-scan page reads up to `A − height` consecutive leaves, by re-descending; that is part of the `A` accesses.
5. **Evict.** For each path read, from the leaf bucket up, fill its buckets with the stash blocks that can go deepest (Path ORAM's greedy eviction). Fill the rest with dummies.
6. **Commit** in one commit: the `A` paths' buckets, the head, the stash values, plus the row writes of the same transaction. The head is in the read set.

* **Reads write too.** A lookup also remaps and rewrites paths, so every operation commits, and operations on one index serialize on its head. Concurrent operations conflict and retry, so throughput is about one operation per commit round trip.
* **Many readers.** An app with many readers can route them through one instance, for example the database's owner (§9.2) through request/reply (§12.3).
* **Unique** is checked by the insert's own lookup. No unique entries (§5.2) are written.
* **Cost per operation:** `A · (L + 1)` bucket reads and writes of 8 KiB each, plus the head and the stash. For example, `blocks = 2,048` and `height_max = 4` give 6 · 12 = 72 buckets, about 576 KiB each way.

#### 5.8.3 What it hides and what it doesn't

The server sees the same thing for every operation:
* `A` uniformly random paths read
* the same buckets rewritten
* fixed-size ciphertexts

It doesn't learn which entries, positions or neighbours were involved, or whether the operation was a read or a write. It does learn:
* the capacity (`blocks`) and the number and timing of operations
* the rows a transaction then reads or writes by their pk, which the index can't hide. An oblivious index hides **order and locality**; the row accesses still show **which rows**.

### 5.9 Unchanged rules for the new kinds

* **`sealed` and `oblivious`** follow §5.5 for maintenance and §8.2 for building. A backfill page applies its changes to the blob, or performs its ORAM operations, in the page's transaction.
* **Queries (§6)** use them where §6.1 would use a private index.

## 6. Queries

```
query(table)
  .where(field, op, value)          // op: "=", "<", "<=", ">", ">=", "prefix", "in"
  .orderBy(field, "asc" | "desc")
  .limit(n)
  .after(cursor)                    // paging
  → rows, cursor?
```

### 6.1 Plan

The client picks one access path, in this order:
1. **pk equality:** the row's key.
2. **unique equality:** an index whose fields are all bound by `=`.
3. **fast equality:** same rule as 2.
4. **private range:** a private index whose leading fields are bound by `=` and whose next field carries a range or the `orderBy`.
5. **table scan:** a range over `D ‖ ("t", table_id)`, then a client-side filter. The library logs a warning. In long mode a scan must fit one response (`max_range_items`).

* The other predicates are applied to the fetched rows on the client.
* An `orderBy` that no chosen private index provides is applied on the client. It is refused if the result could exceed the query's `limit` (`needs_index`), because pk order is random.
* There are no joins. The examples (docs/EXAMPLES.md) join in the app.

### 6.2 Paging

A cursor carries the last entry seen (a sort key, or a pk for scans). The next page continues strictly after it. A cursor contains plaintext values, so it stays inside the client; it must never be sent to the server or put in a URL.

### 6.3 Isolation

A query inside a transaction is as serializable as the transaction's reads:
* **private index:** its RootRecord is in the read set, so **any** concurrent write to that index makes the transaction retry, not only writes inside its range. That is coarse but phantom-safe.
* **fast:** the `("f", index_id, value)` range.
* **scan:** the table range.
* **unique and pk lookups:** single keys.

## 7. Transactions

### 7.1 Modes

A zen-db transaction is an M4 `Transaction` (packages/client `kv.ts`, DESIGN-3 §2.4) with zen-db's reads and writes on top:
* **`short` (default):** reads at one read version, with read conflicts. Serializable, phantoms included. It must commit within about 5 s.
* **`long`:** every read becomes an `expect` (a version or absence). Ranges become `expect_ranges` hashes, so each range must fit one response (`max_range_items`, api.md §6). There is no time limit.
* **`auto`:**
  1. Run as `short`.
  2. If the function is still running after `auto_switch_ms` (default 3,000), or the commit returns `too_old`, re-run the whole function as `long`.
  3. If the long run hits a range too large for long mode, fail with `too_large`. Such work must be split, or done in short transactions.

The function may run several times (retries, `auto`), so **it must have no side effects** other than through the transaction. Retries follow api.md §1: `conflict` and `too_old` re-run the function, up to `attempts` (default 8), with jittered backoff.

### 7.2 Manual transactions

`begin({mode, consumes?})` returns a transaction that the app commits or aborts itself. It has no automatic retry: `conflict` reaches the caller. `consumes` binds a delivered message (§11.3).

### 7.3 What a commit carries

| Transaction content | Commit field (api.md §6) |
|---|---|
| row, part, index entry, node and root writes | `writes` |
| reads (short) | `read_version`, `read_conflicts` |
| reads (long) | `expect`, `expect_ranges` |
| table drops (§8.3) | `clear_ranges` |
| emitted, scheduled-wake and change messages | `append` |
| the bound delivery's consume step | `consume` |
| file chunks and file operations (§7.6) | `chunks`, `crdt_ops` |

The commit's random `commit_id` makes it idempotent (api.md §6, step 1). M4's `sendCommit` replays it after a network error or `commit_unknown`.

### 7.4 What every write transaction reads

* the TableRecord of every table it writes, so that schema changes serialize with writes (§3)
* the old row of every row it writes (§4.4)
* the unique entries it checks (§5.2)
* the RootRecord of every private-index shard it changes (§5.4.4)

### 7.5 Limits

The client checks a commit against `/v1/info` limits before sending it, and fails early with `too_large`.

* **Op count.** A row write costs about:
  * 1 (the row), plus its parts
  * 2 per changed unique or fast index
  * `2 × height + 1` per changed private index, shared across the rows of one commit
* **Typical capacity.** With `max_commit_ops` 10,000, a commit holds a few hundred to a few thousand row writes.
* **Bulk loads.** `importRows` splits a bulk load into several commits. Each commit is atomic; the load as a whole is not.

### 7.6 Files in a transaction

A transaction can carry filesystem operations (spec/fs.md) next to its rows. They go into `crdt_ops`, and chunks into `chunks`, in the same commit.

* **Large files.** A file larger than one commit uploads its chunks in earlier commits; they survive `chunk_grace_secs` unreferenced (fs.md §6). The transaction then carries only the `write` operation that references them.
* **Rules from fs.md:**
  * one `write` per node per commit
  * in short mode, CRDT operations conflict like reads (fs.md §7, G11)
  * `stale_op` and `clock_skew` are handled by the rebase of fs.md §3.4, inside the transaction's retry
* **Status in M4:** its tree API sends its own commits (`Tree.send`). Milestone 5 adds a variant that adds operations to a transaction.

### 7.7 Cache coherence (G9)

* **Catalog records and rows** may be cached with their version. A transaction that uses a cached record puts its version into the read set (short: a conflict range on the key; long: an `expect`). A stale cache therefore causes a retry, never a wrong commit.
* **Private-index nodes** never go stale (§5.4.3).
* **Kept across restarts** (§9.3) these caches change nothing: a kept row or catalog record is used by its version as above, so a copy that went stale while the app was closed costs one retry.
* **Offline reads (`read: "cache"`).** By default a read-only transaction that used cached rows checks them at the end, so offline it fails. With the read mode `cache` (the mode of §19.4, per transaction or `get`), a read-only transaction that can't reach the server for that check answers from its cached rows unchecked: the answer may be stale. A row that isn't cached is then `offline`. Writes, and queries on transactional tables (their roots and entries need the server), always need the server.
* **Freshness outside transactions.** A table with a change topic (§12.7) can keep its cache fresh by subscribing to it. Without one, cached rows are fresh only as of when they were read.

## 8. Migrations (G6)

### 8.1 Schema steps

* **The app declares** its schema version `N` and, for each step `k` in `1..N`, a migration function. The functions use these operations:
  * `createTable`, `dropTable`, `renameTable`
  * `createIndex`, `dropIndex`
  * `transform(table, fn)`: rewrite every row, in pages
* **Opening.** On open with a stored schema `s < N`, the client runs steps `s+1 … N` in order.
* **Logging.** Each step writes a MigrationRecord at `D ‖ ("cat", "m", u64(k))`:

  ```
  MigrationRecord = { 1: step: u32, 2: state: "running" | "done", 3: progress?: bytes, 4: hlc: u64 }
  ```

* **Resuming.** A step is resumable: `progress` records how far a paged operation got, and a client that finds a `running` step continues it.
* **Finishing.** The step's last transaction sets the DbRecord's `schema` to `k` and the record to `done`.
* **Duplicate runners.** Two clients may run the same step at once. Every page is a transaction that reads the record it advances, so their pages conflict and only one advances each page; the cost is duplicate work, nothing worse. To avoid even that, a client may first take the scheduler leader of the database (§12.4) and run migrations while it holds it.

### 8.2 Building an index

1. Add the IndexDef in state `building`, with no `built_to`. From the next commit on, every writer maintains the index (§5.5), because it reads the TableRecord.
2. Backfill: scan `D ‖ ("t", table_id)` in pages of stored-key order.
   * Each page is a transaction that reads its rows and adds their entries.
   * It also sets `built_to` to the last stored key of the page.
   * Adding an entry that is already present is a no-op. A row that a writer changed concurrently conflicts with the page, and the page retries.
3. **Unique indexes.** A duplicate found during the backfill stops the build: the IndexDef stays `building` with the duplicates reported. The app fixes the data or drops the index.
4. When the scan ends, set the state to `active` in one transaction.

### 8.3 Dropping

* **Dropping an index or table** starts by setting its state to `dropping`. Writers then stop maintaining it, and queries stop using it.
* **Clearing.** Its keys are cleared in pages, each one `clear_ranges` of at most `max_range_items` keys (api.md §6):
  * `("u"|"f"|"n"|"r", index_id)` for an index
  * `("t"|"o", table_id)` plus its indexes for a table
* **CRDT tables** hold no KV rows: each page instead deletes the next live rows (a `row` operation with `alive: false` each, paged by `/v1/crdt/range`, the last object as the progress), and the `$ixrows` rows of every object of the page (§19.6). After the last page, its index entries are cleared in pages as above. The server purges the rows after the horizon (§19.5).
* **Finishing.** The definition is removed in the last page's transaction.

## 9. Multiple tabs and processes (G16)

### 9.1 Who holds a lease

Leases and claims are held by a **device**: the server compares the session's device fingerprint (api.md §8.2). The token is what makes a lease exclusive, though.
* A second process of the same device that doesn't know the token is refused (`the lease is held`).
* Two processes of one device therefore can't both lead. But the server can't tell them apart.
* Node workers may each use a device key of their own, so leases and logs name them separately.

### 9.2 Browser tabs

In a browser, every tab of one origin is the same device and shares the same caches. One tab is the **owner**: it holds the Web Lock `zen/db/<fs>/<ns>` (`navigator.locks`, exclusive).

* The owner runs everything that holds state on the server:
  * consumers
  * the scheduler leader
  * migrations
  * the stream connection
* **Other tabs** run their own transactions (they are serializable either way) and send the owner their subscriptions (`on`, ephemeral, the inbox) over the `BroadcastChannel` `zen/db/<fs>/<ns>`. A `SharedWorker` owner is a later option (TD-DB-SHAREDWORKER).
  * **Start.** A tab resolves its subscription's start itself (`after`, or the offset after its read version), so the start doesn't depend on which tab owns.
  * **Log events** are forwarded sealed: the owner subscribes to the topic id (with no topics to open), and each tab opens the envelopes with its own topic keys, which also observes their HLCs. A subscription to one topic (`exact`) is made as a topic subscription, not a prefix one, so the server reports retention on it (api.md §9).
  * **Ephemeral messages** are forwarded opened: the stream has no sealed form for them. The channel is same-origin, like the caches.
  * **Messages.** A tab sends `hello` (who owns?), `sub {prefix, exact, after}`, `esub {path}`, `unsub`, `epub {path, data}` and `bye` (when it closes or the page hides). The owner answers `owner` (on taking the lock and to `hello`), `ok` / `err` to each request, `ev` / `eev` for each event, and `end {code, message, status, trimmed_to?}` when a subscription ends, from which the tab rebuilds the error.
* **When the owner closes,** its lock is released and the next tab takes over:
  * every tab re-subscribes through it (or, itself, directly) from the last offset it delivered, and drops offsets at or before it: nothing is lost or repeated
  * it waits for any old lease to expire, or re-campaigns (api.md §8.2)
* Without Web Locks every tab is its own owner. That is correct, but it duplicates connections and wastes campaigns.

**Transactions stay safe in every case**: they are serializable on the server. The owner only avoids wasted work and duplicate connections.

### 9.3 Local state

What a database keeps on the device (the queue of CRDT writes, §19.7; caches) goes into a **local store**: named stores of records, each a byte key and a byte value. The client offers three backends (docs/CLIENT.md): memory, IndexedDB (shared by an origin's tabs) and a Node directory (one file per record, written to a temporary file, synced, then renamed). Every record is sealed in up to two layers:

```
record = u8 version (1) ‖ u8 layers (bit 0 device, bit 1 fs) ‖ body
```

* **fs layer** (default off): a kind-8 sealed object (formats.md §4) under the KV AEAD key of the fs, bound to the fs, the store name and the record key. Only someone who can unlock the fs opens it.
* **device layer** (default on): AES-256-GCM with a random 12-byte nonce, `body = nonce ‖ ciphertext`, and `AAD = "zen/v1/device" ‖ 0x00 ‖ version ‖ layers ‖ lp(store) ‖ lp(record_key)` (`lp` = `u32` BE length). It wraps the fs layer when both are on.
* **The device key** is a non-extractable WebCrypto key (DESIGN-2 §4), made once and kept by the backend: in IndexedDB as the `CryptoKey` itself, in Node as a random 32-byte file `device.key` readable by its owner only, in memory per process. An app may pass its own key.
* **Neither layer** is an app's choice too, but it must say so (`plaintext: true`), so it is never an accident: the records sit on disk in the clear, with no tamper check. It fits a disk the OS already encrypts, data that isn't sensitive, or a trusted host.
* **A record that doesn't open** (tampered with, moved to another store, key or fs, sealed with other layers, or after the device key is lost) reads as absent and is deleted, with a warning. A store's layers never mix: records of another setting read as absent.
* **Wipe.** `Db.wipe(local, ns)` deletes every store of a database (at sign-out), its unsent writes too.
* **What is stored,** per database, unless `persist: false` (then only the queue):

  | Store | Key | Record |
  |---|---|---|
  | `queue/<ns>` | `e ‖ id`, `inflight` | queued entries and the commit in flight (§19.7) |
  | `db/<ns>` | `info`, `db`, `t ‖ name` | `/v1/info` (wire encoding), the DbRecord, `{1: TableRecord, 2?: version}` (§3.1) |
  | `rows/<ns>` | the row's stored key | `{1: version, 2: fields, 3: parts}` (§7.7) |
  | `crdt/<ns>` | the object | `{1?: ObjState (wire encoding), 2: checked (ms), 3: stale}` (§19.4) |
  | `nodes/<ns>` | the node id | the node's bytes (§5.4.3) |
  | `sealed/<ns>` | the index id | `{1: digest, 2: Blob}` (§5.7) |
  | `loro/<ns>` | `d ‖ name`, `o ‖ lp(name) ‖ u64 BE ms ‖ 4 random bytes` | a Loro document's kept state `{1?: offset, 2: Loro snapshot}`, and its outbox: one local update not yet emitted per record (§20) |

  `loro/<ns>` is kept with `persist: false` too: its outbox holds unsent edits. Counter totals never are stored (§19.7). The header of each fs unlocked with a local store is kept in store `fs/<fs id>` (docs/CLIENT.md): it lets the fs unlock offline, and is no less trusted than one fetched online (signed headers come in milestone 6). Its store can't have the fs layer, which needs the keys it unlocks.
* **The fs replica** (fs.md §11). A replica of tree `t` of fs `f` keeps its records in stores `zfs/<f>/<hex t>/<kind>`, per installation like the vault (`Db.wipe` leaves them):

  | Kind | Key | Record |
  |---|---|---|
  | `nodes` | the node id | the wire `NodeState` (meta sealed, kind 4) |
  | `sync` | `cursor`, `full` | the feed cursor; `full` present while a full sync is unfinished |
  | `versions` | node id ‖ change offset | the wire `Versions` of the node at that change (manifests sealed) |
  | `chunks`, `pages` | the chunk or page id | its bytes as on the server (chunks sealed, kind 6) |
  | `lru` | `c` or `p` ‖ id | `u64 BE bytes ‖ u64 BE last use (unix ms)` |
  | `pins` | the node id | `u8 1` (recursive) or `u8 0` |
  | `queue` | `e ‖ u64 BE seq ‖ 4 random bytes`, or `inflight` | a queued write entry, or the commit in flight (fs.md §11.1); JSON, bytes as `{"$b": base64url}`, integers past 2^53 as `{"$n": decimal}` |
  | `index` | node id ‖ dot | a version's chunk index (chunk ids and SHA-256s; JSON as `queue`), for chunk reuse |
  | `sync` | `info` | the server's `/v1/info`, for writes made offline |

* **Credentials** (the vault, docs/CLIENT.md §10). An installation may keep what signs it in and unlocks its filesystems in store `vault/<name>` (`name` default `default`), so a worker or a restarted process needs no prompt. It is per installation, not per database: `Db.wipe` leaves it, and sign-out clears it. Its records, each `u8 version (1) ‖ …`, with `lp` a `u32` BE length:
  * key `device`: `1 ‖ lp(identity public) ‖ device seed(32) ‖ lp(device cert)`. The device secret is rebuilt from the seed on use.
  * key `session`: `1 ‖ lp(origin) ‖ lp(token) ‖ u64 BE expires_unix` (0: unknown). A token is sent only to the origin it was issued for.
  * key `signer`: as `device`, an enrolled device key that signs checkpoints (formats.md §14) but doesn't sign in.
  * key `identity`: `1 ‖ identity seed(32)`, the member's own signing identity (formats.md §7.1), which an app keeps to certify devices (sw.md §8). The identity is rebuilt from the seed on use. A reader compares its fingerprint with the member's (the session's `user_fp`) and treats another one as absent.

  The store can't have the fs layer (it holds what unlocks the fs), and needs the device layer unless the app states that plaintext is accepted. A record that doesn't open or parse reads as absent. Signing in resumes a stored session that hasn't expired, checked with one call; one the server refuses (401) falls back to a device sign-in, whose session is stored. When the server can't be reached, the stored session is returned, so the kept header (above) and the caches work offline.
* **Writes behind.** Cache records are gathered and written every 100 ms and at close; a write lost to a crash only leaves the cache colder. Rows and CRDT states are loaded at open, up to their cache sizes (the rest is deleted); nodes and blobs are read on a miss. Every record is checked when used: rows and catalog records by their version (§7.7), CRDT states by theirs (§19.4), nodes against their id, blobs against the digest in the head.

---

# Part B: the broker

## 10. Messages

### 10.1 Encoding

A message is an event (formats.md §5) whose `payload` is the CBOR of:

```
Msg = { 1: type: text,                   // app-defined, e.g. "order.paid"; "zen." prefixes are reserved
        2: id: bytes(16),                // random, chosen by the sender before commit
        3?: corr: bytes(16),             // correlation id (§12.3)
        4?: reply_to: [bytes],           // topic path of the reply inbox (§12.3)
        5?: deliver_at: u64,             // unix ms, set on scheduled messages (§12.4)
        6?: saga: bytes(16),             // saga instance (§12.5)
        7?: step: text,                  // saga step (§12.5)
        8?: headers: {text: text},       // app metadata
        9?: body: any,                   // the content, any CBOR value
        10?: body_ref: BodyRef }         // instead of 9, for large bodies (§10.3)
```

* **Who sent it.** The event body around it carries the sending device (`sender_fp`) and an HLC (formats.md §5). `sender_fp` is authenticated only as "written by a member": any member holding the topic key can seal any value there (§14).
* **Optional key.** A message may carry an event key (DESIGN-4 §1.1), given at emit time. Its token orders the message within `per_key` and `partitioned` groups.
* **Ids.** `id` is the message's identity across redeliveries. A DLQ retry re-appends the same envelope, so it has the same `id` and a new offset (api.md §8.4). Use `id`, not the offset, as the idempotency key of external effects (§12.6).

### 10.2 Causation

An event's id is `topic_id ‖ offset` (16·n + 12 bytes).
* **Filled automatically.** A transaction bound to a delivery (§11.3) fills the `causation` of every event it appends with the consumed event's id.
* **Other events** have an empty causation.

So any chain of handled messages can be followed back to its first cause.

### 10.3 Large bodies

* **When it applies.** The CBOR of `body` can make the sealed envelope exceed `max_envelope_bytes`. The body is then:
  * cut into parts stored at `D ‖ ("m", id, u32(i))` of the sender's database, in the same commit as the append
  * referenced by `body_ref`:

  ```
  BodyRef = { 1: ns: text, 2: parts: u32, 3: digest: bytes(32) }    // digest = H("zen/v1/db-parts-digest", CBOR(body))
  ```

* **Reading.** A reader fetches the parts (it needs fs `read`) and checks the digest.
* **Deleting.** The parts are not deleted with the event: the log keeps every event (TD-LOG-RETENTION). The sender gives the message a `ttl`, and the scheduler deletes the parts after it (§12.4, kind `gc`). A consumer that reads the parts later finds them gone and treats the message as poisoned.

## 11. Broker primitives

### 11.1 Emit

`emit(topic, type, body, {key?, id?, headers?})` seals a Msg as an event and appends it:
* **Inside a transaction** it is one entry of the commit's `append` (M4 `Topic.appendIn`). The message exists only if the transaction commits, and only once, even across `commit_id` replays (api.md §6).
* **Outside a transaction** it is a commit of its own (`/v1/log/append`).

### 11.2 Subscribe: `on`

`on(topic | prefix, handler, opts)` is a stream subscription (api.md §9, M4 `Stream.subscribe`). Every member reads every event; no group is involved. Where it starts:

| `opts` | Starts at | Survives a restart |
|---|---|---|
| none | the read version when subscribing: new events only | no |
| `after: offset` | after the given offset, history first, then live (G9) | if the app stores the offset |
| `cursor: name` | after the offset stored in the system table `$cursors` (§11.5) under `(device_fp, name)` | yes |

* **Plain handlers.** Without `cursor` the handler gets the message only. The stream resumes after the last offset it delivered across reconnects (M4), so a running process misses nothing and sees nothing twice.
* **Durable handlers.** With `cursor`, the handler is `handler(msg, tx)`. It runs in a transaction that also reads and advances the cursor row, and skips events at or before it. So the handler's database effects happen **exactly once per device and cursor name**, even across crashes.
  * Events may be batched: one transaction per batch of up to `batch` events (default 1).
  * A handler that throws stops the subscription (a restart retries from the cursor). A batch whose transaction still conflicts after its attempts runs again after a backoff: other writers winning isn't a failed handler, and in an authenticated database (§14.5) every writer conflicts with every other.
* **Retention** (api.md §7.3). An `on` subscription isn't a consumer group, so retention doesn't wait for it. One that starts, or resumes after a reconnection, behind the topic's `trimmed_to` gets the error `retained` (with `trimmedTo`) through `onError`, and then, by `onRetained`:
  * `'stop'` (the default): the subscription stops. Nothing is skipped without the app choosing it.
  * `'resume'`: the events already received are handled first. Then a durable cursor is moved to `trimmedTo` in a transaction of its own (never back), and the subscription goes on after `trimmedTo`. The removed events are never handled: the app was told which range it lost.
* **Prefix subscriptions** deliver the events of every topic under a prefix. Events of topics the class can't open, because their path isn't known, arrive unopened (M4).

### 11.3 Consume

`consume({group, topic, mode, partitions?, key?, maxInflight?, maxAttempts?, onPoison?, start?}, handler(msg, tx))` runs a consumer group (api.md §8).

* **Group id.** The server's group name is `PRF16(KDF("zen/v1/broker-group", N_topic, ""), lp(group))`, where `N_topic` is the topic's naming key (formats.md §3.3).
  * It is unique per topic, so one app name can be used on several topics, although the server scopes group names per fs.
  * The name itself never reaches the server.
* **Creation** is idempotent (api.md §8.1). `group_exists` means the parameters changed. Groups are immutable (G8), so the app must create a new group under a new name.
* **Loop.** For each delivery the class runs one transaction:
  1. `handler(msg, tx)`
  2. the consume step of the delivery (M4 `Consumer.ack(d, tx)`)
  3. `causation` filled in on every emit
* **Outcomes:**

  | Outcome | Action |
  |---|---|
  | commit succeeds | next delivery |
  | the handler throws | `nack`; after `maxAttempts` the event is dead-lettered (api.md §8.4), or retried forever with `onPoison: "block"` |
  | `conflict` / `too_old` | the transaction retries: same delivery, handler run again; once its attempts run out, again after a backoff (not a `nack`) |
  | 412 `cursor_moved` / `claim_lost` | someone else committed it or took the key: drop the delivery |
  | 412 `not_leader` | the lease was lost: drop the deliveries, campaign again |

* **Delivery by mode:**
  * `sequential`, `partitioned` and `single_key` hand out events under a lease: one holder per partition, renewed automatically (M4 `Consumer.deliveries`).
  * `per_key` hands out keys under 30-second claims (`claim_ttl`), so a handler must commit well within that, or its commit fails with `claim_lost`.
* **Pull, not push.** Delivery is a long-poll of `/v1/consume/next` (`wait_ms` up to 30 s). The server does not push deliveries over the stream (TD-CONSUME-PUSH).
* **Other forms.**
  * `msg.ack()` acknowledges without writes: a commit with only the consume step.
  * `begin({consumes: msg})` binds a manual transaction to the delivery (§7.2).
* **Limits:**
  * at most `max_groups_per_topic` (64) groups per topic
  * a `per_key` group created at `earliest` on a topic with more than 100,000 events returns 413; create it with `start: "latest"`, or before the topic grows

### 11.4 Ephemeral messages

`publishEphemeral(topic, type, body)` and `onEphemeral(topic, handler)` use `epub`/`esub` (api.md §9) with the M4 sealing: a reserved key token, with HLC replay checks per sender and publishing stream (api.md §9.2, G21).
* They are never stored, never part of a transaction, and rate-limited per device (api.md §9.1).
* They suit presence and typing indicators.

### 11.5 System tables

Every database has these tables, created with the DbRecord. They don't count as app schema, and app table names may not start with `$`.

| Table | pk | Fields | Indexes |
|---|---|---|---|
| `$cursors` | `[device, name]` | `topic: [bytes]`, `offset: bytes` | – |
| `$sched` | `[id]` | `at: int`, `kind: "emit" \| "gc"`, `topic?: [bytes]`, `key?: bytes` (the event key's bytes), `msg?: bytes` (CBOR Msg, for `emit`), `gc?: [[bytes]]` (for `gc`: paths of elements under `D`, each deleted with every key under it) | private on `at` |
| `$sagas` | `[id]` | `saga: text`, `step: int`, `status: text`, `data: map`, `done: [int]`, `timeout?: bytes` (the `$sched` id of the pending timeout), `corr?: bytes` (the corr of the message in flight) | – |
| `$inbox` | `[scope, id]` | `at: int`, `reply?: {type: text, body: any}` (the reply a dedup responder sends again) | – |
| `$ixrows` | `[table_id, pk]` | `values: {text: [any]}` (the values last indexed, by index id in lowercase hex; an index the row is left out of has none) | – (§19.6) |
| `$loro` | `[name]` | `offset: bytes(12)` (the last event the snapshot covers), `snapshot: bytes` (a Loro snapshot) | – (§20) |

## 12. Patterns

Every pattern below uses only §11, so only api.md §5–9. Each is stated with its commits and its guarantee; the failure cases are in §13.

### 12.1 Publish/subscribe

| Subscriber | Built with | Guarantee |
|---|---|---|
| a live view (UI) | `on(topic)` | every event while running, in topic order |
| a device that must not miss events | `on(topic, {cursor})` | database effects exactly once per device |
| a service: one handler across devices | `consume({mode: "sequential"})`, one group per service | exactly once per service; at most 64 services per topic |

Publishing is `emit`, usually inside the transaction that made the change (the outbox, §12.6).

### 12.2 Work queues

| Queue | Mode | Parallelism | Order |
|---|---|---|---|
| ordered per entity | `per_key`, key = entity | as many workers as ready keys | per key |
| bounded and parallel | `partitioned(N)`, key = entity or random | N leases | per partition |
| unordered, spread | `per_key`, key = a fresh random value per message (`spread: true`) | as many workers as messages | none |
| one at a time | `sequential` | 1 | total |

* **Spread queues.** A spread queue is the server's `per_key` mode used with one key per message. Every message becomes its own ready key, so any worker on any device takes the next one.
  * Its cost is per-key bookkeeping that the server never deletes (`kc` entries, keyspace.md §3.3).
  * A queue with high traffic should use `partitioned(N)` instead.
  * Native competing consumers are TD-CONSUME-COMPETING.
* **Retries.** The default is `retry: "nack"`: immediate redelivery and order kept, then the DLQ.
  * `retry: "delay"` instead acknowledges the message and, in the same transaction, schedules (§12.4) a copy for `now + backoff(attempt)` with header `zen.attempt` incremented. That gives backoff, but loses the order within the key.
    * **Attempts.** A message without `zen.attempt` is attempt 1. The default backoff is `min(1000 · 2^(attempt−1), 300000)` ms.
    * **The copy** keeps the `id`, `corr`, `reply_to`, saga fields, headers and body. A consumer knows only the event key's token, so the copy carries the group's key (`single_key`) or a fresh random one.
  * After `maxAttempts` (default 5) the copy goes to the dead letters of the class: an `emit` to `<topic> ‖ "zen.dlq"` in the same transaction, at once, with `zen.attempt` the last attempt.
  * Header names starting with `zen.` are reserved for the class, like message types (§10.1).

### 12.3 Request/reply

* **Inbox.** Each `Db` instance (each tab, §9.2) has an inbox topic `("zen", "inbox", instance)`, with `instance` 16 random bytes. The class subscribes to it with `on` on first use, from the start of the topic (`after` = 12 zero bytes): the topic is new and only this instance's, so there is nothing to replay, and no reply can come before the subscription. It also subscribes to the inbox's ephemeral messages.
* **Requester:** `request(topic, type, body, {timeoutMs, key?})` emits `Msg {type, id, corr: random, reply_to: inbox path, body}`. Inside a transaction it is sent when the transaction commits. The requester then waits for a message on its inbox with the same `corr`:
  * a timeout fails the request with `timeout`; the timer starts at the commit
  * late replies are dropped
  * **In a transaction.** If the transaction's attempt doesn't commit, its request is never sent and its wait never ends; a re-run sends a new request. So the wait is awaited after the transaction, never inside it.
* **Responder:** `serve({group, topic, mode}, handler(msg, tx) → reply)` is a `consume` whose handler returns the reply body. The class emits `Msg {type: msg.type + ".reply", corr: msg.corr, body: reply}` to `reply_to` **in the same transaction** that consumes the request. So the request's database effects and the reply happen together, exactly once.
  * A handler that throws `ReplyError` sends an error reply (`type ".error"`, body `{message: text, data?: any}`) and consumes the request, in a transaction of its own: the handler's writes are dropped. The requester's request fails with that error.
  * The reply's `corr` is the request's `corr`, or its `id` without one. A request without `reply_to` gets no reply.
  * Any other throw goes through `nack`.
* **Repeated requests.** A requester that retries after a timeout sends the request again with the same `corr`. A responder with `dedup: true` records `($inbox, scope = group, id = corr)` in the handling transaction and replies again without re-running the handler.
* **Ephemeral replies.** `reply: "ephemeral"` sends the reply with `epub` after the commit, not as an event.
  * It costs no log space, but may be lost, and is rate-limited.
  * It suits cheap queries such as "who is online".
* **Scatter-gather.** A request to a topic that several `on` subscribers answer (`reply(msg, body)`) collects every reply until the timeout, or until `max` replies: `requestAll` returns what arrived, with no `timeout` error.
* **Grants (formats.md §9.1):**
  * the requester needs `append` on the request topic and `read` on its inbox
  * the responder needs `consume` on the request topic and `append` on the inbox
  
  A grant on the prefix `("zen", "inbox")` gives members both. Inboxes are not secret from other members of the fs: every member can derive every topic key of the fs (formats.md §3.3).
* **Storage.** Inbox topics are kept forever like every topic (TD-LOG-RETENTION).

### 12.4 Delayed messages

The server has no timers (TD-BROKER-SERVER-TIMERS). A **scheduler leader** inside the app delivers them.

* **`schedule(topic, type, body, {at | delayMs, key?})`**, inside a transaction or alone:
  * inserts a `$sched` row with a random `id`, `at` (unix ms, by the sender's clock), `kind: "emit"` and the encoded Msg (with `deliver_at = at`)
  * returns `id`
  
  The row appears only if the transaction commits.
* **`cancel(id)`** deletes the row in a transaction. It returns false if the message was already delivered.
* **The leader.** Any instance may run it (`scheduler.start()`, on by default in the owner, §9.2).
  * **Election.** It campaigns for the lease of a `sequential` group `"sched"` on the topic `("zen", "db", ns, "sched")` (M4 `Leader`).
  * **Loop.** While leading, it repeats:
    1. A short transaction reads the `$sched` index for rows with `at ≤ now`, up to 100 of them.
    2. For each row, `kind: "emit"` appends the stored Msg to its topic (with its key), and `kind: "gc"` deletes the listed KV paths.
    3. It deletes the rows.
    4. It commits.
    5. It sleeps until the earliest remaining `at`, at most `poll_ms` (default 1,000), and re-reads the index's RootRecord to see new rows.
  * **Clock.** `now` is the leader's clock corrected by the server's `time_ms` (api.md §2), as the M4 tree clock does.
* **Exactly once.** Each row is emitted at most once: the transaction that emits it also deletes it. Two schedulers (a deposed leader, a racing one) conflict on the rows, and one of them retries with the rows gone. The lease only saves duplicate work: correctness doesn't depend on it, as in DESIGN-3 §3.2.
* **Timing.**
  * A message is delivered no earlier than `at` by the leader's clock.
  * It is usually late by up to `poll_ms`, plus a lease takeover (≈ `ttl_ms` 10 s) when a leader dies.
  * With no instance running a scheduler, messages wait.
* **Sender.** The delivered event's `sender_fp` is the scheduler's device, not the original sender's.

### 12.5 Sagas

A saga is a series of local transactions in different services, each with a compensation, coordinated by an **orchestrator** in the app.

```
saga(name, steps: [{name, command: topic, compensate?: topic, timeoutMs?}], {group?})
```

* **State.** One `$sagas` row per instance: `step` (the step in flight), `status` (`running`, `compensating`, `done`, `failed`, `stuck`), app `data`, `done` (the completed steps), the pending timeout's `$sched` id, and the `corr` of the message in flight.
* **Messages.** All of an instance's messages are keyed by the saga id. Each carries `saga`, `step` (the step's name) and a fresh random `corr`.
  * A command: `Msg {type: name + "." + step, saga, step, corr, reply_to: ("zen", "saga", ns, name), body: data}`, to the step's `command` topic.
  * A compensation: the same with type `name + "." + step + ".compensate"`, to its `compensate` topic.
  * A timeout: `Msg {type: "zen.saga.timeout", saga, step, corr}`, scheduled (§12.4) to the reply topic after `timeoutMs` (default 60,000), with the corr of the message it guards.
* **Start:** `start(data, tx?)`, usually inside the transaction that created the business object: insert the row, emit step 0's command and schedule its timeout.
* **Participants** are ordinary responders (§12.3). Each one handles the command in its own transaction and replies `ok` (`<type>.reply`) or fails with a `ReplyError` (`<type>.error`) in that transaction. A reply copies the request's `saga` and `step` and is keyed by the saga id.
* **The orchestrator** consumes `("zen", "saga", ns, name)` with a `per_key` group (default `"orchestrator"`). So each instance's events are handled one at a time, and different instances in parallel. Each reply or timeout is one transaction:
  1. Read the saga row. A message whose `corr` isn't the row's is stale (an earlier step's, a late reply, a fired timeout already answered): acknowledge it and stop.
  2. A reply cancels the pending timeout.
  3. **Running, `ok`:** merge an object body into `data` (shallow), add the step to `done`, then either emit the next command and schedule its timeout, or set `done`.
  4. **Running, an error reply or a timeout:** store the error body (or `{message: "timeout", step}`) in `data.error`, then compensate: emit the compensation of the newest completed step that has one, with its timeout. With none left: `failed`.
  5. **Compensating, `ok`:** the next older compensation, or `failed` when none is left.
  6. **Compensating, an error reply or a timeout:** `stuck`, for an operator. Compensations retry inside their participant until it gives up.
  7. Acknowledge (the consume step).
* **Stuck through the DLQ.** The orchestrator also consumes each compensate topic's class DLQ `<compensate> ‖ "zen.dlq"` (§12.2, a `sequential` group `<group>.<name>.dlq`). A dead-lettered compensation whose `corr` is its row's sets `stuck`. This needs participants with `retry: "delay"`; with `nack`, the server DLQ isn't visible to the orchestrator and the compensation's timeout covers it.
* **Guarantee.** Every saga transition happens exactly once: the row update, the next message, the timeout, the cancel and the consume step are one commit. A participant's database work is exactly once, too. Its external calls are at least once, with the command's `id` as idempotency key (§12.6).
* **Compensations** must be idempotent and retriable.

### 12.6 Outbox, inbox and external effects

* **Outbox.** `emit` inside the transaction that changes the rows (§11.1). There is no relay process and no dual write.
* **Inbox.**
  * Within one group, each event is committed once (the consume step, api.md §8.3).
  * Messages may legitimately arrive again: a DLQ retry, a requester's retry, a producer re-emitting the same `id`. A consumer with `dedup: true` records `($inbox, scope, msg.id)` in its transaction and skips ids it has seen. The scheduler drops dedup rows after `dedup_ttl` (default 7 days) through `gc` jobs.
* **External effects** (email, payments) can't be exactly once (DESIGN-3 §3.3). The handler emits a command to an effects topic in its transaction. An effects worker then:
  1. calls the outside service with the idempotency key `msg.id`
  2. acknowledges
  
  A crash between the two repeats the call with the same key: at least once.
* **After commit.** `tx.after(fn)` runs `fn` after a successful commit. It may never run, if the process dies first, so it is for UI updates only.

### 12.7 Change events

* **Declaration.** A table with a `changes` definition (§3.2) appends a change message in every transaction that writes it:

  ```
  Msg {type: "zen.change", id, body: {op: "put" | "delete", table: name, pk, row?: fields}}
  ```

  * **Topic:** the definition's `topic`, by default `("zen", "db", ns, "changes", table)`.
  * **Key:** the pk element, so `per_key` consumers see each row's changes in order.
  * **Row:** with `image: "full"` the new fields are included when they fit one envelope, and left out otherwise. The consumer reads the row.
* **One event per row per transaction:** for a row written twice, the final state.
* **CRDT tables (§19):** the merged row is known only to the server, so the body never carries `row`. `op` is `delete` when the transaction's last insert or delete of the row was a delete, `put` for any other write (an insert, a field, a counter, a set).
* **Uses:**
  * live views (`table.on(handler)`, an `on` of the change topic)
  * cache freshness (§7.7)
  * projections and read models, through a `per_key` or `sequential` group
* **Cost:** one event per changed row, kept forever (TD-LOG-RETENTION).

## 13. Guarantees and failures

### 13.1 Guarantees

| What | Guarantee |
|---|---|
| rows, index entries, emits, schedules, file ops of one transaction | atomic: all or nothing, once (`commit_id`) |
| database effects of a consumer handler | exactly once per group (consume step in the same commit) |
| database effects of an `on` handler with `cursor` | exactly once per device and cursor name |
| `on` without `cursor` | every event while the process runs, in order; none across a restart |
| emitted message | exists if and only if its transaction committed |
| scheduled message | emitted exactly once, no earlier than `at` |
| saga transition | exactly once |
| external effect | at least once, idempotency key = message `id` |
| order | per topic for `on`; per group mode for consumers (DESIGN-4 §1.2); across topics, by offset (versionstamps are global) |

### 13.2 Failures

The cases of DESIGN-3 §3.2, plus the ones a client library adds:

| Situation | Outcome |
|---|---|
| a handler stalls or its process dies before commit | nothing was written; the lease or claim expires; another holder gets the same event |
| a deposed leader commits late | 412 `not_leader` or `claim_lost`: none of its writes, emits or schedules land |
| two consumers race without a lease | the cursor check lets one commit; the other gets `cursor_moved` and drops the delivery |
| network partition | only clients that reach the server commit; the server's storage decides |
| crash after the commit, before the response | on restart the cursor has moved: no redelivery. In-process, `sendCommit` replays the `commit_id` and gets the original result |
| a handler always throws | `nack` up to `maxAttempts`, then the DLQ (or `block`) |
| a request's responder never answers | the requester times out; it may retry with the same `corr` (dedup, §12.3) |
| the scheduler leader dies mid-batch | its transaction never committed; the next leader emits the same rows |
| the owner tab closes | another tab takes the Web Lock and resumes from its cursors (§9.2) |
| an `auto` transaction's reads grow too large for long mode | `too_large`; the app splits the work |

---

# Common sections

## 14. Integrity

Two levels, chosen when a database is created (`DbRecord.integrity`, §3.1) and never changed.

### 14.1 Levels

* **`basic`.**
  * Every value is AEAD-sealed and bound to its key: no forgery, no swapping between keys.
  * The server **can** serve an older valid version of a value, or an older RootRecord together with the nodes of that older tree, or leave values out of a range read. It can also withhold events (G26).
  * A member can forge another member's `sender_fp`, since all members hold the topic keys (DESIGN-2 §2.6).
* **`authenticated`.** Everything above, and every value a client reads is checked against a **namespace root** (§14.4) read in the same transaction, which device checkpoints keep fresh (§14.7). An older value, an older index root, an older catalog record, or a value left out of a range read is detected, up to the checkpoint window (formats.md §14.3).
  * It needs integrity attached to the fs (formats.md §14), with or without a signer: the client refuses to open an authenticated database without it.
  * **Not offered:** CRDT tables (§19), whose merged state is the server's. `createTable` refuses `merge: "crdt"` in an authenticated database (`bad_value`).
  * **Events** are covered as in `basic`: chained per writer (formats.md §5.1), with topic heads in device checkpoints.

### 14.2 The state tree

An authenticated database has one **state tree**: a prolly tree (§5.4.1) with fanout 64 and the keys of the reserved index id `0¹⁶` (`K_boundary`, `K_node`), its nodes at `D ‖ ("n", 0¹⁶, node_id)`. It holds one level-0 entry per value stored under `D`, except the nodes of every tree (`D ‖ ("n", …)`) and the NsRoot (`D ‖ ("ns")`):

```
entry  = esc(suffix) ‖ 0x00 0x00 ‖ VH
suffix = the value's stored key without the stored key of D (16-byte tokens, formats.md §3.2)
esc(x) = x with each 0x00 replaced by 0x00 0xFF
VH     = H("zen/v1/db-state-value", plaintext of the sealed value)
```

* `esc(·) ‖ 0x00 0x00` is order-preserving and prefix-free, so entries sort in stored-key order and **the entry of a key** is the one entry that starts with `esc(suffix) ‖ 0x00 0x00`.
* **A stored-key range** `[b, e)` under `D` holds exactly the keys whose entries are in `[esc(b′), esc(e′))`, where `b′` and `e′` are the bounds without the stored key of `D` (a bound at or below `D` is no lower bound, one at or above the end of `D` no upper bound).
* VH covers the plaintext, so re-sealing a value under a new epoch changes nothing. The parts of a large row or body (§4.2, §10.3) are values of their own; the Row names them by digest.
* Every kind of index is covered by the entries it stores (unique, fast and sealed entries, RootRecords), and private-index nodes by their ids (§14.3).

### 14.3 Node ids

In an authenticated database every node id, of the state tree and of private indexes, is `PRF32(K_node, CBOR(Node))` (suites.md): children are `bytes(32)`, and so is `RootRecord.root`.

* A reader checks each node it fetches against its id; a node that doesn't match is `invalid` (formats.md §14.4).
* Why 32 bytes: a member and the server together can't find two nodes with one id (a 16-byte id falls to a birthday search at 2^64), so one root names one state, even against members.

### 14.4 NsRoot

```
NsRoot = { 1: v = 1,
           2: seq: u64,                                   // 1, 2, …
           3: prev: bytes(32),                            // NH(previous NsRoot), zeros for seq 1
           4?: tree: [root: bytes(32), height: u8, count: u64] }   // the state tree; absent when empty
NH     = H("zen/v1/db-ns-root", CBOR(NsRoot))
```

* It is stored, sealed like every value, at `D ‖ ("ns")`. No NsRoot means seq 0: a database with no values.
* Decoding is strict: deterministic CBOR, `v = 1`, `seq ≥ 1`, no unknown keys.

### 14.5 Writing

Every commit that writes, deletes or clears a value under `D`:
1. reads the NsRoot, into its read set (§7.4);
2. removes the entry of each written, deleted or cleared key (found by its prefix, §14.2) and adds the new entry of each written one;
3. rewrites the state tree (§5.4.4), writing its new nodes and deleting the old ones;
4. writes `NsRoot {seq + 1, prev = NH(old), tree}`.

So **every writer of an authenticated database conflicts with every other on its NsRoot**: use one for balances, permissions and other state where freshness matters more than write concurrency. After the commit applies, the writer's device checkpoints carry `[3, ns, seq, NH]` (formats.md §14.1), counted toward the cadence; `ns` is the stored key of `D` (48 bytes).

### 14.6 Reading

A transaction reads the NsRoot once, at its first read under `D`. For every value the server returns under `D` (not this transaction's own writes):
* **a point read:** the tree's entry for the key must exist with this value's VH, or be absent with the value;
* **a range read:** the tree's entries in the range the answer covers (the whole range, or up to the last item when a limit or a page stopped it) must be exactly the returned values, with their VHs.

A cached record (a row, a catalog record) is used only while the tree's entry for its key still has its VH; otherwise it is dropped and read again. The tree check replaces the version check of cached records (§7.7).

A state-tree node that is missing counts as a mismatch too: nodes are deleted only by the commit that replaces the NsRoot (§5.4.3).

**A mismatch.** The client reads the latest NsRoot again. If it moved, the transaction conflicts and runs again: a long-mode read, or one that raced a commit, can honestly be newer than the transaction's NsRoot. If it didn't, the answer is a **rollback** (formats.md §14.4, object `db`).

### 14.7 Freshness

The NsRoot a transaction reads is checked against the floor of `[3, ns]` from device checkpoints and this device's own notes (formats.md §14.4):
* a lower `seq` is a rollback, and the same `seq` with another `NH` a fork;
* at the floor's `seq + 1`, `prev` must be the floor's `NH`, else it is a fork;
* the floor used for the rollback check is the one when the transaction's attempt started: a checkpoint that arrives meanwhile can honestly be newer than its read version (as fs.md §9).

The NsRoot read is then noted (not counted toward the cadence). A database whose NsRoot or DbRecord is absent while a floor names it was rolled back, not deleted. The window between a write and its device's next checkpoint is the cadence's; `sigEvery: 1` closes it.

### 14.8 Cost (informative)

* Per uncached point read, about `height` node reads of the state tree, sharing its upper levels with every other read; a batch of point reads descends once.
* Per commit, about `2 × height` node writes and deletes per region of entries touched, plus the NsRoot.
* docs/STATS.md has the numbers. There is no signature per commit; the purpose `zen/v1/sig/db-root` stays reserved.

## 15. Leakage

The server never sees database, table, field or index names, values, keys, message types or bodies. It does see:

**Database**
* that the keys under one PRF prefix (the `"zen"` element) belong to zen-db, and how many databases, tables and indexes exist
* the number of rows per table, and their sizes unless padded (§4.3); parts betray large rows
* which rows are read and written, when, and together in which transactions
* **unique:** one key per row; a value's token reappears if the value is reused
* **fast:** how many rows share each value, and when that changes
* **private** (`kind: "private"`; see §5.6 for the alternatives):
  * node count and tree height, so roughly the number of rows
  * per write, which nodes are replaced. Writes that replace the same leaves have nearby values: over time the server learns **coarse order clusters** (about `fanout` neighbouring values)
  * per query, which nodes are read: the result's size and roughly its position
  * with `decoys`, the same, statistically blurred (§5.4.6)
* **sealed:** the index's size class, and when it is written or read (§5.7)
* **oblivious:** the capacity, and the number and timing of operations. Not which entries, nor whether an operation read or wrote (§5.8.3).
* catalog and migration activity
* **authenticated databases** (§14): the state tree's node count, so roughly the number of values, and which of its nodes each commit replaces, which follows the stored keys the commit writes (already visible); the NsRoot rewritten by every write commit, and read by every transaction
* **a revoked member who kept NK** can compute key tokens, boundaries and node ids. So they can test guesses about names, values and node contents against what they still see. Rotation doesn't change NK (G2); renaming the keys needs the explicit migration of G2.

**Broker**
* the topic tree's shape; topics under one prefix share a token prefix, so all inboxes, sagas and change topics group together
* event counts, sizes and timing per topic; key tokens link the events of one entity within a topic
* group ids (opaque), modes, lease holders (device fingerprints), lags and DLQ sizes
* **request and reply:** a request on one topic followed quickly by an append on an inbox links requester and responder, and the inbox count reveals the number of instances
* **schedules:** the scheduler's emits happen near `at`, so delivery times are visible after the fact
* **change events:** they are appended in the same commit as their row writes, which links each row's KV token to its event key token
* ephemeral messages: their timing and size (api.md §9)

---

# Part C: the class (informative)

## 16. API sketch

```ts
const db = await zen.db(fs, 'shop', {
  schema: 2,
  migrations: {
    1: async (m) => {
      await m.createTable('orders', { pk: ['id'], changes: { image: 'keys' } });
      await m.createIndex('orders', 'by_status', { fields: [['status', 'text'], ['created', 'int', 'desc']] });
    },
    2: async (m) => m.createIndex('orders', 'by_email', { fields: [['email', 'text']], unique: true, kind: 'none' }),
  },
});
const orders = db.table<Order>('orders');

// CRUD (each one transaction)
await orders.insert(o); await orders.put(o); await orders.get(id);
await orders.update(id, (o) => ({ ...o, status: 'paid' })); await orders.delete(id);
const { rows, cursor } = await orders.query().where('status', '=', 'open').orderBy('created', 'desc').limit(20).page();

// one transaction: rows + messages + schedule + files, one commit
await db.transaction(async (tx) => {
  const o = await tx.table(orders).get(id);
  tx.table(orders).put({ ...o, status: 'paid' });
  tx.emit(db.topic('billing'), 'order.paid', { id }, { key: o.customer });
  tx.schedule(db.topic('mail'), 'order.reminder', { id }, { delayMs: 86_400_000 });
  await tx.fs(tree).write(node, manifest, { replaces });    // milestone 5
}, { mode: 'auto' });

// broker
db.emit(db.topic('audit'), 'login', { who });
const sub = db.on(db.topic('chat', room), (msg) => render(msg), { after: lastOffset });
db.on(db.topic('billing'), async (msg, tx) => { /* exactly once per device */ }, { cursor: 'billing-view' });
db.consume({ group: 'invoicer', topic: db.topic('billing'), mode: 'per_key' }, async (msg, tx) => {
  tx.table(invoices).insert({ id: msg.body.id, … });
  tx.emit(db.topic('mail'), 'invoice.ready', { id: msg.body.id });
});
const reply = await db.request(db.topic('stock'), 'reserve', { sku, n }, { timeoutMs: 5000 });
db.serve({ group: 'stock', topic: db.topic('stock'), mode: 'per_key' }, async (msg, tx) => ({ ok: true }));
const id = await db.schedule(db.topic('mail'), 'nudge', {}, { at: Date.now() + 3600_000 }); await db.cancel(id);
const checkout = db.saga('checkout', [{ name: 'pay', command: db.topic('pay'), compensate: db.topic('refund'), timeoutMs: 30_000 }, …]);
await db.transaction(async (tx) => { tx.table(orders).insert(o); checkout.start({ order: o.id }, tx); });
orders.on((change) => refresh(change.pk));                        // change events
const cards = db.table<Card>('cards');                            // a CRDT table (§19): merge "crdt"
await cards.patch(id, { title: 'New title' });                    // per-field last writer wins, works offline
await cards.incr(id, 'votes', 1); await cards.add(id, 'labels', 'urgent');   // resolve once queued (§19.7)
await db.table<Card>('cards', { wait: true }).patch(id, { title: 'Sent' });  // resolves once committed
await db.crdt.flush();                                            // the queue is empty
const c = await cards.get(id, { read: 'cache' });                 // read modes (§19.4)
db.publishEphemeral(db.topic('presence'), 'typing', { room });    // not stored
```

### 16.1 Methods and what they use

| Method | M4 client (packages/client) | api.md |
|---|---|---|
| `zen.db(fs, ns, opts)` | `UnlockedFs.kv`, `transaction` | `kv/get`, `commit` |
| `table.get`, `query` | `Kv.getEntries`, `Kv.rangeStored` | §5 `kv/get`, `kv/range` |
| `table.insert/put/update/delete` | `Transaction.get/set/delete` | §6 `writes`, `read_conflicts` / `expect` |
| `db.transaction(fn, {mode})` | `transaction()` | §6 |
| `db.begin({mode, consumes})` | `Transaction`, `sendCommit` | §6 |
| `emit` | `Topic.appendIn(tx)`, `Topic.append` | §6 `append`, §7.1 |
| `on` | `Stream.subscribe` | §9 `sub` |
| `consume`, `serve`, `msg.ack` | `Topic.group` → `Consumer.deliveries/next/ack(d, tx)/nack/dlq` | §8.1–8.5, §6 `consume` |
| `request` | `Stream.subscribe` (inbox), `Topic.appendIn` | §9, §6 |
| `schedule`, `cancel` | `Transaction` (rows of `$sched`) | §6 |
| scheduler, migrations' optional leader | `Topic.leader` → `Leader.campaign/renew` | §8.2 |
| `saga` | `consume` + rows + `schedule` | as above |
| `tx.fs(tree)` | `Tree` operations into `Transaction.extra` (new in milestone 5) | §6 `chunks`, `crdt_ops`; fs.md |
| `publishEphemeral`, `onEphemeral` | `Stream.publish`, `Stream.subscribeEphemeral` | §9 `epub`, `esub` |

### 16.2 One commit, everything in it

The transaction below handles a `card.attach` command: it moves a kanban card, attaches a file whose chunks were uploaded before, emits a notification, and consumes the command. Its commit:

```
{ commit_id,
  read_version,
  read_conflicts: [ TableRecord("cards"), Row(card), RootRecord(by_column) ],
  writes:   [ Row(card)',                                   // new column, attachment ref
              Node…', RootRecord(by_column)', Node… = null ],   // private index path rewritten
  append:   [ {topic: id("zen","db","kanban","changes","cards"), key_token, envelope},   // change event
              {topic: id("board", b), envelope} ],          // notification for live boards
  consume:  [ {group: G("attach"), key_token, from, to, token} ],   // the command, per_key
  crdt_ops: [ {op: "write", tree, node: attachment, replaces: [], chunks: [c1, c2], manifest} ] }
```

If any part fails (a stale claim, a conflict on the card or the index, a `stale_op`), nothing applies. The command is redelivered, or the transaction retries.

## 17. Test vectors and tests (milestone 5)

Generated by zen-core's `gen_vectors` into `spec/test-vectors/zendb.json`, checked byte-exactly in CI:
* `K_db`, `K_boundary` and `K_node` for fixed inputs; the group id of §11.3
* deterministic CBOR (§1): every value type, the integer and float rules, map key order, and the refusals
* Row encodings, a row split into parts with its digest, padding buckets
* the sort keys of §5.1: every type, `desc`, escaping, composite keys with a pk
* a canonical prolly tree for a fixed entry set with `fanout` 4: every node's bytes and id, the RootRecord; the same after inserting and deleting entries; shard selection
* a sealed index: the blob, its parts, padding and head
* an oblivious index: the bucket, Block, head and stash encodings, and one access with a fixed RNG
* Msg encodings, BodyRef, an event id for causation
* local records (kind 8, §9.3): sealed records with a fixed RNG, bound to the fs, the store and the key
* the authenticated tier (§14): the state tree's keys, the entries of ten values, their tree at fanout 4 with 32-byte ids, and the NsRoot of seq 1 and 2 with its NH

Tests (G23):
* **properties:**
  * random insert and delete orders give the same root (history independence)
  * query results equal a naive in-memory model
  * concurrent writers never lose an index entry
  * `sealed` and `oblivious` indexes answer like `private` ones
  * an oblivious access always shows `A` paths and identical write sizes, and its stash stays bounded over long random runs
* **every pattern of §12 against a spawned server**, with fault injection:
  * killed handlers, deposed leaders, dropped connections
  * replayed commits, a scheduler failover
* **the five targets of docs/EXAMPLES.md**, end to end

## 18. Gaps

What the server lacks for this layer, deferred (spec/TECH_DEBT.md):
* **TD-BROKER-SERVER-TIMERS:** delayed delivery without a polling leader
* **TD-CONSUME-COMPETING:** competing consumers for unkeyed events, without per-key state per message
* **TD-CONSUME-PUSH:** delivery over the stream instead of long-polling (DESIGN-4 §1.4)
* **TD-LOG-RETENTION:** events, inboxes, change topics and message parts are never trimmed. Change events and request/reply make this more pressing.

---

# Part D: CRDT tables

## 19. CRDT tables (server-merged)

**Status:** specified; the server side is built in milestone 5. The wire contract is api.md §13, the server storage keyspace.md §3.8. A client checks that `/v1/info` lists the feature `"crdt_rows"` before creating or writing a CRDT table, and fails with `unsupported` otherwise. A read that needs the server while it can't be reached fails with `offline` (§19.4).

### 19.1 Model

A table with `merge: "crdt"` holds rows that the **server merges** field by field, on ciphertext (DESIGN-4 §2.1–2.2), the way it merges filesystem trees.

* **Writes never conflict.** In long mode they are always accepted.
* **Offline writes work.** They are queued with their HLCs and sent later, up to the horizon.
* **Concurrent writes to different fields both survive.**

| Field type | Merge | Typical use |
|---|---|---|
| `lww` (default) | last writer wins per field, by `ts = (hlc, device)` | titles, text, status |
| `counter` | PN-counter: one cumulative value per device; the value is their sum | votes, likes, quantities |
| `set` | add-wins observed-remove set (OR-set) | labels, members, tags |
| row existence | last writer wins on an `alive` register | insert, delete |

**What is given up:** cross-field and cross-row invariants. There are no unique indexes, no balance checks, and no reading of one row to decide another. Those need transactional tables. A transaction can still carry CRDT operations atomically with rows of transactional tables, emits and consumes. It just can't make them conditional.

Deletes are by `ts`. A delete with a greater `ts` than an insert hides the row, and field updates don't resurrect it; only a later `row` operation with `alive: true` does.

### 19.2 Tokens and sealing

```
K_crdt   = KDF("zen/v1/db-crdt", K_db, table_id)
object   = the stored key of D ‖ ("t", table_id, pk)       (the server's object id; 16 bytes per element)
field    = PRF16(K_crdt, 0x00 ‖ lp(field_name))
elem     = PRF16(K_crdt, 0x01 ‖ lp(field_name) ‖ lp(pk element) ‖ lp(CBOR(element)))
```

* **Element tokens** include the pk, so the same element in two rows has unrelated tokens.
* **Field tokens** are the same in every row of a table, like columns.

Values are sealed as **kind 7, CRDT value** (formats.md §4):
* **AAD** label `zen/v1/aad/crdt-value`
* **context** `u32(fs) ‖ lp(object) ‖ field(16 bytes; zeros for the row register) ‖ elem(16 bytes; zeros if none)`
* **key** the KV AEAD key of `key_epoch`

Plaintexts:

| Value of | Plaintext (CBOR) |
|---|---|
| row register | `{1: pk}`, so scans return keys |
| `lww` field | `{1: value}` |
| `counter` entry | `{1: total: int}`: this installation's cumulative sum of increments and decrements |
| `set` element | `{1: element}` |

* **Undeclared fields.** A field not listed in `crdt_fields` is `lww`, and its plaintext carries its name, `{1: value, 2: name}`: field tokens can't be reversed, so a reader finds the name only there. Declared fields omit key 2. Counters and sets are always declared.

### 19.3 Operations

New `CrdtOp` variants in the commit's `crdt_ops` (api.md §6):

```
{fs, op: "row", object: bytes, hlc: u64, alive: bool, value: bytes}            // insert (alive) or delete
{fs, op: "lww", object, field: bytes(16), hlc: u64, value?: bytes}              // set; value absent = unset
{fs, op: "ctr", object, field: bytes(16), actor: bytes(16), seq: u64, value: bytes}  // this installation's new total
{fs, op: "add", object, field: bytes(16), elem: bytes(16), value: bytes}       // gets a dot
{fs, op: "rem", object, field: bytes(16), elem: bytes(16), dots: [bytes(12)]}  // removes observed dots
```

* `device` is the session's device fingerprint, set by the server as in fs.md §2.
* **`row` and `lww`:** keep the value with the greatest `(hlc, device)`.
  * An operation with the same `(hlc, device)` as the stored one is a no-op if it is identical (flag and value bytes), so a re-sent offline operation is harmless. If it differs, two sessions of one device collided, and it gets `stale_op`: the class rebases it with a fresh `hlc` (§19.7).
  * `clock_skew` and the horizon apply as in fs.md §3.4: an `hlc` too far ahead gets `clock_skew`, and one older than `crdt_horizon_secs` gets `stale_op`.
* **`ctr`:** for each `(object, field, device, actor)`, keep the operation with the greatest `seq`.
  * `actor` is a random 16-byte id the class creates once per installation (an IndexedDB store, a Node data directory; per session without a persistent store) and keeps with its HLC. So each entry has one writer, which sends its operations in order: a `seq` not greater than the stored one is a re-send of an operation already applied, and is ignored.
  * Two sessions of one device (two tabs without an owner, §9.2, or two processes sharing a device key) have different actors, so they never overwrite each other's increments.
  * A replayed commit (`commit_id`) returns its stored result.
* **`add`:**
  * The element gets the dot `versionstamp ‖ u16(i)`, where `i` is its index among the commit's `add`s. Dots are returned in the commit result's `set_dots` (api.md §6), numbered separately from fs `dots`.
  * The element is present while it has at least one dot.
* **`rem`:** deletes the listed dots of `(object, field, elem)` that still exist. An `add` the remover hadn't seen keeps its dot, so concurrent add and remove resolve as add-wins.
* **Rights and limits.** Each operation needs fs `write`, and each `value` is at most `max_value_bytes`. Operations count toward the fs quotas like KV writes.
* **Isolation (G11).**
  * In long mode the server retries its own conflicts, so CRDT operations never fail with `conflict`.
  * In short mode the state the server reads conflicts like any read.

**The class side.**
* **Calls.** `insert(row)` sends a `row` operation (`alive: true`) first, then one per field given: `lww` for `lww` fields, an increment by the value for counters, an `add` per element for sets. `patch(pk, fields)` sets `lww` fields (`undefined` unsets one), `incr(pk, field, n)` counts, `add`/`remove(pk, field, ...elements)` change sets, and `delete(pk)` sends `row` with `alive: false`. `put` and `update` read before writing, so CRDT tables refuse them (`bad_value`).
* **Only `row` resurrects.** After a delete, `patch`, `incr` and `add` change fields of a hidden row; `insert` makes it visible again with them.
* **Stamping.** Operations are kept in call order and stamped when the transaction builds its commit, so a re-run stamps afresh: `row` and `lww` get a fresh `hlc` from the session clock; a `ctr` gets `seq` = a fresh tick.
* **Counter totals.** An installation's total of a counter is its committed total plus this attempt's increments (several in one transaction are one `ctr` operation). The committed total is read once from its own entry (`crdt/get`), then kept in memory and replaced when the commit lands. Commits with counters of one installation are sent one at a time, under the installation's **counter lock** (held from stamping to the outcome; across tabs, see §19.7), so their `seq`s reach the server in order; after a failed commit the totals it touched are read again, since whether it landed may be unknown.
* **Removes.** `remove` reads the element's dots (`crdt/get`) and sends them: it removes the copies it saw. A transaction's own `add` of the element earlier in it is dropped instead.
* **Reads in a transaction** see its own operations, applied to the merged state in order.
* **Rebase.** On `stale_op` or `clock_skew` for a commit with `row` or `lww` operations, the class reads the server clock again (and restarts a clock that ran ahead), then re-runs the transaction, which stamps afresh; at most three times.

### 19.4 Reads

```
POST /v1/crdt/get   {fs, objects: [bytes], read_version?}                → {read_version, objects: [ObjState]}     (api.md §13.3)
POST /v1/crdt/range {fs, begin: bytes, end?: bytes, limit?, read_version?} → {read_version, objects: [ObjState], more}

ObjState = { object: bytes,
             row?: {hlc, device, alive, value},
             lww:  [{field, hlc, device, value}],
             ctr:  [{field, device, actor, seq, value}],
             set:  [{field, elem, dot, device, value}],
             version: bytes(10) }                 // versionstamp of the object's last change
```

* Both need fs `read`, and `range` pages like `/v1/kv/range`.
* The client opens every value and builds the merged row:
  * `lww` fields as stored
  * counters summed over their `(device, actor)` entries
  * sets as the elements with at least one dot
  * the row visible if its register is `alive`
* **Causality.** The client's clock observes the `hlc` of every `row` and `lww` register it reads, unless it is more than a minute ahead of its server-corrected clock (as for events; the server refuses `hlc`s further ahead than `crdt_max_skew_ms`, fs.md §3.4). So a write made after reading a value is stamped after it, and "last writer wins" follows causal order, not only the two installations' wall clocks, which agree only to within their offset estimates.
* **Inside a transaction,** reads of CRDT rows are **not** part of its read set: there is no conflict range for them. A transaction that reads a CRDT row and writes a transactional row is not serializable with respect to the CRDT row. That's by design: the CRDT row accepts every concurrent write.
* **The cache.** The class keeps the ObjStates it reads (`get`, `range`) in a cache per database: in memory, least recently used out (default 1,024 objects), and on the local store with their `checked` times (§9.3), so `cache` and `auto` reads (and offline ones) work after a restart. A commit of this instance with CRDT operations marks their objects stale. A state fetched while a commit marked its object stale stays stale.
* **Read modes.** A read takes one of three modes (default `auto`; per database, transaction, `get` or query):

  | Mode | Fresh entry (younger than `crdtCacheMs`, default 5 s) | Older entry | Not cached, or stale | Offline |
  |---|---|---|---|---|
  | `auto` | as cached | `/v1/crdt/versions` (api.md §13.3): unchanged → as cached; changed → `/v1/crdt/get` | `/v1/crdt/get` | cached entries however old; a miss is `offline` |
  | `cache` | as cached | as cached | `/v1/crdt/get` | cached entries; a miss is `offline` |
  | `server` | `/v1/crdt/get` | `/v1/crdt/get` | `/v1/crdt/get` | fails |

* **The queue in reads.** Every read overlays the operations this instance has queued (§19.7) on the state, in queue order, then the transaction's own. A row that only the queue writes reads from its queued operations, offline too (no `offline` error).
* **Queries.** In `auto` and `server`, queries run as in §6, fetching their rows as above. A `cache` query, or an `auto` one that finds the server unreachable, answers from the cached rows and the rows only the queue holds: predicates, order and limit are applied locally, pages follow the pk. Such a result may be incomplete.
* **`remove`** takes the dots of the state it reads in the transaction's mode. Offline without a cached state, it removes only what this instance's queue adds (§19.7).
* **The indexer** (§19.6) always reads with `server`.

### 19.5 Server state

The layout is keyspace.md §3.8: a row register (`co`), `lww` registers (`cw`), counter entries (`cn`), set dots (`cs`), the object's last change (`cv`) and a GC-candidate index by last change (`cd`).

**Garbage collection** (api.md §13.4):
* An object whose row register is `alive: false` and whose last change is older than the horizon is purged with all its entries.
* So is an object that has no row register and no change within the horizon. The class therefore always inserts a row (a `row` operation with `alive: true`) before writing its fields.
* An operation naming a purged object starts it afresh. A `row` or `lww` operation for it is older than the horizon and gets `stale_op` anyway.

### 19.6 Indexes

* **Kinds.** CRDT tables allow `fast`, `private`, `sealed` and `oblivious` indexes, never `unique` (so never `none`).
* **The indexer.** Writers don't maintain them, since the merged value is known only after the server merges. Instead:
  * **Change topic.** A CRDT table with indexes must declare `changes` (§12.7): `createIndex` refuses one without (`bad_value`). Every commit with operations on a row also appends a change event keyed by the pk; the class adds it.
  * **Indexer group.** The **indexer** is a `per_key` consumer group `"$index"` on that topic, starting at `earliest`, with up to 8 keys in flight, run by the owner (§9.2) like the scheduler. Tables sharing a change topic share the group. For each event it does one short transaction with the consume step:
    1. read the row's merged state
    2. read its `$ixrows` entry: the values it last indexed
    3. update every index that isn't `dropping` from the old values to the new ones (§5.5)
    4. write `$ixrows` (delete it when the row is gone or in no index), keeping only those indexes' values: those of dropped indexes go then
  * **Values of the wrong type.** The write already happened and can't be refused, so a row whose value doesn't fit an index's declared type is **left out of that index** (and has no value there in `$ixrows`). The class reports it as a warning.
  * An event for a table that no longer exists, or isn't active, is consumed and skipped. An indexer starts when the class opens with the table's indexes in the catalog; a table that gains its first index while an instance is open is indexed by that instance from its next open.
* **Backfill** (§8.2). A page of `/v1/crdt/range` from `built_to`; for each live row, the steps above for the building index only, **unless its `$ixrows` entry already holds a value for that index**: the indexer got there first and keeps it current. The `$ixrows` entries are in the page's read set, so an indexer commit on one of them re-runs the page. `built_to` is the last object of the page.
* **Freshness.** Indexes on CRDT tables are **eventually consistent**: they lag by the indexer's delay, and stop while no instance runs it. Queries always re-check their predicates on the fetched merged rows, so a stale entry never returns a wrong row. A row changed very recently may be missing from a result until it is indexed, and results follow the index order of the last indexing.

### 19.7 Offline use

* **Entries.** CRDT writes go through a queue, online or not:
  * A transaction whose commit would hold CRDT operations only is **one entry**, sent whole in one commit: no writes, clears, appends, consume steps or file operations, and nothing in its read set but the catalog records of its tables. Its catalog check moves to the send. `{queue: false}` (or `DbOptions.crdtQueue: false`) commits it at once instead.
  * A call on a CRDT `Table` (`insert`, `patch`, `incr`, `add`, `remove`, `delete`) is a **single** entry.
  * A write resolves once its entry is stored; with `{wait: true}` (on the transaction, or `db.table(name, {wait: true})`), once it is committed. `tx.after` runs once queued.
  * Any other transaction with CRDT operations commits directly, after the queue is **flushed**, so this instance's commits stay in order. Offline that flush, and so the transaction, fails.
* **Stamping.** A queued `row` or `lww` operation takes its `hlc` when queued: the time of the edit. A counter keeps its delta; its `seq` and total are stamped at send (§19.3). A `rem` keeps the dots seen when queued, plus, at send, the dots the server gave (`set_dots`) to this queue's earlier `add`s of the element.
* **Batches.** The queue sends its entries in order, packed into as few commits as `max_commit_ops` and `max_commit_bytes` allow. Within a run of single entries, operations are coalesced per row: the last `lww` of a field wins, counter deltas add up, a `rem` cancels the earlier `add`s of its element. Whole entries are never split or coalesced. A batch stops before an entry that removes an element an earlier entry of the batch adds (outside one run of singles), since that dot exists only once the earlier commit is in.
* **Sending.** One sender per instance, a short delay (`crdtBatchMs`, default 10 ms) after a write. The table of each row is read by name at send and must have the queued table's id; otherwise its operations are dropped with a warning. The change events (§12.7) are appended in the same commit.
  * A network error or `commit_unknown`: the **same** commit, with the same `commit_id` (api.md §6), again after a backoff (100 ms to 30 s; at once on `flush()` or the browser's `online` event). The actor's counter lock (§19.3) stays held meanwhile.
  * `conflict` (a catalog record changed): build the batch again.
  * `stale_op` / `clock_skew`: the rebase below, then build again (at most 3 times).
  * `too_large`: half the batch; a single entry too large fails. An entry too large on its own is refused when queued (`too_large`).
  * Any other error fails the batch's entries: their waits reject, `onSync` reports them, and they leave the queue.
* **Store.** Entries live in a `QueueStore` (`load`, `put`, `remove`): in memory by default, on the local store (§9.3) with `DbOptions.local`. An entry is stored before its write resolves and removed once committed or failed.
  * **The commit in flight.** A batch's commit is built in long mode, so its catalog reads are `expect`s and it carries no read version: it stays valid however long it waits. Before its first send it is stored (`putInflight`: the commit and its entry ids). At the next start, a stored commit is sent first, **as it was**, with the same `commit_id`, until its outcome is known: committed, its entries are done; refused, it never applied, and its entries are built again. The installation's counter lock is taken at load and held meanwhile, so no later counter commit of the installation reaches the server first (its `seq` would make this one's ignored).
  * **Counter totals are never stored.** The server's entry for the installation is the truth, read when a send needs it. A stored total, restored from a backup or copied with the store, would be sent with a newer `seq` and roll the counter back; a resent commit can't double-count, since a `seq` that isn't newer is ignored.
  * **Tabs.** With Web Locks and a store that tabs share, only the owner (§9.2) sends. Every tab stores its entries and overlays the queue it has loaded. Over the `BroadcastChannel` `zen/db/<fs>/<ns>/queue`, a tab that queues posts `queued` (the tabs reload the store), `flush()` in a tab that doesn't own posts `flush`, and the owner posts `sync {online, sent?, failed?}`, which settles the other tabs' writes. A new owner reloads the store and sends the commit the last owner had in flight. Without Web Locks every instance sends, so a store must not be shared then.
  * **The counter lock across tabs.** The installation's tabs share its actor, so its counter commits must not interleave across tabs either. With Web Locks, the lock (§19.3) is also the Web Lock `zen/actor/<actor hex>`, held from stamping to the commit's outcome. A tab can't tell whether another took the lock since it last held it (a message saying so can arrive after the next tab already holds it), so it forgets its totals on taking the lock and reads them from the server: one `crdt/get` per counter commit. Each tab also has a clock of its own, so it observes the `seq` of the entries it reads (its actor's) before stamping: a `seq` not newer than the stored one would be ignored as a re-send.
* **API.** `db.crdt`: `pending` (entries), `online` (the last attempt reached the server), `flush()` (resolves once the queue is empty; rejects `offline` at the next failed attempt), `onSync(fn)` (after each batch, and on going offline or online).
* **Clock.** It uses one HLC per session, the M4 tree clock.
* **Old operations.** A `row` or `lww` operation older than the horizon gets `stale_op`, as does one whose timestamp collides with another session's (§19.3). The class reissues it with a fresh `hlc` (a rebase, fs.md §3.4), so the offline edit then wins over edits made since. That is the same rule as files, and it is documented to users. Counters, sets and removals never need a rebase.

### 19.8 Leakage

Beyond §15, the server sees, per CRDT row:
* which fields (by token) exist and change, when, and from which device
* the `hlc` of every write, which is wall-clock time to the millisecond
* deletes, through the plaintext `alive` flag
* for counters, how often each installation (`actor`) of each device changes each one (`seq`), and so how many installations a device has
* for sets, how many elements each field holds and when each is added or removed. Element tokens are per row, so equal elements in different rows aren't linkable.

### 19.9 Test vectors

Added to §17:
* `K_crdt`, field and element tokens
* kind-7 sealed values for each field type
* the encoding of each operation
* a merged `ObjState` from a fixed set of operations, with its client-side view

Property test: operations from three devices, applied in random orders, give the same merged state.

---

# Part E: Loro documents

## 20. Loro documents

A Loro document (a rich text, list, map or tree, DESIGN-3 §0) merges on the client. The server stores only sealed Loro updates and snapshots: it sees neither the content nor the structure of edits (DESIGN-4 §2.7).

### 20.1 Names and messages

* **Name.** A document has a text `name`, unique within its database.
* **Topic.** Its updates are messages (§10) on the topic `("zen", "loro", ns, name)`, one topic per document.
* **Message.** Type `zen.loro.update`, body the bytes of one Loro update (`export({mode: "update"})`, or several local updates merged). A body over `max_envelope_bytes` goes to parts (§10.3), with no `ttl`.
* **Snapshot.** The `$loro` row of the document (§11.5) holds a Loro snapshot and the offset of the last event it covers. It is absent until the first compaction. The row is one of two forms:
  * **Inline:** `{name, offset, snapshot}`, the snapshot's bytes in the row.
  * **A file:** `{name, offset, file}`, for a snapshot too large for a row (§20.5). `file` is `{tree, node, manifest, size}`: the zen-fs file holding the snapshot (`tree` and `node`, 16-byte ids), the SHA-256 of its version's sealed manifest (32 bytes), and the snapshot's length.
  * The row is sealed and authenticated like every row, so the hash binds it to one version of the file: a server can't pair the row with another version, an older one included, without the reader noticing.

### 20.2 Loading

A client builds the document in this order:
1. **Kept state** (`loro/<ns>`, key `d ‖ name`, §9.3), if any: the snapshot is imported, and the offset is where the log is read from. A document opens offline from it.
2. **The `$loro` row:** if its offset is newer than the kept one (or nothing is kept), its snapshot is imported and its offset taken. For a file row:
   1. The node's versions are read, and the one whose sealed manifest hashes to `manifest` is read whole (its length checked against `size`) and imported.
   2. When no version matches, the row is read again: a compaction may have replaced the file between the two reads. If it now names another version, back to 1.
   3. When it names the same missing version, the client warns and goes on without the snapshot: the tail is read from the kept offset, or from the start of the log. That is slower, but complete.
3. **The tail:** every event after the offset, read in order (`/v1/log/read`), each imported; the offset moves to each event read. A `retained` error here means an admin's forced trim passed the document's hold (§20.5): edits were lost. The client warns and reads on after `trimmedTo`.
4. **Live:** an `on` subscription after the offset (§11.2). Events at or before the offset are skipped, so a reconnection never imports twice (doing so would be harmless anyway).
5. **The outbox** (below) is imported too: its updates may be newer than the kept snapshot.

Steps 2–4 need the server. When it can't be reached, the document is ready from steps 1 and 5, and the client tries again with backoff.

Importing in any order gives the same document: Loro holds an update whose dependencies are missing until they arrive, and ignores one it already has.

### 20.3 Local edits and the outbox

* **The outbox.** Each local update (`subscribeLocalUpdates`) is stored as an outbox record (`o ‖ lp(name) ‖ u64 BE ms ‖ 4 random bytes`) before it is sent.
* **Sending.** The updates are gathered for a short time (default 50 ms), merged into one update when they merge without missing dependencies (otherwise sent one by one), and emitted in one transaction. Their records are then deleted.
* **Resends are safe.** A crash or a lost reply between the commit and the delete sends them again at the next try or open; receivers ignore what they already have.
* **Tabs.** Every tab (and installation) sends its own outbox. A tab loading a document also takes over the outbox records it finds, so an edit a closed tab left unsent goes out; two tabs sending one record is harmless.
* **No local store.** Without one, the outbox is in memory: unsent edits are lost when the document is closed (`flush()` first).

### 20.4 Kept state

The snapshot and the offset of the last imported event are written to `d ‖ name` behind the edits and imports (default 500 ms) and at close. A crash loses at most that interval of kept state; the tail read brings it back. Two tabs may write it in turn: either record is a valid starting point.

### 20.5 Compaction

* **Who.** The owner (§9.2) of each database where the document is open. Without Web Locks every instance owns, which is still safe.
* **When.** After `N` events (default 100) or `M` bytes of update bodies (default 1 MiB) imported since the `$loro` row's offset, and on an explicit `compact()`.
* **How.** One transaction reads the `$loro` row and, only if its offset is older than the client's, writes the row at the client's offset. The offset only moves forward, so two compacting clients need no leader: one conflicts, re-runs and finds nothing to do (or writes again, with what it reads in the re-run).
* **Inline or a file.** A snapshot of at most half of `max_commit_bytes` is written inline. A larger one, or an inline write that fails `too_large`, goes to a file:
  * **Which file.** The row's file's tree and node when it has one. Otherwise a new tree of the document's own, with a node created at its root under the name `snapshot`.
  * **The upload** is made before the transaction (fs.md §4.1), under an upload session when the server has `upload_sessions`, so a slow upload outlives the grace period. The session is closed after the transaction, whether it wrote or not: an upload that wasn't written is released one grace period later.
  * **The transaction** carries, besides the row `{name, offset, file}`, the node's `create` (for a new node) and the file's `write`, replacing the node's current versions as read in that run. So the node keeps one version at a time.
  * **Removed nodes.** When a file row is replaced by an inline one, the same transaction removes the file's node (to `TRASH`, fs.md §6). When the row read in the transaction names a node other than the one this client uploaded to (two clients made a document's first file at once, and the other committed first), the transaction removes that node and writes its own.
  * A client from before file rows loads a file row from its kept offset or the whole log, which is correct. If it compacts inline over a file row, the file's node stays behind: harmless, but its storage is not released.
* **Why it is complete.** Every event up to the offset was imported, in order, before the snapshot was exported. A snapshot holding more (local edits not yet emitted) is harmless: they arrive again as events.
* **Too large.** Only a snapshot larger than one file holds (fs.md §4.1) is too large. It keeps the old row; the client warns once and stops compacting that document, and `compact()` fails with `too_large`.
* **The hold.** The document's updates are the only copy of the edits its snapshot doesn't cover, so a retention hold (api.md §7.3, name `"zen/loro/hold"` padded with zeros to 16 bytes) keeps them:
  * Each outbox send (§20.3) carries the hold at offset zero, holding every event, until the client knows a `$loro` row.
  * The compaction transaction that writes the row at offset S moves the hold to S. Events up to S may then go under the topic's retention rule.
  * A document whose compaction stopped (`too_large`) keeps its hold where it is, so its topic grows past the retention cap. Keeping the edits comes first.

### 20.6 Leakage

Beyond §15, the server sees each document's topic, when and how often it is edited, from which devices, and the sizes of its updates and snapshots (the `$loro` row is not padded, §4.3). It sees neither the name, nor the content, nor what an edit did.

For a snapshot in a file, the server also sees the file's tree, its size and chunk lengths (as for any file, fs.md §10), and that one commit carries both the row and the file's write. The size was visible in an inline row already. The tree id links the document's compactions, which the row's key linked already.

