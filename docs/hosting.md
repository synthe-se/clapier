# Hosting clapier: clapier.synthe.se

The first community clapier: the server people's rabbits call home to
from their own houses, and the web app those people use. It runs on
Yuki (OVH, x86_64) as a user service of the `apps` user, behind the
host's Caddy. The server side (Caddy site, DNS, firewall, backups,
probes, the mailbox) is in the infrastructure repository
(`mailing-infra`, branch `clapier`, its `docs/runbooks.md`, "Clapier");
this page is the whole procedure, both repositories together.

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
  clapier calls on a LAN). The status polling is off too
  (`--poll-secs 0`): orders go over the lines.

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
garenne and lapin files, `--pulse-port 0 --poll-secs 0`; restart on
failure; `ProtectSystem=strict`, home read-only but the overlay, no
devices, no address family but IPv4, IPv6 and the local one, no new
privileges, 512 MB and 16384 descriptors at most. Registration is **by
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
   4434/tcp, the A record, two probes, three backup sources, the docs.
   Merge it into `main` when it reads right.

2. **Check the host** (as `apps` on Yuki): nothing listens on 8383 or
   4434: `ss -ltn '( sport = :8383 or sport = :4434 )'` prints only its
   header.

3. **DNS**: `just dns-check` shows one record added, `clapier A`
   with Yuki's IPv4 (`dns_ip.yuki_v4`) in synthe.se, nothing else; then `just
   dns-apply` (type `yes`). `dig +short clapier.synthe.se A` gives Yuki's
   address, `dig +short clapier.synthe.se AAAA` nothing.

4. **Firewall and Caddy**: `just check yuki --tags hardening,caddy`
   shows the ufw rule `4434/tcp clapier line over TLS`, the new file
   `/etc/caddy/sites.d/clapier.caddy` (any other change is not
   clapier's: look before going on); then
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
   one above). If the unit is not `active`: `ssh yuki-apps journalctl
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
   account exists.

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

9. **Invite**: in the web app, the admin makes an invitation to the
   clapier (a `/join#…` link, or sent by mail once mail works), opens it
   in another browser or profile, and makes a second account: the
   invitation is used up, the new account is in.

10. **A rabbit**: its server field is `clapier.synthe.se/vl` (the setup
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

Caddy's rate limits sit above clapier's own (sign-in, registration,
recovery, claims) and only stop floods: `/api/*` 600 requests a minute per
address, `/vl/line` 30 calls a minute per address (a 429 with
`Retry-After`, which the line obeys). Bodies: 8 MiB for a sound (clapier
takes 4 MiB of sound), 2 MiB for a firmware image, 1 MiB for the rest.
Only the web app's `/assets` are compressed (JSON that carries a token is
never compressed). No access log: the rabbits' queries carry their MAC
address. A Caddy reload cuts the lines held through it: the rabbits call
back within seconds.

## Verified before the first publish (2026-12-05, on a Mac)

The release build in hosted mode behind Caddy 2.11.9 built with the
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
  the 31st call in a minute gets `429` with `Retry-After: 60`, the 601st
  API request in a minute too, while `/assets` stays served;
- the line over TLS on clapier's own port: TLS 1.3,
  `TLS_AES_128_GCM_SHA256`, a raw public key (P-256);
- the first account in Chrome (a virtual authenticator): the code from
  the log, a wrong code refused, the passkey, ten recovery codes, a
  `__Host-` cookie, `Secure`, `HttpOnly`; an invitation made by the admin
  (refused without the page's CSRF value); signed out and in again with
  the passkey;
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
  field holds 40 characters: `clapier.synthe.se/vl/c/` leaves 17 for the
  token.
