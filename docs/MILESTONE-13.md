# Milestone 13: the open tech debt and the later items, prioritized (placeholder)

A placeholder added after milestone 10, at the user's word: milestone 13 is spec/TECH_DEBT.md's open entries (54 on main at 4e0b42f) and [DESIGN-3 §6](DESIGN-3.md) item 7's "later" items, prioritized. It comes after milestones 11 and 12 unless the user moves it.

* **Feature:** milestone 13 resolves spec/TECH_DEBT.md's open entries and DESIGN-3 §6 item 7's "later" items, in the order below. Each entry is resolved, or closed with a reason, by a sub-step of its own, and is then marked in TECH_DEBT.md. The order is a proposal: the user reorders it when the milestone starts, and anything can be pulled into an earlier milestone.
* **Priority 1, limits and gaps a real deployment hits:**
  1. **`TD-ACL-VALUE` and `TD-HEADER-VALUE`:** on FoundationDB the ACL and the fs header are each one value of at most 100,000 B, which fits about 12 devices with certificates in the ACL, and about 64 signed slots in a header. Past that, commits fail. Milestone 11's sharing and member removal lean on both, so they may move into 11.
  2. **`TD-FS-VERSIONS-INTEGRITY`:** the tree state doesn't commit to a node's version records. The fix is a format change, which is cheapest before any deployment.
  3. **`TD-FS-GC-BACKLOG`** (released content kept and counted for the grace; disk images can fill a disk) and **`TD-STORE-COMPACTION`** (the redb file never shrinks).
  4. **`TD-FS-HEADER-SELF-SLOT`** (members can't add their own passkey or password slot) and **`TD-AUTH-INVITES`** (no invites, no self-service onboarding).
  5. **`TD-AUTH-LIMITER-CLUSTER`:** the failed-sign-in limiter is per node.
  6. **`TD-TLS-ACME` and `TD-SVC-ACME`:** reloading certificates without a restart first, then ACME.
  7. **CI health:**
     * `TD-TEST-OPEN-FAILURES`, the one-off CI failures
     * `TD-CI-UBUNTU-2604`, the move to Ubuntu 26.04
     * the kanban race's proposed `racing` patch (PR #84) and the harness's port-race patch (PR #88)
* **Priority 2, throughput and memory:**
  * `TD-SVC-THROUGHPUT`: the commit per step, the channel window at the default `window`, and TLS's 16 KiB per step
  * `TD-SW-THROUGHPUT`: the service worker at about a third of Node's read speed
  * `TD-INTEGRITY-SYNC-COST`: about two round trips per device per sync
  * `TD-MEMORY`: the standing list, including the git hook's and helper's growth with a large pack
  * the broker's: `TD-SCHED-HOTSPOT`, `TD-CONSUME-CLAIM-WAKE`, `TD-CONSUME-PUSH`, `TD-CONSUME-COMPETING`
  * `TD-SVC-CONNECT-BACKPRESSURE`
  * `TD-FS-CDC-HUGE` (about 196 GiB per CDC file) and `TD-FS-SPARSE` (no holes)
* **Priority 3, auth, crypto and operations polish:**
  * `TD-AUTH-SESSION-LIST`
  * `TD-AUTH-OPAQUE-SETUP-ROTATION` and `TD-AUTH-OPAQUE-VECTORS`
  * `TD-AUTH-MTLS-REVOCATION` and `TD-AUTH-MTLS-SUBJECT-MAPPING`
  * `TD-AUTH-WEBAUTHN-ATTESTATION` and `TD-AUTH-UNICODE-LOGIN`
  * `TD-TLS-RING-X25519`
  * `TD-SVC-INBOX-ROTATION` and `TD-SVC-TLS-HANDSHAKE-RESUME`
  * `TD-SAGA-HOOKS` and `TD-DB-SHAREDWORKER`
  * `TD-SVC-SSH-PQ-CI`
* **Priority 4, scope extensions and the later items:**
  * from item 7: a `fips` suite; ORAM, with `TD-DB-OBLIVIOUS-INDEX`; more server CRDT types
  * `TD-WITNESS`: a deployment decision, since someone independent has to run the witness
  * `TD-TLS-PROVIDER-AUDIT`: needs reviewers outside this work
  * `TD-GIT-SCOPE`, `TD-GIT-REF-POLICY`, `TD-SVC-SSH-SCOPE`, `TD-MAIL-SCOPE`
  * `TD-BLK-SNAPSHOTS` and `TD-BLK-SNAPSHOT-FILES`
  * `TD-SW-SCRIPTS` and `TD-SW-SESSION-HANDOVER`
* **Covered by other milestones, not here:**
  * **11:** `TD-AUTH-TOKEN-SCOPES`, `TD-LOG-RETENTION`, `TD-BROKER-SERVER-TIMERS`, `TD-CLIENT-WASM-OPT` (all named in its placeholder) and `TD-SW-IDENTITY` (the viewer for password and passkey sign-ins)
  * **12:** `TD-SVC-UDP`, if zen-net's data plane needs UDP through the relay
  * `TD-SVC-STATE-ROLLBACK` is already closed, apart from the checkpoint window.
* **The rest is planned when the milestone starts.**
