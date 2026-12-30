# Milestone 11.1: the format-changing fixes (placeholder)

A placeholder added after milestone 10, at the user's word. It gathers the three open entries whose fixes change a stored format. Each is cheapest before anything is deployed, since no data needs migrating (suite 1 changes in place). It runs after [milestone 11.0](MILESTONE-11.0.md), at the user's word, and changes the ACL and header flows that 11.0 builds (sharing, member removal).

* **11.1.1, versions under the tree's integrity** (TD-FS-VERSIONS-INTEGRITY):
  * A leaf version 2 (fs.md §9.1) adds a version digest: a hash over the node's version records in dot order, each dot and the hash of its sealed manifest.
  * The server's `NodeState` carries what the client needs to compute it, or the replica computes it from the records it fetched.
  * `@zen/fs`'s `replica.ts` (`versionsOf`) and `@zen/client`'s `tree.ts` (`versions`) check fetched records against the leaf, with a `tree` rollback alarm on a mismatch.
  * New vectors (`spec/test-vectors/fs.json`), and an adversary test that freezes a version record.
* **11.1.2, the ACL past one value** (TD-ACL-VALUE):
  * **Proposed:** device certificates move out of `members` into the device registry (api.md §15.2), which already stores each certificate in a value of its own. The ACL names each device by its fingerprint (32 B instead of about 6.6 KB), so the admin's signature still decides membership, and a certificate is accepted only if its fingerprint is listed.
  * A first spike compares this with storing the ACL in parts, as zen-db's large rows do (zendb.md §4.2).
  * Either way, the server refuses an ACL past the store's limit with 413, not a storage error.
  * New ACL vectors; clients (zen-client, zen-wasm, `packages/client`) and the server's acceptance follow.
* **11.1.3, the header past one value** (TD-HEADER-VALUE):
  * **Proposed:** device slots move beside the header as the FrodoKEM extras did (formats.md §12.2, api.md §4.4: stored apart, named by hash in the sealed header, reconciled on `header/put`, returned by `header/get {fs, device}`). The header keeps only the slot hashes, so it fits the format's 256 slots with room for the epoch chain.
  * New header vectors, and an fs of 256 device slots on FoundationDB.
* **11.1.4, measurements and the outcome:**
  * the sizes and costs before and after (STATS)
  * FDB tests at the new limits
  * TECH_DEBT marked
  * this file's outcome
* **Each step's spike, tests and negative controls are planned when it starts.** The order above is a proposal.

**Defaults chosen (overridable):**
* **11.1 comes after 11.0** (the user's choice).
* **Certificates leave the ACL**, and slots leave the header, rather than storing either in parts. Each step's spike confirms it.
* **Filing goes straight to main, with `[skip ci]`:** the user's word, for text-only commits.
