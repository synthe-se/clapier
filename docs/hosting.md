# Hosting clapier: clapier.synthe.se

The first community clapier: the server people's rabbits call home to
from their own houses, and the web app those people use. It runs on
Yuki (OVH, x86_64) as a user service of the `apps` user, behind the
host's Caddy. The server side (Caddy site, DNS, firewall, backups,
probes, the mailbox) is in the infrastructure repository
(`mailing-infra`, branch `clapier`, its `docs/runbooks.md`, "Clapier");
this page is the whole procedure, both repositories together.

**Status (2026-12-05): applied.** `clapier.synthe.se` runs as described
here, by invitation, with two rabbits on it (one of them with its line
inside TLS). This page is the procedure that put it there, and the one
to follow for another.

Day to day, from clapier's sources:

    just publish-hosted      # build, send, restart, check (step 5)
    just logs                # its journal, followed (`just logs yuki-apps -n 500` for the last lines)

LAME, which makes the rabbits' MP3s of what people send (a voice
recorded in a browser, an MP3 added to the library), runs through
`~/clapier/bin/clapier-lame` (the unit's `CLAPIER_LAME`): each sound a
transient service of the user's systemd that cannot open the database,
the keys or the secrets, writes only the folder of its two files, and
has no network. A crafted file that finds a fault in the decoder finds
it there.

`just publish-hosted` also sends the tribe's own files, when there are
any: what is under `garenne/overlay/common/vl/` here (choreographies in
`config/chor/`, sounds in `sound/`; the folder is not in git) is added
to the host's `overlay/common/vl/`, and nothing is removed there. Its
fourth argument names another folder.

## Before applying

- [ ] The outside review of both branches is done, and what it asked for
      is in them: `hosted` in `clapier` (the unit, `publish-hosted`, the
      backup script, this page), `clapier` in `mailing-infra` (the Caddy
      site, DNS, ufw, backups, probes, the runbook).
- [ ] `hosted` is merged into clapier's `main`, with whatever else must
      ship with it (the claim by token, `--hosted` not starting the UDP
      log listener, the capped fleet, being done on other branches), and
      `just check` passes on the result; `clapier` is merged into
      `mailing-infra`'s `main`, and `just lint` passes there.
- [ ] The local verification below is run again on the merged
      `main` (same steps, same results), and `cargo zigbuild` for
      `x86_64-unknown-linux-musl` still builds.
- [ ] The lapin image is the release meant for the rabbits (`lapin-0.2`
      or later), built in `nabgcc` from its tagged sources.
- [ ] On Yuki: nothing listens on 8383 or 4434 (step 2), and
      `just caddy-validate yuki` (in `mailing-infra`, merged) ends with
      `Valid configuration`: yuki's own Caddy build, with
      `caddy-ratelimit`, takes the whole configuration.
- [ ] The mailbox is wanted now or later (step 8), and its credential
      will be made on Yuki only; the voice now or later (step 9): it needs
      the `services` branch merged and `just apply yuki --tags base` (LAME,
      `python3-venv`).
- [ ] A quiet hour: `just apply --tags caddy` reloads Caddy for every
      site on Yuki.

## What runs where

```
browser ──HTTPS 443──▶ Caddy ──▶ 127.0.0.1:8383  clapier (apps, user unit)
rabbit  ──HTTP 80, /vl/* only─▶ Caddy ──┘        (other paths on 80: 308 to HTTPS)
rabbit  ──TLS 4434/tcp (lapin 0.2)──────────────▶ clapier's own TLS listener
```

- **Browsers** get HTTPS (Let's Encrypt, by Caddy). Clapier sends its own
  security headers (its CSP, `nosniff`, `no-referrer`); Caddy adds HSTS
  and `X-Robots-Tag: noindex` (the project is not announced yet).
- **Rabbits** cannot do TLS at boot. The boot asks `GET /vl/bc.jsp
  HTTP/1.0` with the server's name in `Host` and takes the body only if
  it starts `amber`: a redirect would be "not a bytecode". garenne
  fetches the same way (HTTP/1.0, `Connection: close`), and its line is
  `GET /vl/line HTTP/1.1` with `Connection: Upgrade`, `Upgrade:
  clapier/1`, held open (a keepalive every 50 s). So port 80 serves
  `/vl/*` as it is, the path untouched (`/vl/c/<token>/…` included), and
  redirects everything else.
- **The line over TLS** (lapin 0.2): the rabbit dials port 4434 on its
  server's name, and pins clapier's **line key** (`state/keys/line.pk8`),
  a raw public key no certificate from Caddy could stand for. That port
  is clapier's own, opened in the firewall, not proxied.
- **DNS: an A record only.** A person claims a rabbit from the same
  public address as the rabbit (`access::nearby`). Rabbits speak IPv4
  alone; a dual-stack browser reaching an AAAA would come over IPv6 and
  never match its rabbit.
- **Nothing of a LAN**: the rabbits' UDP log channel is off
  (`--pulse-port 0`): reachable from the internet it would let anyone move
  a rabbit's address and fake a button press, a claim's proof. No
  firewall rule opens 9999 (that channel) or 9998 (the control port
  clapier calls on a LAN). A rabbit's state is asked once a
  minute over its line only (`--poll-secs 60`; a hosted clapier never
  calls a household's address): orders go over the lines.

On the host (`/home/apps`):

```
clapier/bin/clapier            the server (static, x86_64 musl)
clapier/bin/clapier.previous   the one before the last publish (rollback)
clapier/bin/clapier-backup     what the backups take (db | keys), on stdout
clapier/garenne.bin            the rabbits' bytecode (adoption)
clapier/lapin.sim              the firmware image the setup page carries
clapier/mail.env.example       what goes into secrets/mail.env
clapier/secrets/mail.env       the JMAP settings and credential (0600, by hand)
clapier/overlay/               everything clapier keeps
clapier/overlay/state/clapier.db   accounts, households, rabbits' keys
clapier/overlay/state/keys/        line.pk8, bytecode.pk8: precious
.config/systemd/user/clapier.service   deploy/clapier-hosted.service
```

The unit (`deploy/clapier-hosted.service`): `--hosted --public-origin
https://clapier.synthe.se --advertise clapier.synthe.se --registration
invite --bind 127.0.0.1:8383 --line-tls 0.0.0.0:4434`, the overlay, the
garenne and lapin files, `--pulse-port 0 --poll-secs 60`; restart on
failure; `ProtectSystem=strict`, home read-only but the overlay, no
devices, no address family but IPv4, IPv6 and the local one, no new
privileges, no memory both writable and executable; half a core
(`CPUQuota=50%`), 512 MB and 16384 descriptors at most. Mail from
`secrets/mail.env`, the voice from `voice.env`, each read only when there;
the voice runs in a sandbox of its own (step 9). Registration is **by
invitation** until the project is announced: the admin invites people
from the web app.

## Before the first time (on the Mac)

- `cargo-zigbuild` and `zig` (Homebrew): the cross-build to
  `x86_64-unknown-linux-musl`, with `SQLX_OFFLINE=true`;
  `rustup target add x86_64-unknown-linux-musl`.
- `bun` (the web app), Docker running (garenne's toolchain image,
  `mtl-dev`).
- The lapin image, built in `nabgcc`: `cd lapin && ./build.sh`, then
  `cd tools/mkfirmware && cargo run --release -- ../../lapin/target/lapin-full.bin
  ../../lapin/target/lapin-full.sim`. `publish-hosted` takes
  `../nabgcc/lapin/target/lapin-full.sim` by default.
- The ssh alias `yuki-apps` (as for brin).

## The first time, in order

Every step says what should be seen; anything else, stop there.

1. **Review the infrastructure branch** (`mailing-infra`):
   `git log -p main..clapier`. It adds `roles/caddy/templates/sites/clapier.caddy.j2`,
   `clapier` in `caddy_sites`, the variables (`clapier_domain`,
   `clapier_address` 127.0.0.1:8383, `clapier_line_tls_port` 4434), ufw
   4434/tcp, the A record, two probes, three backup sources, LAME and
   `python3-venv` for the voice; the docs. Nothing changes for the host's
   other sites. Merge it
   into `main` when it reads right.

2. **Check the host** (as `apps` on Yuki): nothing listens on 8383 or
   4434: `ss -ltn '( sport = :8383 or sport = :4434 )'` prints only its
   header.

3. **DNS**: `just dns-check` shows one record added, `clapier A`
   with Yuki's IPv4 (`dns_ip.yuki_v4`) in synthe.se, nothing else; then `just
   dns-apply` (type `yes`). `dig +short clapier.synthe.se A` gives Yuki's
   address, `dig +short clapier.synthe.se AAAA` nothing.

4. **Firewall and Caddy**: first `just caddy-validate yuki`, which
   renders yuki's Caddyfile and sites.d as the branch would write them into
   a private directory on Yuki and validates them with Yuki's own Caddy
   build (its modules: caddy-ratelimit), changing nothing live; it ends
   with `Valid configuration`. Anything else: stop, nothing is applied.
   (On a Mac it cannot validate: the configuration names files only Yuki
   has.) Then `just check yuki --tags hardening,caddy`
   shows the ufw rule `4434/tcp clapier line over TLS`, the new file
   `/etc/caddy/sites.d/clapier.caddy`, and nothing in
   `/etc/caddy/Caddyfile` itself (any other change is not clapier's:
   look before going on); then
   `just apply yuki --tags hardening,caddy` (type `yuki`). Caddy gets
   its certificate at the first request: `curl -sI
   https://clapier.synthe.se/` answers `502` until clapier runs (the
   certificate is valid), and `curl -sI http://clapier.synthe.se/` a
   `308` to HTTPS.

5. **Clapier**: `just publish-hosted` in this repository (on `main` once
   this branch is merged; the arguments are positional:
   `just publish-hosted yuki-apps ../nabgcc/lapin/target/lapin-full.sim`).
   It builds the web app, garenne and the binary, sends them, restarts
   the unit, and ends with `active`, `ok` (`/health` through Caddy) and
   `http://clapier.synthe.se/vl/bc.jsp answers 404, no redirect` (404:
   no rabbit named itself; a 30x there means the Caddy site is not the
   one above). The journal at start says `adoption on: …/garenne.bin
   serves as bc.jsp for new rabbits` (`adoption off` means garenne.bin is
   missing: no new rabbit would get garenne) and `lapin: …/lapin.sim kept
   as lapin-0.2.bin`. If the unit is not `active`: `ssh yuki-apps journalctl
   --user -u clapier -n 50` says why (a sandbox line this systemd refuses
   is taken out of `deploy/clapier-hosted.service`, then publish again).

6. **The first account**: the code is in the journal:
   `ssh yuki-apps journalctl --user -u clapier | grep 'no account yet'`
   (or, as `debian`, `sudo journalctl _SYSTEMD_USER_UNIT=clapier.service`),
   `... the first one is made at https://clapier.synthe.se/ with the code
   xxxxx-xxxxx`. Open `https://clapier.synthe.se/`, choose a name, type the
   code, create the passkey (the phone or the computer keeps it), **keep
   the ten recovery codes** (in the password manager). That account is the
   clapier's admin. A wrong code makes nothing; the code serves until an
   account exists. Then open `https://clapier.synthe.se/wake`: step 1
   must show `clapier.synthe.se/vl` as the address a rabbit will be given
   (`--advertise`; without it the page would give the server's own private
   address, useless from a home), and name the lapin it carries (0.2).

7. **Backups and probes**: `just check yuki --tags vykar,hora`, then
   `just apply yuki --tags vykar,hora`. Only after step 5: the backup's
   dump calls `~/clapier/bin/clapier-backup`, and a failing dump aborts the
   whole nightly cycle, mail included. Then `just backup-now yuki` and
   `just restore-test yuki clapier-db`: `sqlite3 -readonly
   /var/tmp/restore-test/clapier-db/vykar-dumps/clapier.db 'pragma
   integrity_check'` says `ok`; `just restore-test yuki clapier-keys`,
   `tar tf …/vykar-dumps/keys.tar` lists `keys/line.pk8` and
   `keys/bytecode.pk8`; `just restore-clean yuki`. On the status page,
   `Clapier` and `Clapier (the rabbits' line over TLS)` are up.

8. **Mail** (it can come later; clapier runs without it):
   - the mailbox, from `mailing-infra`:
     `MAILINFRA_DOMAIN=synthe.se legacy/scripts/45-add-account.sh clapier`
     (its password into SOPS as `clapier-password`);
   - its credential, made by hand, kept on Yuki only: an **API key** of
     `clapier@synthe.se` (Stalwart: scoped to that account, revocable
     alone), or failing that an **app password** made at
     `https://mail.synthe.se/account` signed in as `clapier@synthe.se`;
   - into place, as `apps` on Yuki:
     `cp ~/clapier/mail.env.example ~/clapier/secrets/mail.env && chmod 600 ~/clapier/secrets/mail.env`,
     then fill in `CLAPIER_JMAP_TOKEN` (or the user and app password
     lines), `systemctl --user restart clapier`;
   - the journal then says `mail: through JMAP at https://mail.synthe.se,
     from clapier@synthe.se` and `accounts in …: passkeys, mail`. Check:
     add an e-mail address to the admin account in the web app; the
     confirmation mail arrives.
   With mail, every new account must give an address and prove it before
   claiming a rabbit; the admin is not asked.

9. **A voice from one rabbit to its partner** needs LAME on the host and
   nothing else: it comes with `just apply yuki --tags base`
   (`mailing-infra`'s `base_packages_extra`), clapier finds `lame` on its
   path at start and runs it as a separate program, under its own unit's
   protections. `/api/partners` says `"voice": true` to someone signed in;
   without LAME, partners send sounds of their library only
   (docs/partners.md). No `voice.env`, no Piper for this.

   **The voice that reads** (optional; it can come later, clapier runs
   without it, and the landing says "soon" of it meanwhile):
   the talking clock, "make it say" and the weather said. Piper 1.9.0
   (GPL-3.0-or-later, run as a separate program, never linked), the voices
   `fr_FR-siwis-medium` and `en_GB-cori-medium` (CC BY 4.0), LAME for the
   MP3 (LGPL, a separate program).
   - LAME and `python3-venv` on the host, from `mailing-infra`
     (`base_packages_extra`): `just check yuki --tags base`, then `just
     apply yuki --tags base`;
   - `just publish-voice` here: Piper in a venv at `~/clapier/voice/piper`
     (`pip install piper-tts==1.9.0`), the two voices in
     `~/clapier/voice/voices` (from Hugging Face, `rhasspy/piper-voices`),
     `~/clapier/voice/clapier-piper` (`deploy/clapier-piper`), one sentence
     said through it and made an MP3 as a check (`the voice speaks: …
     bytes`), then `~/clapier/voice.env` (`CLAPIER_PIPER` naming
     clapier-piper, `CLAPIER_VOICES`, `CLAPIER_LAME`) and a restart,
     `active`;
   - **Piper's own sandbox.** Clapier faces the internet and keeps every
     protection of its unit, `MemoryDenyWriteExecute` included, a seccomp
     filter every child inherits. Piper (Python, onnxruntime) is not proven
     under it, so it is never clapier's child: `clapier-piper` has the
     user's systemd run each sentence as a transient service of its own
     (`systemd-run --user --wait --pipe`), with its own limits: half a core,
     512 MB (Piper peaks at 175 MB for an hour said, 303 MB for 200
     characters), a minute at most, no network, nothing written but the
     overlay. Clapier stays at half a core and 512 MB;
   - **what to check on Yuki** (not provable on a Mac, which has no
     systemd): `publish-voice` warns if the `cpu` or `memory` controller is
     not delegated to the `apps` user's systemd (the limits would then not
     hold); its check sentence goes through `clapier-piper` as `apps`; then
     one sentence from clapier itself ("make it say" on a rabbit, or the
     next hour), which proves that clapier's sandbox lets it reach the user
     manager: during it, `systemctl --user list-units 'run-*'` shows the
     transient unit, and `journalctl --user -u clapier` shows no `piper
     failed` nor `piper wrote nothing`;
   - the journal says which languages the voice speaks (`a voice: fr,
     en`), or why it has none.
   Without `voice.env`, or with a clapier from before the services, the
   voice is simply absent: nothing else changes. To take it away: remove
   `voice.env`, restart.

10. **Invite**: in the web app, the admin makes an invitation to the
   clapier (a `/join#…` link, or sent by mail once mail works), opens it
   in another browser or profile, and makes a second account: the
   invitation is used up, the new account is in.

11. **A rabbit**: its server field is `clapier.synthe.se/vl` (the setup
    page gives it: `--advertise`). At its next start the boot fetches
    `http://clapier.synthe.se/vl/bc.jsp`; the journal says `🐰 adopted
    <mac>`, then `line up from <its public address>`; the owner claims
    it from the same home network (by its colours).

## Every later publish

`just publish-hosted`. The running binary is kept as
`bin/clapier.previous`; `secrets/mail.env` and the overlay are never
touched. A restart tells every line to call back spread over a minute.

## Rolling back

- **clapier**: `ssh yuki-apps 'cd ~/clapier/bin && mv clapier.previous
  clapier && systemctl --user restart clapier'`. A database migrated by a
  newer clapier stops an older one rather than being misread: then
  restore the backup taken before (below) or publish forward.
- **The whole service**: `ssh yuki-apps 'systemctl --user disable --now
  clapier'`; Caddy then answers 502, the rabbits keep calling with their
  backoff (up to five minutes apart).
- **The infrastructure**: revert the merge in `mailing-infra`, then
  `just apply yuki --tags hardening,caddy,vykar,hora` (the role removes a
  site only through `caddy_sites_absent`: add `clapier` there to remove
  the file), and remove the DNS record through `dns_absent` + `just
  dns-apply`.
- **Restoring the database**: stop clapier, put the restored
  `clapier.db` in `overlay/state/` (remove `clapier.db-wal` and
  `clapier.db-shm` beside it), start it: it checks the copy and migrates
  it if older. **The keys**: put `keys/` back in `overlay/state/` (mode
  600, owner `apps`) before the first start on a new host, or every rabbit
  that pinned the line key is stranded.

## Backups

- `clapier-db`: `clapier --backup` (VACUUM INTO, then `integrity_check`;
  never the live file), run by `clapier-backup db` **as `apps`** (a root
  SQLite connection could leave root-owned `-wal`/`-shm` files) and
  streamed to vykar. Seven days: what a person deletes leaves the backups
  within a week.
- `clapier-keys`: `state/keys/` as a tar, kept as long as anything.
- `clapier-files`: the overlay but `state/` (households' sounds and
  images, rabbits' folders, the tribe's files). Seven days.

## Limits in front of clapier

Caddy's rate limits sit above clapier's own (sign-in,
registration, recovery, claims) and only stop floods; a 429 carries
`Retry-After`, which the line obeys. A household shares one address, and
a carrier's NAT may share it between households:

Every limit is keyed on the client's address alone (IPv6 by its /64),
never on what the client writes: caddy-ratelimit gives every new key a
ring of slots, with no cap on keys, so a key built from `m=` or a cookie
would let random values fill Caddy's memory and take every site of the
host down. Per rabbit and per session the limits are clapier's own, where
the key is proven (sign-in, registration, recovery and claims per address
and per login, the frames a line may send, `--max-lines`). One address can
carry dozens of rabbits (a collector) or hundreds of homes (a carrier's
shared IPv4, CGNAT); the template's header has the whole sizing. Short
windows keep each address's ring at 2 to 3 KB.

| what (per address) | limit | why |
|---|---|---|
| `/vl/*`, ports 80 and 443 together | 120 every 2 s | a start is 3 to 5 requests (bc.jsp, the line, a sound), then one per sound, choreography or image; 50 rabbits starting together after a power cut stay under it, 500 behind one CGNAT address coming back over a minute ask about 40 a second |
| `/vl/line` | 60 every 2 s | a restart's BYE (30 to 60 s, spread) brings 500 rabbits back at 8 to 17 a second |
| `/api/*` | 100 every 2 s | an open page asks `/api/status` every 3 s, every 2 s more while a claim waits; a hundred pages behind one CGNAT address ask about 35 a second |
| the doors: every request that needs no session (the first account, registration, sign-in and its passkey ceremonies, recovery, address checks, invitations) and the claims | 20 every 10 s | a person passes one in two or three requests; this caps the work one address can ask without an account |

**Bodies.** 8 MiB for a sound (clapier takes 4 MiB of sound), 2 MiB for a
firmware image, 64 KiB for the rest (JSON; a passkey's attestation is the
largest, a few KiB). Every body but an upload is read whole by Caddy
before clapier sees it (`request_buffers`), and any body is cut when a
read stalls 10 s or it averages under 256 bytes a second (the `timeouts`
directive, per request): someone who trickles a body holds a Caddy
goroutine, never one of clapier's connections. Clapier then bounds the
whole itself (a JSON body 10 s, a 4 MB sound about 74 s). The server-wide
`read_body` is left unset: on this shared host it would cut the mail's
large uploads too. Request headers keep Caddy's own limit, a minute: a
shorter one is a global server option, for every site of the host, and
the owner of this one did not want it changed for clapier.

**To clapier**, Caddy keeps its connections 25 s idle at most: clapier
closes one idle for 30 s, and Caddy's default two minutes would now and
then send a request down a closed socket (a 502).

**Compression.** Clapier sends every body as it is; Caddy compresses the
web app (its page, its files, its service worker: a first visit drops
from 688 KiB to 368 KiB, the fonts being compressed already), never its
JSON (a response carrying a token is not compressed beside what someone
else could put in it) and never `/vl` (the rabbits' 2006 client takes
identity bodies only).

No access log: the rabbits' queries carry their MAC address. A Caddy
reload cuts the lines held through it: the rabbits call back within
seconds.

## Verified before the first publish (2026-12-05, on a Mac)

The release build of `hosted` (with `big-bang` at 126eb62 merged) in
hosted mode, with the unit's flags, behind Caddy 2.11.9 built with the
estate's plugins, from a configuration rendered from the template, with
`clapier.localhost` and Caddy's local CA:

- the web app over HTTPS with clapier's CSP and HSTS; `/health` `ok`;
  plain HTTP outside `/vl` answers 308 to HTTPS;
- the boot's exact request (`GET /vl/bc.jsp?… HTTP/1.0`, `Host`, `MTL`)
  over port 80: `HTTP/1.0 200`, the body starts `amber`, signed
  (`X-Garenne-Signature`), no redirect; the path reaches clapier untouched
  (`/vl/c/<token>/bc.jsp` too);
- the line through Caddy: `101 Switching Protocols`, `Upgrade:
  clapier/1`, the WELCOME (keepalive 50 s), PINGs answered, held 100 s;
  every limit of the table trips at its number and not before (130
  `/vl/` requests at once, half on each port: 120 served, 10 refused;
  70 line calls: 60 and 10; 110 API requests: 100 and 10; 25 at the doors:
  20 and 5), each `429` with `Retry-After`, while a rabbit's ordinary pace
  (a request every 0.1 s) is never refused; 25 `POST /api/setup`: 20 and
  5; every zone is keyed on the address alone: 30 000 requests whose `m=`
  and session cookie are random 1 KB strings leave Caddy's memory flat
  (77.2 MB before, 80.0, 80.3, 80.7 after each 10 000, 80.7 after a
  sweep);
- bodies: a small JSON body sent 0.6 s after its headers is served; a
  body trickled a byte a second, and a chunked one a byte every 2 s, are
  cut by Caddy after 10 s, and clapier never sees either; a 2 MiB JSON
  body is refused (413);
- compression: the first visit 688 KiB as clapier sends it, 368 KiB
  compressed (the JS 421 KiB to 131 KiB, zstd); `/api/session` and `/vl/`
  (on either port) identity; the shell keeps clapier's `Cache-Control`
  and CSP;
- the line held 70 s again through the final configuration (header
  timeout, body timeouts, buffering, the upstream keepalive);
- the line over TLS on clapier's own port: TLS 1.3,
  `TLS_AES_128_GCM_SHA256`, a raw public key (P-256);
- the first account in Chrome (a virtual authenticator): the code from
  the log, a wrong code refused, the passkey, ten recovery codes, a
  `__Host-` cookie, `Secure`, `HttpOnly`; an invitation made by the admin
  (refused without the page's CSRF value); `/api/wake` gives the server
  field `clapier.localhost/vl` (from `--advertise`), adoption on, lapin
  0.2, and the trust a rabbit is handed (line pin, TLS port 4434,
  bytecode key), and the setup page's step 1 shows that address; signed
  out and in again with the passkey;
- `just wake-e2e` with nabgcc's lapin 0.2 `.sim` (the setup page whole in
  Chrome against a stand-in rabbit, at home: first account, flash, Wi-Fi
  and server, a claim by colours, sign-in again): passed;
- `--db-status` while clapier runs; `clapier-backup db` gives a copy that
  says `ok` to `integrity_check` and leaves nothing behind;
  `clapier-backup keys` gives both keys; `--backup` refuses an existing
  file;
- a Caddy reload cuts a line held through it (seen: the PING after the
  reload finds the line closed), as said above;
- the cross-build: `cargo zigbuild --release --locked --target
  x86_64-unknown-linux-musl -p clapier` with `SQLX_OFFLINE=true` gives a
  static x86-64 ELF;
- the infrastructure side: `yamllint` and `ansible-lint` (production
  profile) pass; yuki's whole Caddyfile, rendered locally from the
  inventory with every site, adapts, and on port 80 the
  `clapier.synthe.se` route comes before the catch-all redirect; the new
  inventory values (backup sources, ufw rule, probes, the A record)
  render as meant.

Not verified here: the user unit under systemd (macOS has none; its
sandbox is brin-relay's, which runs on Yuki, plus the overlay writable and
the local address family), Let's Encrypt, Stalwart (whether an account
that is not an admin may make its own API key with `stalwart-cli`: the app
password is the fallback), the real host.

## Not done yet

- **The voice on the host**: `just publish-voice` is written for the
  host (Linux: GNU `stat`, the host's LAME) and was not run here; the
  wheel's commands were checked (`piper-tts`, `piper`). Piper under the
  unit's sandbox is not proven: if it fails there, the journal says why
  and the voice is absent, nothing else. The voices come from Hugging
  Face's `main` with no checksum kept: pin them (a revision and a SHA-256)
  before relying on them.

- **AAAA**: once a browser over IPv6 can be matched with a rabbit over
  IPv4 (for instance a v4-only name for the claim), publish the AAAA.
- **Open registration**: `--registration invite` until the project is
  announced; with mail working, removing the flag opens it (with the
  address checks and quotas of docs/accounts.md).
- **The line key is not yet in any rabbit**: lapin 0.2 pins it from the
  setup page (`/api/wake`'s `trust`); rabbits set up before keep the
  plain line.
- **Monitoring of the rabbits' door**: the probes watch `/health` over
  HTTPS and the TLS port; nothing yet watches that `http://…/vl/` is
  served without a redirect (a probe would need a path that answers 200
  without adopting a rabbit).
- **Browsers other than Chrome on the setup page**: from an HTTPS page, only
  a browser with Local Network Access lets the page talk to a rabbit in
  setup mode at `http://192.168.0.1`.
- **Lines and Caddy reloads**: every `just apply yuki --tags caddy`
  (any site) cuts every line at once; the rabbits come back within
  seconds. Fine for a few rabbits; for thousands, a reload should be
  rarer or the line should not pass through Caddy.
- **Claims by token** (`/vl/c/<token>/…`, another branch): Caddy passes
  that path untouched; nothing to change here when it lands. The server
  field holds 39 characters at most: `clapier.synthe.se/vl/c/` leaves 16 for the
  token.
