# Git over zen-serve

Git repositories kept in an encrypted fs, reached by stock git through a remote helper: `git clone zen://<host>/<fs>/<repo>`. The server stores packs and refs sealed, and never sees names, refs, oids or contents. The design is [spec/git.md](../spec/git.md). Milestone 10 built it ([MILESTONE-10.md](MILESTONE-10.md), its Outcome).

This page covers the three ways in (below): `git-remote-zen` (§1–§3), the local server `zen-git serve` (§6), which serves the same repos to stock git over SSH and HTTP on the machine, and the relayed service `zen-git relay` (§7), which serves them to teammates' stock git through the zen-serve server. Then the repack worker and the public mirror (§4, §5), the costs (§8), what isn't supported (§9) and troubleshooting (§10).

## Which way in

| | `git-remote-zen` (§1–§3) | `zen-git serve`, the local server (§6) | `zen-git relay`, the relayed service (§7) |
|---|---|---|---|
| **URL** | `zen://<host>/<fs>/<repo>` | `ssh://git@127.0.0.1:2422/<fs>/<repo>.git`, `http://127.0.0.1:2480/<fs>/<repo>.git` | `ssh://git@<host>:<port>/<fs>/<repo>.git` |
| **For** | a member's own git | tools on a member's machine that can't run a remote helper: IDEs, containers, scripts | teammates' stock git anywhere |
| **They install** | `@zen/git`, and a device in its vault | the same, on that machine; then an SSH key in `authorized_keys`, or a token | nothing: an SSH key, signed into the fs (`zen-git key add`) |
| **Plaintext lives on** | the member's machine: its clones and the mirror (§3) | the same machine: the mirrors, which it shares with the helper | every machine that runs a handler: its mirrors |
| **Who else must be trusted** | nobody | everything on that machine that can reach the loopback ports with a listed key or a token | the handler machines, with every repo they serve, and every member with fs `read`, who can read the service's host keys (§7.4) |
| **The server sees** | the sizes and times of pushes, fetches and repacks, which device pushed, and how many repos an fs has, never names, refs, oids or contents (git.md §11) | the same | the same, plus each SSH connection's endpoints, timing and byte counts; the SSH session itself is encrypted end to end to the handler |
| **Protocols** | git runs `upload-pack` and `receive-pack` locally, on the mirror; the zen client talks HTTPS to the server | SSH (our SSH engine) and smart HTTP (`git http-backend`), both on loopback | SSH (our SSH engine), relayed blind by the server |
| **Rights** | the device's fs grants | the device's fs grants, for every key and token | each key's member's fs grants, checked before git runs |

**Post-quantum status** (spec/suites.md, "Post-quantum status"):
* **Everything stored** (packs, refs, the `git` database) is sealed with the fs's symmetric keys, which devices unwrap with X-Wing and FrodoKEM-976 (keys at rest). Identities and sign-in use Ed25519 + ML-DSA-65; the ACL and signed fs headers add SLH-DSA-SHAKE-128s.
* **To the server** (the helper, the local server and the handlers): TLS with `X25519MLKEM768` when the server terminates TLS itself and the client offers it, as Node does. A proxy in front that terminates TLS decides for itself.
* **SSH** (the local server and the relayed service): the key exchange is `mlkem768x25519-sha256` for OpenSSH 9.9 and later, `sntrup761x25519-sha512` for 9.0 to 9.8, and classical `curve25519-sha256` before that. Host keys: the hybrid `ssh-mldsa44-ed25519` for OpenSSH 10.6 and later that ask for it or pin it, else Ed25519. User keys: `ssh-mldsa44-ed25519` keys (OpenSSH 10.6's `ssh-keygen -t mldsa44-ed25519`) are hybrid, Ed25519 and RSA keys classical. A classical key only matters to an attacker with a quantum computer at the time of the login, not to one recording traffic.
* **The local server's HTTP** is plain HTTP on loopback: nothing leaves the machine.

## 1. Setting up

### 1.1 Once per fs (an admin)

1. **A device keyslot per member's device.** The helper unlocks the fs with the device in its vault, never with a passphrase (git.md §1). An admin adds each device's slot: `fs.addDevice(devicePublic)` (CLIENT.md, keyslots).
2. **The topic grants** (git.md §10). A push emits an event to `("git", repo, "pushes")`, which needs `append` there. Only an admin changes the ACL, so they grant it once per fs:
   ```
   zen-git setup zen://<host>/<fs> --device admin-device.json
   ```
   * It grants `append` on the topic prefix `("git")` to every member with fs `write`, and `read` and `consume` to every member with fs `read`.
   * It also grants `read` and `consume` on `("zen", "db", "git", "sched")` to every member with fs `write`: the scheduler's lease, which the repack worker (§4) needs for its delayed gc.
   * And `consume` on `("svc", "git")` to every member with fs `write`, so any writer can run a handler of the relayed service (§7).
   * It unlocks the fs with the admin's device slot, or with `ZEN_PASSPHRASE` if set.
   * Running it again adds only what is missing. Run it again after adding members.

### 1.2 Once per machine (each member)

1. Install `@zen/git`. It puts three programs on `PATH`: `git-remote-zen`, `git-remote-zen+http` (the same program; git runs `git-remote-<scheme>`) and `zen-git`.
2. Put the device in the vault:
   ```
   zen-git login --server https://<host> --device my-device.json
   ```
   * The vault is `$ZEN_GIT_VAULT`, or else `~/.config/zen-git/vault` (`$XDG_CONFIG_HOME`). It is sealed under a key kept beside it (the device layer, CLIENT.md).
   * The device file can then go: the vault keeps the device and the session.
   * The helper never prompts. Git may run it with no terminal, so a vault with no device is an error naming `zen-git login`.

## 2. Using it

```
git clone zen://<host>/<fs>/<repo>            # over HTTPS
git clone zen+http://localhost:8080/1/<repo>  # plain HTTP: a local server, tests
git push origin main
```

* `<fs>` is the fs id in decimal. A repo name is 1 to 100 of `[A-Za-z0-9._-]`, not starting with `.`; a trailing `.git` is ignored.
* **A first push creates the repo**, with HEAD at the first branch it pushes. `zen-git head <url> <branch>` changes HEAD later.
* **What works** (with git 2.43 and 2.56):
  * clone, fetch and push, with `--force`, `--force-with-lease` and `--atomic`
  * deletes, light and annotated tags
  * shallow clones (`--depth`) and partial clones (`--filter=blob:none`)
  * sha1 and sha256 repos
* **Concurrent pushes:** of two pushes to one branch, exactly one wins. The other is refused as a non-fast-forward (`fetch first`), and a `pull --rebase` and push then works. Pushes to different branches both land.
* **Rights:** fs `read` to clone and fetch, fs `write` to push. A push without `write` is refused (`zen: push refused: forbidden: no write right on this fs`), with nothing changed. A grant covers the whole fs, so a repo with its own readers or writers lives in an fs of its own. Branch protection is cooperative only (TECH_DEBT TD-GIT-REF-POLICY).
* **CI:** a consumer of `("git", repo, "pushes")` (`db.consume`) gets one event per push, written in the push's own transaction (git.md §4):
  ```
  {1: repo, 2: device, 3: [{1: ref, 2: old oid | null, 3: new oid | null}], 4: pack hash | null, 5: seq}
  ```
  It opens the `git` database with the helper's schema: `SCHEMA` and `MIGRATIONS` in `packages/git/src/signin.ts` (as `packages/git/test/git.test.ts` does).

## 3. The mirror

The helper keeps one bare **mirror** per repo, at `~/.cache/zen-git/<host>/<fs>/<repo>.git` (`$XDG_CACHE_HOME`). Every clone of that repo on the machine shares it (git.md §6).
* Before each fetch or push, the helper syncs it from zen: the packs it lacks, then the refs. Then it runs git's own `upload-pack` or `receive-pack` on it. So shallow clones, partial clones and git's own push checks all work.
* **A push** goes through the mirror's `pre-receive` hook. The hook cuts the push's pack and writes it with the refs' compare-and-set in one transaction (git.md §4).
* **The mirror holds the repo's full plaintext history,** as a clone does. Use disk encryption.
* **It can be deleted** at any time: the next fetch rebuilds it from zen. It is also rebuilt by itself when zen's repo was recreated (another tree) or its object format differs.
* **Don't push into the mirror's directory directly.** Its hook refuses a push not made through the helper.
* **Locking:** a sync and a push hold `<repo>.git.lock/`, a directory holding the holder's pid. A lock whose pid is gone is taken over.

## 4. Repacking: `zen-git worker`

Every push adds one pack. Many packs make clones and syncs slower, so past 16 live packs a push asks for a repack (git.md §9), and a **worker** rolls the newest packs up into one.

```
zen-git worker zen://<host>/<fs> [--grace 24h] [--publish <repo>=<dir>]...
```

* **One per fs,** on an always-on machine, run by a member with fs `write` (its vault, as for the helper). It serves every repo of the fs, including repos created later. A second worker waits: the job is one consumer group with one lease.
* **What it does:** it rolls up the newest packs geometrically (as `git repack --geometric=2`), from those packs alone, in a temporary directory. Then one transaction marks them replaced and adds the new pack. Their files are deleted after `--grace` (24 h by default), so fetches that listed them before still finish.
* **It prints** one line per repack (`repo: 17 packs → 1, 0.07 MB, 0.27 s; 1 live`), per gc and per publish, to stderr.
* **Stopping it** (SIGINT, SIGTERM) releases its lease. If it dies mid-repack, nothing changes, and the next worker repacks once the lease lapses (10 s).
* **Without a worker,** packs pile up. Pushes still work, and the mirrors repack their own copies, but a fresh clone downloads every pack, and each sync lists them all.
* **`zen-git repack zen://<host>/<fs>/<repo>`** rolls a repo up once, now, whatever its pack count.
* **A systemd user unit,** for example:
  ```
  # ~/.config/systemd/user/zen-git-worker.service
  [Service]
  ExecStart=/usr/bin/env zen-git worker zen://zen.example.com/1
  Restart=on-failure
  [Install]
  WantedBy=default.target
  ```
  Then `systemctl --user enable --now zen-git-worker`, and `loginctl enable-linger` so it runs while you are logged out.
* **A mirror that keeps up never downloads a roll-up:** it already has the rolled packs' objects (git.md §5).

## 5. A public mirror: `zen-git publish`

A repo meant to be public can be published as a plain directory for git's dumb HTTP protocol, which stock git clones with no git on the server (git.md §13):

```
zen-git publish zen://<host>/<fs>/<repo> <dir>   # writes <dir>/<repo>.git
git clone https://<host>/unencrypted/<path>/<repo>.git
```

* **Serving it:** put `<dir>` inside the server's `unencrypted_dir` (operations.md §9), which `/unencrypted` serves as plain files. Or upload it with `static push`, which **replaces the whole site**: push the site's other files with it.
* **Keeping it current:** `zen-git worker --publish <repo>=<dir>` publishes again after each push.
* **It is plaintext and public:** the whole history, every ref and its name. Publish only what is meant to be public.
* **Read only,** with no shallow or partial clones (dumb HTTP has none). Each publish writes one full pack, so a fetch from the copy downloads the whole pack again.

## 6. The local server: `zen-git serve`

For tools that can't run a remote helper (IDEs, containers, scripts with their own git), one process serves every repo of every fs the vault's device can open, over SSH and smart HTTP, on loopback (git.md §8.1):

```
zen-git serve zen://<host>                       # ssh 127.0.0.1:2422, http 127.0.0.1:2480
git clone ssh://git@127.0.0.1:2422/<fs>/<repo>.git
git clone http://127.0.0.1:2480/<fs>/<repo>.git
```

* **What it is:** the helper's mirrors and hook (§3), behind a server. A push through it is the same zen transaction, and a clone through `git-remote-zen` on the same machine shares its mirrors.
* **Options:** `--ssh ADDR:PORT` and `--http ADDR:PORT` (`off` turns one off; port 0 picks a free port), and `--allow-host NAME` for HTTP's `Host` check. It prints `ssh …` and `http …` once it listens. SIGINT or SIGTERM lets pushes in flight finish (up to 30 s), then stops.
* **Its files,** in `~/.config/zen-git/serve/` (`$XDG_CONFIG_HOME`), mode 0600:
  * `ssh_host_mldsa44-ed25519_key` and `ssh_host_ed25519_key`, made on first start, each with its `.pub`.
  * `authorized_keys`, which you write (below).
  * `tokens`, the HTTP tokens' hashes.
* **SSH keys:** put your public keys in `authorized_keys`, in OpenSSH's format:
  ```
  cat ~/.ssh/id_ed25519.pub >> ~/.config/zen-git/serve/authorized_keys
  ```
  It is read at each login, so a key added while the server runs works at once. Without the file every key is refused (the server says where it goes). Ed25519, RSA and `ssh-mldsa44-ed25519` keys work; the user name is ignored.
* **Host keys:** the server holds the post-quantum hybrid and an Ed25519 key, and offers both. OpenSSH before 10.6 takes the Ed25519 one; 10.6 and later take the hybrid when `known_hosts` lists only its line. To trust it before the first connection:
  ```
  echo "[127.0.0.1]:2422 $(cat ~/.config/zen-git/serve/ssh_host_ed25519_key.pub)" >> ~/.ssh/known_hosts
  ```
* **`~/.ssh/config`,** so URLs can be short (`git clone zen-local:1/<repo>`):
  ```
  Host zen-local
    HostName 127.0.0.1
    Port 2422
    User git
  ```
  Git's own SSH sends `GIT_PROTOCOL`, so clones and fetches speak protocol v2.
* **HTTP tokens:** `zen-git token --url http://127.0.0.1:2480` makes a token, keeps its hash in `tokens`, and hands it to git's credential helper. With `credential.helper` set (`store`, `osxkeychain`, `manager`, `libsecret`), git then fetches and pushes without asking. Without `--url` it only prints the token, for a client configured by hand (any user name, the token as the password).
* **The `Host` check:** HTTP answers only requests for `localhost`, `127.0.0.1` or `[::1]` (421 otherwise), so a web page can't reach it through DNS rebinding. Add other names with `--allow-host`.
* **Containers:** with `--network host`, a container reaches `127.0.0.1` as the machine does. Otherwise, start the server on the bridge's address (`--http 172.17.0.1:2480`, `--allow-host host.docker.internal`), and know that every container on that bridge can then try tokens and keys.
* **New repos** pushed through the server are sha1. A sha256 repo is created by a first push through `git-remote-zen` (`git init --object-format=sha256`), and is then served either way.
* **Rights** are the device's: with fs `read` only, the server serves clones and refuses pushes.
* **Trust:** anything on the machine that reaches the ports with a listed key or a token can read every repo the device can, and push where it may write. The mirrors are plaintext on disk, as the helper's are: use disk encryption.
* **A systemd user unit:**
  ```
  # ~/.config/systemd/user/zen-git-serve.service
  [Service]
  ExecStart=/usr/bin/env zen-git serve zen://zen.example.com
  Restart=on-failure
  [Install]
  WantedBy=default.target
  ```
  `systemctl --user enable --now zen-git-serve`.
* **A launchd agent** (macOS), `~/Library/LaunchAgents/com.example.zen-git-serve.plist`:
  ```xml
  <?xml version="1.0" encoding="UTF-8"?>
  <!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
  <plist version="1.0"><dict>
    <key>Label</key><string>com.example.zen-git-serve</string>
    <key>ProgramArguments</key>
    <array><string>/usr/local/bin/zen-git</string><string>serve</string><string>zen://zen.example.com</string></array>
    <key>RunAtLoad</key><true/>
    <key>KeepAlive</key><true/>
  </dict></plist>
  ```
  `launchctl load ~/Library/LaunchAgents/com.example.zen-git-serve.plist`.

## 7. The relayed service: `zen-git relay`

Teammates reach the fs's repos with stock git over SSH through the zen-serve server, with nothing installed: `git clone ssh://git@<host>:<port>/<fs>/<repo>.git` (git.md §8.2). The server relays the encrypted SSH session blind. A **handler**, `zen-git relay`, runs on a member's machine and serves it; run it on two machines or more, and when one dies another takes its connections over.

**Trust first:** every handler machine sees the plaintext of every repo it serves, the members' public keys, and who fetched and pushed what. Encryption ends there. Run handlers only on machines every member would trust with the code, as they would a git host.

### 7.1 Once per fs (an admin)

1. **The service,** a `[[service]]` table in `zen-serve.toml` (SVC.md): a `tcp` service on a port of its own, whose id is the topic id of `("svc", "git")` in the fs (`bytes.hex(fs.service('svc', 'git').id)`):
   ```toml
   [[service]]
   name = "git"
   fs = 1
   id = "…"             # the topic id of svc/git, hex
   mode = "tcp"
   listen = "0.0.0.0:2222"
   window = 16777216    # 16 MiB: large pushes run 2–2.5× faster than at 1 MiB (§8)
   resume = true        # handlers take over from each other
   idle_secs = 600      # git can be quiet for a while (counting objects)
   ```
2. **The grants:** `zen-git setup` (§1.1) also grants `consume` on `("svc", "git")` to every member with fs `write`, so any writer can run a handler. Run it again if it ran before this step.

### 7.2 Running a handler (a writer)

```
zen-git relay zen://<host>/<fs>          # prints "ready svc/git" once it serves
```

* It signs in from the vault (§1.2) as its device, and serves until SIGINT or SIGTERM. Then the server hands its connections to another handler.
* `--service svc/<name>` serves another service path; `--lease-ttl 5s` is how long a takeover waits after a handler dies (the default).
* Its member needs fs `write`: it pushes for the members it serves, as its own device. The push's event names it (`device`) and the member (field 6), so CI sees both.
* The first handler makes the service's **host keys** (a post-quantum hybrid and an Ed25519 key) and keeps them in the fs. Every handler serves the same ones.
* Its mirrors are its user's, shared with the helper and `zen-git serve` on that machine (§3).
* A systemd user unit, as for `zen-git serve` (§6), with `ExecStart=/usr/bin/env zen-git relay zen://zen.example.com/1`. Start it on two machines.

### 7.3 Keys (each member)

A member's SSH key logs in when the member signed it, is still in the ACL, and has fs `read`. A writer adds their own:

```
zen-git key add zen://<host>/<fs> ~/.ssh/id_ed25519.pub --device my-device.json
```

* The signature is made with the member's identity, from their device file (as `zen-git setup` reads it). Nobody can add a key in another member's name.
* A member with fs `read` only can't write the table. They sign into a file, and a writer imports it:
  ```
  zen-git key add zen://<host>/<fs> ~/.ssh/id_ed25519.pub --device my-device.json --out carol.key
  zen-git key import zen://<host>/<fs> carol.key      # by a writer
  ```
* `zen-git key list zen://<host>/<fs>` lists the keys (fingerprint, member, key), and `zen-git key remove zen://<host>/<fs> SHA256:…` removes one, refused from the next login on.
* A member removed from the ACL is refused at once: each login checks the signed ACL's head. Rights are checked again at each command: `git-upload-pack` needs fs `read`, `git-receive-pack` fs `write`.
* Ed25519, RSA and `ssh-mldsa44-ed25519` keys (OpenSSH 10.6 and later) work. The user name is ignored; `git@` by convention.

### 7.4 Using it

* **`known_hosts`:** a handler prints the service's host keys when it starts (`zen-git relay: host ssh-ed25519 AAAA…`, on standard error). Whoever runs it hands the lines to the members, who pin them once:
  ```
  echo "[<host>]:2222 ssh-ed25519 AAAA…" >> ~/.ssh/known_hosts
  ```
  OpenSSH before 10.6 takes the Ed25519 key, 10.6 and later the hybrid. Every handler serves the same keys, so the line stays right across takeovers.
* **URLs:** `ssh://git@<host>:2222/<fs>/<repo>.git`, or with a `Host` entry in `~/.ssh/config` (as in §6) `<alias>:<fs>/<repo>`. Git's SSH sends `GIT_PROTOCOL`, so fetches speak protocol v2.
* **New repos** pushed through the service are sha1, as through `zen-git serve`.
* **A handler that dies mid-command:** the command in flight fails with `zen: the git service's handler changed mid-command; run it again`. Run it again: the SSH connection's next command goes to the new handler. A push cut off this way either landed in zen or didn't; the next fetch or push shows which.
* **Host keys and readers:** the host keys are in the fs, readable by every member with fs `read`. A reader who could also redirect the TCP connection (with the server's operator) could pose as the service. Members who don't trust every reader use `git-remote-zen` or `zen-git serve`.

## 8. Costs

Measured by `packages/git/test/bench.test.ts` on a release zen-serve on the same machine (4 cores), against plain git to a local bare repo ([STATS.md](STATS.md) §5.8, with CI's runner too). The medians of two runs of three:

| | This repository (651 commits, a 4.6 MB pack): push / clone / fetch | A synthetic repo (2,000 commits, an 89 MB pack): push / clone / fetch |
|---|---|---|
| plain git, `file://` | 0.4 / 0.4 / 0.03 s | 1.5–1.7 / 1.7–1.8 / 0.03 s |
| `git-remote-zen` | 1.9–2.1 / 1.2–1.3 / 0.4 s | 6.3–7.1 / 4.0–4.5 / 0.4 s |
| `zen-git serve`, SSH | 1.7–2.1 / 0.6–0.7 / 0.2 s | 7.1–8.3 / 1.8–2.1 / 0.2 s |
| `zen-git serve`, HTTP | 1.7–2.0 / 0.5–0.6 / 0.1 s | 5.6–6.3 / 1.6–1.8 / 0.1 s |
| `zen-git relay` | 3.0–3.1 / 0.9–1.0 / 0.4 s | 30–38 / 7.0–7.9 / 0.4 s |

(The fetch is of 10 new commits. Clones through the local server and the relay find their mirror synced already; a `git-remote-zen` clone starts from another member's empty cache.)

* **Each git command that reaches zen starts the helper**, Node with the client's wasm: about 0.4 s for a small fetch, and 90–120 MB peak. A push also starts the hook, a second process of the same kind (its sign-in resumes the vault's session), which grows to about 190 MB for an 89 MB pack.
* **The local server** peaks at about 110–145 MB. Its HTTP clone is near plain git's on the large repo; over SSH a clone takes 1.1–1.3 times its HTTP clone (the SSH engine runs in wasm).
* **The relayed service** runs every SSH step as a zen-db transaction through the server (STATS §5.5). Small fetches and pushes cost about what the helper's do. A large push is bound by the service's `window`: at 1 MiB each SSH channel's window is about 98 KB, and every window adjust waits on a commit, so the 89 MB push takes 34–44 s (about 2.5 MB/s); at the 16 MiB of §7.1's example it takes about 15 s (6 MB/s), and 16 s at 4 MiB. A step reads all the channel data it holds as the handler consumes it (svc.md §7.2), which made the larger window pay; before that, 16 MiB took 23 s. Each connection may then keep up to 16 MiB of unacked input in the server's store, not in memory: a handler peaked at 150–180 MB and zen-serve at 290–330 MB at every window tried. Push the largest histories with `git-remote-zen` (6–8 s). A handler peaks at about 130–190 MB.
* **Disk:** each mirror is about the size of a plain bare repo. The server stores about the pack's bytes per repo. Relayed connections' data is written to the server's store and cleared as it flows, so the embedded store's file keeps the freed pages: it grew 16 MB more than the helper's for this repository's push and clone, and 42 MB more for the large repo's. The space is reused later (spec/OPS.md §9).
* **zen-serve** grows to its page cache (`[storage] cache_bytes`, 256 MiB by default) plus about 130 MB under these runs.
* **The worker** keeps up with a push every 100 ms: about one repack per 16 pushes, each under a second or so, at 190–230 MiB peak (the debug server). The live packs stay within 1.15× of one full `git repack -a -d`.

## 9. Not supported

These are git.md §12 and TECH_DEBT TD-GIT-SCOPE:
* push options (`git push -o`) and signed pushes (`--signed`): git refuses them with a clear message
* Git LFS
* submodules as one unit (each is a repo of its own)
* symbolic refs other than HEAD, and changing HEAD by a push
* through `zen-git serve` and the relayed service: creating a sha256 repo (they create sha1), SSH user certificates
* through the relayed service: a command in flight when its handler changes (it fails; run it again), and rights finer than the fs's

**One case to know about:** a member with fs `read` only can't create the `git` database. Their clone of an fs where nobody has pushed yet fails until a writer's first push.

## 10. Troubleshooting

* **`zen: no device in the vault …`:** run `zen-git login`, or point `ZEN_GIT_VAULT` at the vault.
* **`zen: fs N: this device can't unlock it`:** an admin adds the device's keyslot (§1.1).
* **`zen: push refused: fetch first`:** someone pushed first. Fetch, then merge or rebase, and push again.
* **`zen: push refused: forbidden …`:** the fs has no `write` for this member, or `zen-git setup` hasn't been run for the topic.
* **`zen: pack … has gone (repacked)`:** a sync listed packs that a repack's gc then deleted, twice in a row. Run the command again.
* **`Permission denied (publickey)` from the local server:** the key isn't in `~/.config/zen-git/serve/authorized_keys` (§6).
* **`Permission denied (publickey)` from the relayed service:** the key isn't in `zen-git key list`, its member left the ACL or has no fs `read`, or its row's signature isn't its member's. A handler logs why (`login refused: SHA256:…: …`).
* **`zen: forbidden: receive-pack needs fs write` from the relayed service:** the key's member has fs `read` only.
* **`zen: the git service's handler changed mid-command; run it again`:** a handler stopped or died during the command (§7.4). Run it again.
* **A large push through the relayed service is slow:** check the service's `window` (16777216 in §7.1; at 1048576 a large push runs at about 2.5 MB/s, §8), or push it with `git-remote-zen`.
* **HTTP 401 from the local server:** no token was given, or it isn't in `tokens`: run `zen-git token --url …` again. **421:** the URL's host isn't `localhost`, `127.0.0.1` or a name given with `--allow-host`.
* **The live packs keep growing:** no worker runs for the fs (§4), or its member lacks the scheduler's grant (run `zen-git setup` again).
* **`ZEN_GIT_DEBUG=1`** prints the stack of an unexpected error. For the worker it also logs each failed repack attempt and each retried commit.
