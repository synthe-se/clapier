# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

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
  fetches its brain from (`GET /vl/terrier`, `terrier/1`), then small
  binary frames: every control-port verb down, the answers, the
  pulse, button presses, ear turns and log lines up. Dropped, the
  rabbit calls again after a pause doubling from 2 s to 5 minutes,
  drawn at random; a clapier that does not speak terrier is left ten
  minutes. `docs/terrier.md` is the protocol's reference.
- Keys for the lines: a rabbit given one proves it at every call, and
  has its clapier prove it; orders then carry an HMAC-SHA256 tag the
  rabbit checks. `--pairing first-contact` (default: a key to a rabbit
  that calls without one), `claim` (for a clapier on the internet, keys
  through the accounts to come), `off`. The key lives in the rabbit's
  settings sector and in `overlay/rabbits/<mac>/terrier.key`;
  `garenne-ctl unpair` forgets it. Authenticity, not secrecy: the
  rabbit cannot do TLS, and the reference says what an attacker on the
  path can still do.
- The web app's orders reach a rabbit over its line when it holds one,
  over its control port when it lives at a private address, and never
  aim anything at a public one; the status poll does the same. Orders
  name the rabbit by its MAC: several rabbits behind one router share
  an address. A rabbit's `line` shows in `/api/status`.
- `--max-lines` (10,000), and per-address limits on calls and lines;
  `--behind-proxy` to count callers by their `X-Forwarded-For`.
- garenne resolves its server's name (DNS over its own stack, through
  the resolver its lease named, then the gateway; cached for the TTL,
  between a minute and an hour, an expired answer kept a day when no
  resolver answers). A dotted quad asks nothing, as before. The
  `server` verb and `--advertise` take names (not `.local` ones).
- `status`, `terrier`, `unpair` and `bench` verbs (garenne 0.16.0).
- `cargo run --release -p clapier --example terrier_load -- 1000`: what
  a thousand lines cost this server.

### Changed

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

[Unreleased]: https://github.com/synthe-se/clapier/compare/v0.5.0...HEAD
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
