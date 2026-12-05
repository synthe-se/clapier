# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.6.0] - 2026-12-06

### Added

- **What a rabbit does by itself** (docs/services.md): per rabbit,
  services on or off with their settings, in its household's hands only.
  It sleeps at night at each weekday's hours (lights off, ears down,
  silent; put to sleep or woken by hand), shows the weather on its belly
  in six patterns (Open-Meteo, no key), says the hour after its own
  chime and what someone typed, with a voice on the server itself
  (Piper, run beside clapier, optional: `--piper`, `--voices`, `lame`).
  One scheduler, never hours late; the voice one sentence at a time, at
  the lowest priority, every sentence made once for every rabbit.
- **Ear pairing** (docs/partners.md): two rabbits paired, of one
  household or of two related by a code used once; a hand moves one's
  ears, the other's follow, each from its own "up". A voice recorded in
  the browser, or a sound of the library, sent to the partner (the voice
  needs LAME on the server, run as a separate program).
- **A voice from the rabbit's head** (garenne 0.20.0): hold its head a
  second, speak, let go, and its partner plays it, as Violet's rabbits
  did. Ten seconds at most, sent over its keyed line as it is recorded;
  the rabbit says by a cue and a light whether it went. A rabbit with no
  partner keeps the hold as its reboot.
- **Talk to your rabbit at home** (docs/local.md): the orders a rabbit
  takes on its own network, its state and what it says, with examples in
  shell, Python and JavaScript, for a program of one's own (tomorrow's
  electricity tariff on its ears). The web app links to it.
- **An uploaded MP3 is made the rabbit's kind** (mono, 32 kHz, 48 kbit/s)
  where the server has LAME: a far rabbit takes about 10 KB a second, and
  a song at 128 kbit/s played in pieces.
- **A line in plain is said**: where a clapier takes the rabbits' lines
  inside TLS, the tile of a rabbit that calls in plain says so and where
  to give it the key; "A rabbit set up by hand" gives the clapier's two
  keys to paste with the server field. `/api/status` says `line_tls`, a
  line its `tls`.
- `just logs` follows a hosted clapier's journal; `just publish-hosted`
  sends the tribe's choreographies and sounds.
- **The landing**: what clapier is, for a visitor not signed in to a hosted
  clapier (at `/`, and at `/about` for anyone): the promise, how a rabbit
  wakes, what it does, whose it is, what lapin puts under it, the credits.
  Its way in follows the clapier's doors (`Create my account` where anyone
  may register; how to get an invitation, or run one's own, where not).
  The door moves to `/signin` and `/register`. Pictures are the brand's
  rabbit, drawn (no image file); light and dark, French and English.
  `GET /api/session` names the features a clapier offers (`features`).
  Every page but the landing answers `X-Robots-Tag: noindex`; the shell's
  Open Graph picture and address are made whole from `--public-origin`.
- **Accounts**: each person their own rabbit or rabbits, all on one
  clapier. An account belongs to households (as owner or invited member);
  a household owns rabbits; nobody sees or drives another household's
  rabbits, sounds, images or journal. Kept in `overlay/state/clapier.db`
  (one file, written atomically, private, versioned with migrations) with
  an audit trail beside it, kept a year. See docs/accounts.md and
  docs/privacy.md.
- **Signing in** with passkeys (webauthn-rs) where the page is a secure
  context at `--public-origin`, several per account, discoverable, user
  verification required; with a password (Argon2id) on a plain-HTTP home
  clapier. Ten recovery codes shown once; session cookies `HttpOnly`,
  `SameSite=Lax`, `Secure` and `__Host-` over HTTPS; CSRF token,
  `Sec-Fetch-Site` and `Origin` checks on every change; limits on
  sign-in, registration and recovery; sign out everywhere.
- **The first account** of a home clapier is made by its first visitor
  from the home network, and takes over the rabbits already there; a
  hosted one asks the code printed at start.
- **Claiming**: a rabbit nobody owns becomes a household's when someone
  near it reads the colours its lights show (two rounds of three), or
  presses its head where clapier hears it. Each claim gives the rabbit a
  key of its own, for its firmware to prove itself with later. An owner
  lets a rabbit go; its name and settings are removed.
- **Households**: members and owners, invitation links (by mail too),
  leaving. An admin invites people to the clapier itself.
- **Leaving**: a download of everything kept for a person, and deleting
  the account with what only it held.
- **Mail** through JMAP (`--jmap-url`, `--jmap-from`, a token or an app
  password from a file or the environment): address checks, recovery
  links, notices of a new passkey or a changed address, invitations.
- **Deletion that deletes**: `secure_delete` on, free pages handed back
  hourly (`auto_vacuum = INCREMENTAL`, converted by a migration), the
  write-ahead log checkpointed and emptied hourly and at shutdown,
  `PRAGMA optimize`; `--db-status` and the log at start say the
  database's size, free pages and last maintenance; `--backup` checks
  the copy it writes.
- **Give its key back**: a household's rabbit whose line is up but no
  longer keyed is offered pairing again, by a press on its head.
- **Open doors** for a hosted clapier that sends mail: registration
  open by default, an address proven before claiming, keeping files or
  inviting, registrations limited per address and in all, a quota per
  household, accounts never proven forgotten after two days.
- `--hosted`, `--public-origin`, `--passwords`, `--registration`,
  `--email`, `--quota-mb`, `--state`, `--recovery-codes-for`, `--backup`,
  `--db-status`.

- **Wake a rabbit** (`/wake`, from the header and from an empty burrow):
  the web app's front door. From a phone, in six numbered steps, it
  puts lapin into a rabbit through the rabbit's own update page, then
  gives it the home Wi-Fi and this clapier's address through lapin's
  setup page: the person types the Wi-Fi name and password, never the
  server. lapin is taken into the page before the phone joins the
  rabbit's network, and the flow survives a reload (kept in the
  browser; a service worker on HTTPS). Browsers that keep the page from
  the rabbit (HTTPS outside Chromium) go through a new tab. The welcome
  step meets the rabbit the flow brought in, lets the person name it
  and ask it for a sign; a `Nabaztag-secours` network gets lapin's
  rescue image from the page. In French and English.
- `GET /api/wake` names the newest lapin of the burrow and the server
  field to give a new rabbit (a dotted IPv4, or `--advertise`), from
  `--advertise`, the address the browser used, or this machine's own
  on the way to the browser. `GET /api/wake/lapin.sim` hands that lapin
  over as a `.sim`, byte for byte the released one.
- `--lapin` (default `lapin.sim`): a lapin given at start joins the
  overlay's firmware images. The release archives carry `lapin.sim`.
- `--advertise IP[:PORT]` or `NAME[:PORT]`: the address rabbits reach
  this clapier at, for a clapier behind a proxy or in a container.
- `just wake-e2e lapin.sim`: the page in Chrome against a stand-in
  rabbit, through to the welcome.
- **The rabbit calls home** (garenne 0.16.0): it opens a line to its
  clapier and keeps it, so a rabbit behind a home router can be reached
  by a clapier that cannot reach it. An HTTP upgrade on the port it
  fetches its brain from (`GET /vl/line`, `clapier/1`), then small
  binary frames: every control-port verb down, the answers, the
  pulse, button presses, ear turns and log lines up. Dropped, the
  rabbit calls again after a pause doubling from 2 s to 5 minutes,
  drawn at random; a clapier that does not speak `clapier/1` is left ten
  minutes. `docs/line.md` is the protocol's reference.
- Keys for the lines are the accounts' rabbit keys: issued by a claim,
  handed to the rabbit over the line that proved it, kept in its
  settings sector. A rabbit with its key proves it at every call and
  has its clapier prove it; orders then carry an HMAC-SHA256 tag the
  rabbit checks. At home an owned rabbit calling without its key is
  given it; `--hosted` gives keys only after a claim. A rabbit holding
  a key its clapier does not (let go, claimed elsewhere) gets a line on
  which it takes only a claim, and a new key only after a press on its
  head. Letting a rabbit go tells it first, over its line, to forget
  its key. Authenticity, not secrecy: the rabbit cannot do TLS, and the
  reference says what an attacker on the path can still do.
- `claim NONCE` (garenne): the rabbit blinks, waits for a press on its
  head, and answers with an HMAC of the nonce under its key (plainly
  before it has one). Claims by the button and by the colours work over
  the line, so a hosted clapier can claim a rabbit behind a household's
  router.
- A rabbit's fetches carry the ticket its key gives it (`&t=`): from
  outside a home network, a household's files go only to a fetch that
  carries it, no longer to anyone naming the rabbit's MAC.
- `clapier::order`, the one door to a rabbit, takes its line when it
  holds one, its control port when it lives at a private address, and
  never aims anything at a public one; the status poll does the same.
  A rabbit's `line` shows in `/api/status`.
- `--max-lines` (10,000), and per-address limits on calls and lines,
  counted by the address the accounts see (behind the hosted proxy,
  its `X-Forwarded-For`).
- garenne resolves its server's name (DNS over its own stack, through
  the resolver its lease named, then the gateway; cached for the TTL,
  between a minute and an hour, an expired answer kept a day when no
  resolver answers). A dotted quad asks nothing, as before. The
  `server` verb and `--advertise` take names (not `.local` ones).
- `status`, `line`, `unpair`, `claim` and `bench` verbs (garenne 0.16.0).
- A new garenne reaches the rabbits by itself: an unpinned rabbit is
  served clapier's own `garenne.bin` at every start. `just deploy <mac>`
  pins a rabbit to a build (it writes `rabbits/<mac>/garenne.pin` beside
  its `bc.jsp`); a household's folder never serves code.
- **Signed for lapin 0.2**: every `bc.jsp` carries `seq ‖ r ‖ s ‖
  "LPRG"` inside its `amber` container (older firmwares run it
  unchanged), and every firmware image of the tribe's `image ‖ seq ‖ r ‖
  s ‖ "LFWR"`, ECDSA P-256 by the program key clapier makes at its first
  start and keeps in `state/keys/`. Only the operator's artifacts are
  signed, never a household's upload. They are signed together at one
  seq, kept in the database, and signed again together, higher, when one
  changes, so a rabbit refuses a rollback by the path but takes a build
  put back; serving only reads. An image over 126 904 bytes is refused
  (`fw_size_signed`): it and its 72-byte trailer must stay below the
  config sector (docs/line.md).
- **The wake page hands lapin 0.2 its keys**: with the Wi-Fi and the
  server, the line's pin and the program key, as its setup page's keys
  card takes them (`x`, `y`), from `/api/wake`'s `trust`.
- **lapin 0.2's natives** in clapier's Metal compiler (opcodes 152 to
  163) and its simulator (real HMAC-SHA256, SHA-256 and `cteq`; a
  plaintext stand-in for TLS; the keys), for garenne's suite.
- `--line-tls [ADDR]`: the line over TLS 1.3 (AES-128-GCM, P-256), the
  server presenting a long-lived key as a raw public key that rabbits
  pin (SHA-256 of its DER SubjectPublicKeyInfo), no session tickets;
  alone, on `0.0.0.0:4434`, the port every pinned rabbit calls. It
  serves rabbits only: their call and `/vl/`, no web app, no API.
  Checked against a client set as lapin 0.2's (docs/line.md).
- **The line over TLS** (garenne 0.19.0, on lapin 0.2's natives): a
  rabbit that holds a pin calls port 4434 inside TLS, and never in
  plain; one refused (a wrong pin, another protocol) calls again over
  TLS in ten minutes. A rabbit without a pin, or on a firmware without
  the natives (r3, lapin 0.1), keeps the plain line. The frames inside
  are the same, keyed and tagged as before. Measured in the emulator
  with the real lapin 0.2 and clapier: a handshake of 1.9 s, an order
  answered in under 100 ms (docs/line.md). Not yet run on a real
  rabbit.
- A rabbit let go while away is told to forget its key at its next
  call; a household pairs its own rabbit again, by its button, when the
  rabbit lost its key.
- `cargo run --release -p clapier --example line_load -- 1000`: what
  a thousand lines cost this server.

### Changed

- A rabbit whose line is up is awake: it no longer turns "silent" between
  two keepalives of a quiet line.
- A pair folds like the tile's other sections. Facts nobody knows (Wi-Fi,
  ears, sound, dance on a far rabbit) are not shown. The journal column is
  gone from the web app (`/api/status` and the export keep it).
- The door (sign in, register) in two panes; the landing's three steps
  redrawn, WPA2 and WPA3 and the emulator among what lapin brings.
- "Wake a rabbit": the step that gives the Wi-Fi says what the rabbit's
  page will show and what to do next.
- A rabbit's own `bc.jsp` is served only when pinned
  (`rabbits/<mac>/garenne.pin`); the copies older clapiers left at
  adoption are passed over, and adoption no longer copies one.
- garenne 0.17.0: the line's protocol is `clapier/1` at `/vl/line`
  (its keys derived under `clapier1`), the verb `line`.
- garenne 0.18.0: on lapin 0.2 (its identity card), HMAC-SHA256,
  SHA-256 and the tag comparison are the firmware's natives, and every
  frame of the line is tagged and checked both ways; its HELLO says
  `tag=all`, and clapier then refuses an untagged frame from it. r3 and
  lapin 0.1 keep the bytecode's hashes; old and new garenne and clapier
  meet as before.
- The wake page offers only the tribe's lapin (the one clapier signs),
  no longer a household's, and takes no upload: the one running clapier
  puts `lapin.sim` beside it.
- Both ports accept under limits (`conns.rs`, docs/line.md, "Limits"):
  connections not yet a line counted by address and in all, a head
  read in 10 or 30 s and at most 8 or 16 KB, a body in 10 s plus its
  length at 64 KB/s, a connection's HTTP bounded in time unless it
  becomes a line. Slow or endless requests no longer hold memory.
- The hub's caps split by trust: open lines 32 from one address and a
  quarter of `--max-lines` in all; keyed lines no cap by address (a
  collector, a shared IPv4), and room made for one by an open line
  when the table is full. Calls: 64 in a burst from one address, then
  one a second.

- The JSON API needs a session, and names rabbits by their MAC
  (`/api/ctl`, `/api/dance`, `/api/firmware` take `mac`, not `ip`);
  sounds and images are kept per household (`?household=`).
- What a rabbit fetches goes through its household's folder before the
  tribe's; a rabbit's folder answers under `/vl/` only.
- The journal shows a person their rabbits' requests; the others, and
  where the burrow lives on disk, only to the one running it.
- garenne reaches a server beyond its subnet through the gateway (it
  sent everything to the destination's own MAC), fetches from the port
  the settings name (always 80 before), and names the server in its
  Host header as the settings do.
- The web app's policy lets it reach `http://192.168.0.1`, where a
  rabbit in setup mode answers, for `connect-src` and `form-action`;
  nothing broader.
- The README's install starts from the page; the rabbit's own pages and
  `flash-nabaztag` are the way by hand.

## [0.5.0] - 2026-11-30

### Added

- `garenne-ctl lapin` (garenne 0.15.0): which firmware runs, in its own
  words. lapin, the Rust firmware, answers its identity card, a line
  read at the end of the settings sector: its build and what its Wi-Fi
  link runs on (`LAPN lapin0.1 up=1 link=wpa3 ...`). The C firmware has
  flash there and garenne says so. Both firmwares used to send the same
  `b=`, and nothing told them apart from where the rabbit sits.

- The release carries lapin, the Rust firmware (`lapin-*.sim` for the
  rabbit's update page and the web app, `lapin-*.bin` for its rescue
  page), where it carried the C firmware. The README's install starts
  from a rabbit on an older firmware, through the rabbit's own update
  page in a browser (from Violet's own firmware it is not tested yet).

### Changed

- Garenne flashes a lapin image (a 20 KB rescue core, then an
  application opening on `LAPA`) in two calls: the rescue core alone
  first, then the whole image. r3 writes the flash without feeding its
  watchdog, so it gets half a second of that instead of two; the new
  core, restarted by the watchdog with the external SRAM kept, finds
  the whole image still in r3's heap and writes the application
  itself. lapin refuses the core alone and returns, and takes the
  whole image from the second call. A C image goes in one call, as
  before. The log line says `lapin image, rescue core first`.

## [0.4.0] - 2026-11-22

### Added

- `server IP[:PORT][/PATH]` control verb (garenne 0.13.0): a rabbit
  moves to another clapier without the config portal. It first fetches
  its own `bc.jsp` from the candidate, and only a real bytecode gets
  the config sector's server field rewritten and the rabbit rebooted
  onto its new home; anything else changes nothing.

- Firmware over the air (garenne 0.14.0): `fw /vl/PATH LEN ADLER32`
  has a rabbit fetch a raw image from clapier on its usual network and
  flash it, no config mode. Nothing is written unless the transfer is
  complete, opens on ARM vectors, fits below the config sector and
  matches the checksum; `fwcheck` does all of it but the write.
  `flash-nabaztag FILE.sim --export-bin OUT` prepares the image and
  prints the verb.
- Garenne reports the firmware build it runs on (`firmware=` on its
  status page, `fw=` in `conf`), for nabgcc boots that sign the env.

- The web app updates a rabbit's firmware: drop a `.sim`, have the
  rabbit check it (nothing written), then flash it behind a
  confirmation. Clapier computes what the rabbit must find; the tile
  shows the build it runs on and how its last fetch ended.

- The web app plays sounds: every MP3 of the burrow in one list (the
  tribe's and the rabbit's own), a volume in percent, and an MP3
  dropped from the browser kept under `common/vl/sound` (4 MB at
  most, streamed as it is).

- The ears, made practical: a rabbit in the web app whose ears follow
  the sliders before anything is sent, three poses one tap away (up,
  sideways, down), and "both ears are up now" to tell the burrow where
  up is for this rabbit. No two ears agree on where their encoder's
  zero points: from then on 0 is up for both, in what is shown and in
  what is asked.

### Changed

- The archives carry nabgcc's `wpa23-gtk` r3 firmware: the first to
  name its build, with the Wi-Fi fixes that came with it.
- The Metal toolchain image (`vendor/metal`, which builds and tests
  garenne locally and in the release workflow) moves from Debian
  bookworm to trixie. The bytecode it produces is byte for byte the
  same.
- The web app's addresses are plain: its JSON under `/api`, its files
  under `/assets`, `/health`. Everything under `/_clapier` leads home.
- One rabbit takes the room it is given, the journal sits beside it on
  a wide screen and lists what was asked, not the whole query string.

### Removed

- Speech: the pocket-tts submodule, `--say-script`, the web app's
  speech box, `just say`, `rabbit-say.sh` and the weather script and
  launchd agent that rode on it. It was never used.

### Fixed

- A rabbit could be listed twice (once per address it had lived at,
  or after anything asked in its name), and the web app stopped at
  "Opening the burrow…" on the duplicate. A MAC is now one entry.
- A rabbit up for more than 12.4 days reported a negative uptime: it
  was counted in milliseconds, a 31-bit value on the rabbit's VM.

### Changed

- Every dependency to its latest (Paraglide JS 3 for the web app);
  Rust 1.100 is the declared minimum. TypeScript stays on 6:
  svelte-check does not take 7 yet.
- CI runs the web app's tests on Node 26.

## [0.3.0] - 2026-10-03

### Added

- A new web app for the burrow (`web/`, Svelte 5 + Bits UI, French and
  English through Paraglide), in Maison's and Ariane's design language
  with Clapier's own violet. One screen: every rabbit as a tile (its
  state in words, uptime, Wi-Fi, ears, sound, dance, a live avatar whose
  ears follow the real ones), its gestures (ping, salute, hush, reboot
  behind a confirmation, the .chor library, composing a choreography,
  colour, ears, speech), and the request journal. Light and dark themes,
  phone to wide screen. Built with bun, embedded into the binary at build
  time: still one file to deploy.
- Rabbits have names: set from the web app, kept in their burrow
  (`overlay/rabbits/<mac>/name`).
- Clapier's brand: a Nabaztag at the door of its burrow, its belly LEDs
  lit.
- On the Pi, `http://clapier.local/`: `deploy-pi.sh` installs avahi and a
  `clapier-mdns` OpenRC service publishing the alias (IPv4 and IPv6,
  read at each start).
- A JSON API under `/_clapier/api` (`status`, `ctl`, `dance`, `say`,
  `name`); refusals carry a stable code the web app words itself.

### Changed

- The status and pilot HTML pages are replaced by the web app, served at
  the root (`http://<server>/`); `/_clapier` and `/_clapier/pilot`
  redirect there. The web app is served under a strict
  Content-Security-Policy, its hashed assets cached for good.
- Every dependency to its latest; Rust 1.99 is the declared minimum.
- pocket-tts follows Kyutai upstream to 3.3.0 (41cbc84): retrained
  models and voices, the French default temperature drops to 0.3, so the
  rabbit's voice changes a little (`--temp 0.7` brings the old warmth
  back); its dependencies to their latest too.
- CI and the release build the web app before the server.
- A shorter README, with a screenshot.

## [0.2.0] - 2026-08-15

### Added

- Clapier can now live on a Raspberry Pi 1: `scripts/build-rpi1.sh`
  cross-builds the server and garenne-ctl for ARMv6 musl (cargo-zigbuild,
  arm1176jzf-s), `deploy/openrc/clapier` + `scripts/deploy-pi.sh` install
  it as an Alpine/OpenRC service under /opt/clapier (dedicated user,
  setcap for port 80). The release workflow ships a `linux-armv6` archive.
- `led I RRGGBB` control verb (garenne 0.12.0): one LED to a static
  color, untouched by the breathing animation. Born for the daily Tempo
  color on the belly LED, driven by maison.

### Changed

- garenne's default clapier address is the Pi (192.168.1.103); the Mac
  launchd agent is retired. The speech pipeline (pocket-tts, ffmpeg)
  remains a Mac-side workflow.

### Fixed

- garenne-ctl no longer trips the `libc::time_t` deprecation on musl
  targets (width-agnostic cast).

## [0.1.5] - 2026-08-01

### Added

- The fleet self-heals: garenne 0.11.1 signs its two-second pulse with
  the rabbit's MAC, so a restarted clapier re-identifies every rabbit
  from the pulse alone, and the pilot never goes blind again. Older
  pulses still parse; the trailing field is optional.

- The log socket answers a roll call at bind time: on macOS a
  SO_REUSEPORT join can race the dying previous instance and leave the
  new socket deaf to broadcasts while looking perfectly bound. The
  listener now proves it hears (a broadcast probe, or any rabbit pulse,
  within 2.5 s) and rebinds until it does.

### Fixed

- `garenne-ctl` accepts broadcast targets again, as the Python tool
  always did (`SO_BROADCAST` was lost in the port).
- `/favicon.ico` no longer pollutes the request log and journal.
- The launchd template passes `--garenne` with an absolute path: agents
  start from `/`, where the relative default never finds the brain, and
  the adoption promise held everywhere but there.

## [0.1.4] - 2026-08-01

### Added

- The Violet shelf (`docs/violet/`): the original Metal reference (676
  pages), the grammar and garbage collector papers, the WiFi driver
  documentation, the VM natives table and the original boot and nominal
  bytecode sources, mirrored from Sylvain Huet's site with attribution
  so they outlive any single website. Marked `linguist-vendored`.
- `garenne-ctl`: the rabbit remote in Rust, in every platform archive.
  One-shot commands over the UDP control port and a `listen` mode for
  the timestamped log channel; replaces the Python scripts, which are
  gone.
- This changelog.
- `cargo-deny` guards licenses, advisories and dependency sources, locally
  (`just deny`) and in CI.
- A `justfile` gathering the everyday recipes: build, checks, the garenne
  suite, deploys and release cutting.
- `CHANGELOG.md` rides in the release archives.

### Changed

- The MTL ABI document sheds its 2026 campaign notes and becomes the
  timeless reference it was growing into.

## [0.1.3] - 2026-08-01

### Added

- The adoption: a rabbit fetching its bytecode from an empty burrow gets
  `garenne.bin` installed into `overlay/rabbits/<mac>/` on the spot, then
  served. `--garenne` points at another brain, a missing file turns
  adoption off, and a `bc.jsp` already in the overlay always wins.
- `garenne.bin` ships inside every platform archive, next to the server,
  so the unpacked directory works with nothing to copy.

## [0.1.2] - 2026-08-01

### Changed

- The bundled firmware moves to `wpa23-gtk` r2: the config portal becomes
  one modern, mobile-friendly, self-contained page (same fields, same
  routes, same on-device WPA key derivation), and its HTTP responses gain
  charset, an explicit close and a real Content-Length. The 2006 pages
  stay in the firmware source behind `ifdef PORTAL2006`.
- The README walks through the WiFi setup portal step by step.

## [0.1.1] - 2026-07-31

### Added

- `flash-nabaztag`: the firmware flasher rewritten in Rust and shipped in
  every platform archive. Raw HTTP/1.0 POST to the bootloader, real
  backpressure against its 800-byte receive window, no send timeout, the
  kernel taught the same patience, and the connection drop at the end
  read as the success it is.

### Changed

- The release mirrors only the `.sim` from the firmware repository: the
  flasher is a clapier tool, not a firmware asset.
- The README describes the historical `u.htm` upload page honestly: it
  works, blind and easily outrunning the rabbit.

### Fixed

- `SO_REUSEPORT` is unix-gated, so the Windows build exists at all.

## [0.1.0] - 2026-07-31

### Added

- First release. Ready-to-run archives for Linux x86_64 and aarch64
  (static musl), macOS Apple Silicon and Windows, each carrying `clapier`
  (the burrow server) and `chor-encode` (the Violet choreography
  encoder).
- `garenne.bin` built in CI from the committed mtl-dev Dockerfile, with
  the golden-frame suite as the release gate.
- The hardware-proven `wpa23-gtk` firmware mirrored into the release,
  with checksums for everything.
- The README's adoption guide, from cupboard to burrow.

[Unreleased]: https://github.com/synthe-se/clapier/compare/v0.6.0...HEAD
[0.6.0]: https://github.com/synthe-se/clapier/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/synthe-se/clapier/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/synthe-se/clapier/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/synthe-se/clapier/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/synthe-se/clapier/compare/v0.1.5...v0.2.0
[0.1.5]: https://github.com/synthe-se/clapier/compare/v0.1.4...v0.1.5
[0.1.4]: https://github.com/synthe-se/clapier/compare/v0.1.3...v0.1.4
[0.1.3]: https://github.com/synthe-se/clapier/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/synthe-se/clapier/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/synthe-se/clapier/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/synthe-se/clapier/releases/tag/v0.1.0
