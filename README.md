# <img src="web/public/brand.svg" alt="" width="36" align="top"> Clapier

[![ci](https://github.com/synthe-se/clapier/actions/workflows/ci.yml/badge.svg)](https://github.com/synthe-se/clapier/actions/workflows/ci.yml)
[![release](https://img.shields.io/github/v/release/synthe-se/clapier)](https://github.com/synthe-se/clapier/releases)
[![changelog](https://img.shields.io/badge/changelog-keep%20a%20changelog-E05735)](CHANGELOG.md)
[![license](https://img.shields.io/github/license/synthe-se/clapier)](LICENSE)

The rabbits' home: one binary serves a Nabaztag:tag its brain, its
sounds and its dances, and gives you a web app to watch and drive the
whole burrow: gestures, colours, ears, sounds, and its firmware,
updated over the network it already lives on. Pairs with
[lapin](https://github.com/uplg/nabgcc), the firmware that gives the
2006 rabbit WPA2 and WPA3 and an update it survives.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshot-dark.png">
  <img src="docs/screenshot.png" alt="Clapier's web app: Garen, awake, the garenne and the firmware it runs, its state and its gestures">
</picture>

## No machine at home? The community clapier

**[clapier.synthe.se](https://clapier.synthe.se)** is a clapier open to
everyone, free, run by the people who write it: this same program, on a
server in France. Make an account there, open **Wake a rabbit** on your
phone, and your rabbit calls home to it from your Wi-Fi, inside TLS.
Your rabbits are yours alone, and you can take everything away or
delete it whenever you like ([what is kept](docs/privacy.md)).

Running your own is just as good, and all of this page: the two are the
same program.

## Install

You need a Nabaztag:tag, a machine that stays on at home (a Raspberry
Pi is plenty), a phone, and ten minutes.

Grab the [latest release](https://github.com/synthe-se/clapier/releases)
for that machine: Linux (x86_64, aarch64, ARMv6 for the Raspberry Pi 1),
macOS and Windows. Each archive carries the server, `garenne.bin` (the
rabbit's brain), `lapin.sim` (**lapin**, the rabbit's new firmware), the
rabbit remote, the firmware flasher and the choreography encoder.
Nothing else to install.

1. **Start the server**, from the folder you unpacked:
   `./clapier --bind 0.0.0.0:80 --overlay overlay` (port 80 on Linux:
   root, or `sudo setcap 'cap_net_bind_service=+ep' ./clapier`). It
   keeps `lapin.sim` among its firmware images as it starts.
2. **On your phone, open `http://<server>/wake`**, with the server's
   address in numbers (`http://192.168.1.10/wake`): the page then knows
   the address your rabbit will need. Or open `http://<server>/` and
   press **Wake a rabbit**.
3. **Make your account.** The first visitor of a new clapier makes its
   first account (from the home network): a name, and a password over
   plain HTTP, or a passkey where the page is HTTPS. Keep the ten recovery
   codes it shows. Rabbits that already called this clapier become yours.
4. **Follow the page.** Six steps, one thing to do in each:
   - it takes lapin into the page, while your phone is still at home;
   - you put the rabbit in setup mode: unplug it, hold the button on its
     head, plug it back in, let go when its lights turn blue;
   - you join the Wi-Fi network it makes (`NabaztagXX`, no password;
     turn mobile data off first) and press **Find my rabbit**;
   - **Flash lapin**: the rabbit writes it and restarts by itself, in
     about 35 seconds (do not unplug it meanwhile);
   - you give it your Wi-Fi's name and password; the page fills in the
     server's address for it;
   - back on your Wi-Fi, the page waits for the rabbit to call clapier,
     has you read the colours its lights show to make it yours, then lets
     you name it and ask it for a sign.

The first time the rabbit calls, clapier adopts it: `garenne.bin` lands
in `overlay/rabbits/<mac>/`. It is nobody's until someone near it proves
having it at hand (its colours, or a press on its head). It fetches its brain again at every start:
a bad `bc.jsp` costs unplugging it once, never a dead rabbit.

Good to know:

- **The page gives the rabbit the server's address in numbers**: the
  address you opened it at; opened by a `.local` name
  (`clapier.local`), which the rabbit cannot resolve, the machine's own
  address on your network. A name the router resolves works too
  (`--advertise clapier.example.org`).
  If clapier sits behind a proxy or in a container, say it:
  `--advertise 192.168.1.10:8080`.
- **A clapier on plain HTTP at home** (the usual case) lets the page
  talk to the rabbit directly, in any browser. Over HTTPS only Chromium
  browsers can, after asking to reach devices on your local network;
  in the others the page sends lapin and your Wi-Fi through a new tab
  and asks you what it showed.
- **No `lapin.sim` beside clapier?** The page says so and takes one:
  download `lapin-*.sim` from the release and add it there.
- **From Violet's own firmware**, a rabbit has the same update page, but
  lapin has not been tested from it yet
  ([say so first](https://github.com/uplg/nabgcc/issues)).
- **If it goes wrong**, the page and
  [lapin's guide](https://github.com/uplg/nabgcc#if-something-goes-wrong)
  say what to do. A network called `Nabaztag-secours-…` means the update
  stopped halfway: the page hands you lapin's rescue image for it.

### By hand

Without the page, or from a computer:

1. Put the rabbit in setup mode, join `NabaztagXX`, and send lapin:
   open http://192.168.0.1, follow the firmware update link, choose the
   `.sim` and send it, or run `./flash-nabaztag lapin.sim`.
2. Setup mode again, then http://192.168.0.1: pick your network,
   **WPA2 / WPA3**, your Wi-Fi password, and your server's address
   (`192.168.1.10/vl` for a server at 192.168.1.10).

## The web app

In French or English, light or dark, from a phone to a wide display. Each
person sees their own rabbits only, and those of the households they were
invited into; the menu leads to their household (members, invitations) and
their account (passkeys, password, address, recovery codes, devices, a
download of everything kept for them, leaving). Each rabbit is a tile: its name, whether it is awake, its
address, the garenne it runs and the firmware build under it, then what
it last said about itself (uptime, Wi-Fi, ears, sound, dance). Beside
it, the journal: what the rabbits asked the burrow for, newest first.

| | |
|---|---|
| **Gestures** | Ping, salute, hush, reboot (behind a confirmation). |
| **Dance** | Any `.chor` of the burrow, or one composed on the spot. |
| **Colour and ears** | Eight colours for its belly. Ears on two sliders, with a rabbit that shows where they will stand before anything is sent, and three poses one tap away. |
| **Sound** | Every MP3 of the burrow, a volume in percent, and an MP3 dropped from the browser (4 MB at most). |
| **Firmware** | Drop a `.sim`, have the rabbit check it, flash it. |
| **Wake a rabbit** | At `/wake`: lapin into a new rabbit from a phone, then your Wi-Fi and this burrow's address, step by step; at the end it is yours. |
| **What it does by itself** | It sleeps at night (each weekday its hours: lights off, ears down, silent), shows the weather on its belly (sun, clouds, fog, rain, snow, storm), says the hour, says what you type. Put to sleep or woken by hand, each service tried on the spot. |
| **Ear pairing** | Two rabbits paired: move one's ears by hand, the other's go to the same place (each counted from its own "up"), with a live hint on both tiles. Two of a household, or one each with a friendly household (`/friends`: a code used once, accept, decline, block). A voice recorded in the browser, or a sound of the library, sent to the partner (the voice needs LAME on the server). See [docs/partners.md](docs/partners.md). |
| **Let it go** | An owner gives a rabbit up: its name and settings go, it keeps working, and whoever has it at hand can make it theirs. |

**Ears that agree on "up".** No two ears have their encoder's zero at
the same place, so position 0 can mean one ear up and the other folded.
Bring both straight up with the sliders once, press *Both ears are up
now*: clapier keeps that reference for this rabbit, and from then on 0
is up for both, in what the app draws, says and asks.

**Sounds.** The rabbit streams an MP3 as it is; nothing is converted on
the way. Its 2006 decoder is happiest with mono, 32 kHz, constant
bitrate.

## Firmware over the air

Once it runs garenne, a rabbit updates its firmware from where it sits:
no button, no setup mode.

1. In the rabbit's tile, **Firmware**, add a `.sim` file. Clapier
   decodes it, keeps only what really is a firmware, and serves it from
   `overlay/common/vl/fw/`.
2. **Check**: the rabbit fetches the image and verifies it, and writes
   nothing. The verdict shows in the tile.
3. **Flash**, behind a confirmation: the same road, then the write. The
   rabbit goes dark for less than a minute and comes back on the new
   build.

Nothing is written unless the transfer ended well, exactly the announced
number of bytes arrived, they open on the ARM vectors every firmware
carries, they fit below the config sector, and their checksum is the one
clapier computed from the file it serves.

**A rabbit on lapin survives a failed update.** lapin keeps a small
rescue program that no update rewrites: if the new firmware does not
come up, the rabbit raises a network called `Nabaztag-secours-…` and
takes the file again from a phone
([lapin's guide](https://github.com/uplg/nabgcc#if-something-goes-wrong)).
A rabbit still on an older firmware has nothing behind it: garenne has
it write lapin's rescue program first, in half a second, and that
program writes the rest. Do not unplug it during that half second.

The tile names the firmware a rabbit runs (`lapin0.1`). To hear it from
the rabbit itself, with what its Wi-Fi link really runs on:

```console
$ ./garenne-ctl --ip 192.168.1.155 lapin
LAPN lapin0.1 up=1 link=wpa3 pw=1 key=10 akm=0004 over=0100 sel=1 ofail=0 strikes=0 held=1
```

By hand, an update is two commands:

```console
$ ./flash-nabaztag lapin-0.1.sim --export-bin overlay/common/vl/fw/lapin-0.1.bin
$ ./garenne-ctl --ip 192.168.1.155 fwcheck /vl/fw/lapin-0.1.bin 120588 5f00c6f9
```

`flash-nabaztag` prints the exact verbs, `fwcheck` then `fw`.

## Moving house

A rabbit follows its server's address, kept in its config sector. To
move it to another clapier without the config portal:

```console
$ ./garenne-ctl --ip 192.168.1.155 server 192.168.1.10/vl
```

The rabbit first fetches its own bytecode from the candidate. Only if
that works does it rewrite the address and reboot onto its new home; a
wrong address changes nothing. A name works as well as numbers
(`server clapier.example.org/vl`), as long as the rabbit's router
resolves it.

## Calling home

A home router lets nothing in, so the rabbit calls its clapier and
keeps the line open: one connection on the port it fetches its brain
from, upgraded to `clapier/1`, every verb going down it and every
answer, button press and log line coming up
([the protocol](docs/line.md)). The web app does not care which
road an order takes: the line when the rabbit holds one, the control
port when it lives on the same network, never anything else.

A rabbit's key comes from its claim: once a household claims it (by
its colours, or by a press on its head, which now works over the line
too, wherever the rabbit sits), clapier hands the rabbit its key over
the line that proved it, and the rabbit proves it at every call after.
At home, a rabbit already owned that calls without its key is given it
at once; a hosted clapier (`--hosted`) gives keys only after a claim.
A rabbit on an older garenne is reached exactly as before, on its
network.

The line proves who is calling. On a rabbit running lapin 0.2 that was
given its server's pin (the "Wake a rabbit" page hands it over), the
line also runs inside TLS 1.3, on port 4434, and never falls back to
plain; on older firmwares, and on a rabbit given no pin, it is plain and
hides nothing. [What that means](docs/line.md#keys-what-is-proved-and-what-is-not).

A rabbit takes its brain from clapier at every start: a new clapier
brings every rabbit its new garenne by itself. `just deploy <mac>` pins
one rabbit to a build (a canary), `deploy-garenne.sh rollback --rabbit
<mac>` lets it follow clapier again; to roll everyone back, put the
previous `garenne.bin` back and restart clapier.
[More](docs/line.md#its-brain-kept-current).

## The rabbit remote

`garenne-ctl` speaks to a rabbit's control port (UDP 9998, LAN only);
the web app sends the same verbs through clapier's gate.
Your own programs can speak to it too, in a few lines of any language,
whichever clapier the rabbit calls home to: **[Talk to your rabbit at
home](docs/local.md)** shows how (orders, its state, its button and
ears as events, a worked example).

| Verb | |
|---|---|
| `ping`, `conf`, `heap` | who it is, its config sector's identity card, its memory |
| `lapin` | which firmware runs, and what its Wi-Fi link runs on (lapin's identity card) |
| `reboot`, `reassoc` | restart; scan and associate again |
| `color RRGGBB`, `led N RRGGBB` | its breathing colour; one LED |
| `ears R L` | both ears, 0 to 16 around the turn |
| `play /vl/…`, `stop`, `vol N` | stream an MP3; hush; attenuation, 40 loudest to 254 |
| `dance`, `chor /vl/…` | the salute; a choreography of the burrow |
| `server HOST[:PORT][/PATH]` | move to another clapier (numbers or a name), once it proved it serves the bytecode |
| `fwcheck`, `fw` `/vl/… LEN ADLER32` | verify a firmware image; verify and flash it |
| `status` | its status page, line by line |
| `line`, `unpair` | its line home; forget its key, the next call starts without one |
| `claim NONCE` | blink and wait for a press on its head; answer with a proof under its key |
| `listen` | not a verb: follow the rabbits' log broadcasts |

The rabbit also answers on its own: `http://<rabbit>/status` is its
state, line by line.

## What a rabbit does by itself

Each rabbit's tile has a section of services, each on or off, with a
sentence of what it does and a way to try it now. Its hours are counted
in its own time zone; asleep, it hears nothing from its services. How it
works, what is kept and what is proven: [docs/services.md](docs/services.md).

- **Sleep at night**: an hour it wakes and an hour it sleeps, per
  weekday; asleep, its lights go off, its ears down, it is silent.
- **The weather on its belly**: a place found by name, its sky in one of
  six patterns, from [Open-Meteo](https://open-meteo.com/) (no key; free
  for non-commercial use; `--weather-url off` turns it off).
- **The talking clock** and **make it say**, with a voice on the server
  itself (below): the hour after its own chime, a sentence typed.

### A voice, on the server itself (optional)

The voice is [Piper](https://github.com/OHF-Voice/piper1-gpl)
(`piper-tts` 1.9.0, **GPL-3.0-or-later**), which clapier **runs as a
separate program and never links**: it writes the sentence on Piper's
input and reads the WAV back, then [LAME](https://lame.sourceforge.io/)
(LGPL, also a separate program) makes it the MP3 the rabbit likes (mono,
32 kHz, constant 48 kbit/s). Neither is in clapier's archive: the one
running it installs them, with their licences.

```console
$ python3 -m venv /opt/piper && /opt/piper/bin/pip install piper-tts==1.9.0
$ cd /opt/piper && mkdir voices && cd voices
$ base=https://huggingface.co/rhasspy/piper-voices/resolve/main
$ for v in fr/fr_FR/siwis/medium/fr_FR-siwis-medium en/en_GB/cori/medium/en_GB-cori-medium; do
    curl -fLO "$base/$v.onnx" && curl -fLO "$base/$v.onnx.json"; done
$ ./clapier … --piper /opt/piper/bin/piper-tts --voices /opt/piper/voices   # lame on the PATH, or --lame
```

Without them, nothing that needs a voice is offered. Each medium voice
is 60 MB; Piper and its runtime about 65 MB, plus Python.

**What it costs the machine, measured** (2026-12-05, `fr_FR-siwis-medium`,
on an Apple M1 Max; a modest x86_64 core is slower, perhaps two to three
times): Piper starts in 0.5 s; an hour said takes 1.25 s and 175 MB at
most, 174 characters 2.7 s and 303 MB, and nothing once said: what is
said is kept, and every rabbit is served the same file. Bounded by
design: one sentence at a time and eight waiting at most, at the lowest
CPU priority (`nice -n 19`), 45 seconds at most; the next hour made ahead
from ten to the hour (no burst at :00, however many rabbits); typed
sentences 200 characters at most, twenty an hour per household. No Piper
stays resident between sentences (it would keep 310 MB). A systemd unit
may add `CPUQuota=50%` for clapier and its voice together.

## The burrow's files

```
overlay/common/vl/            what every rabbit may ask for
overlay/common/vl/fw/         firmware images (raw, as the rabbits fetch them)
overlay/common/vl/sound/      MP3s every household here may play (the operator's)
overlay/households/<id>/vl/   a household's sounds and images, for its rabbits only
overlay/rabbits/<mac>/vl/     one rabbit's own: its bc.jsp, its choreographies
overlay/rabbits/<mac>/name    what you called it
overlay/rabbits/<mac>/ears-up where its ears stand when they are up
overlay/common/vl/.voice/     what the voice said for everyone (the hours), kept 40 days
overlay/households/<id>/vl/.voice/  what was typed for a household's rabbits, kept a day
overlay/state/clapier.db      accounts, households, sessions, the audit trail (SQLite, private)
```

A rabbit's own file wins over its household's, which wins over the
tribe's, which wins over the base tree (`--root`, the original Violet tree if you serve one). The web
app answers at `/`, `/wake`, `/account`, `/household`, the door (`/signin`,
`/register`) and the pages a link opens (`/join`, `/verify`, `/recover`), its
JSON under `/api`, its files under `/assets`; `/health` answers `ok`. Signed
out on a hosted clapier, `/` is the landing (what clapier is), also at
`/about` for anyone: the only pages search engines are let to keep.

## Accounts, and a clapier for many households

The same program serves a home and a host. At home, nothing to set: the
first visitor makes the account. Accounts live in
`overlay/state/clapier.db` (SQLite); to back them up while clapier runs,
`./clapier --overlay overlay --backup backup.db`, then copy the overlay's
other folders; lost every way in, run
`./clapier --overlay overlay --recovery-codes-for <name>` for new codes.

Hosted for many households, behind an HTTPS proxy:

```console
$ ./clapier --hosted --public-origin https://clapier.example \
    --jmap-url https://mail.example.org --jmap-from clapier@example.org \
    --jmap-token-file /etc/clapier/jmap-token --overlay /srv/clapier
```

`--hosted` signs in with passkeys only (`--passwords on` keeps them),
asks every account for an address and has it proven before the account
claims a rabbit or keeps a file (`--email optional`), keeps each
household to 50 MB (`--quota-mb`), takes registrations from anybody when
it sends mail (`--registration invite` closes them), forgets accounts
whose address is never proven after two days, and asks the first visitor
for the code clapier prints at start. Mail (address checks, recovery
links, notices, invitations) goes through the operator's own JMAP server,
a Stalwart API key as its token; without one, nothing that needs mail is
offered. How it works: [docs/accounts.md](docs/accounts.md); what is
kept and for how long: [docs/privacy.md](docs/privacy.md). Behind Caddy,
the rabbits on plain HTTP and the browsers on HTTPS, as the first
community clapier runs: [docs/hosting.md](docs/hosting.md).

## From source

```console
$ cd web && bun install && bun run build && cd ..   # the web app, embedded at build time
$ cargo build --release
$ ./target/release/clapier --bind 0.0.0.0:8080 --overlay garenne/overlay
```

Or `just serve`. On a Raspberry Pi 1 (Alpine/OpenRC):
`PI_HOST=root@<pi> just pi` cross-builds and installs the service,
which then answers at `http://clapier.local/` (mDNS through avahi).
`./garenne/build.sh test` runs the rabbit's golden suite,
`./garenne/build.sh` builds its brain.

`just check` runs what CI runs: fmt, clippy and tests for the server,
svelte-check, the i18n and CSS checks and the tests for the web app;
`just deny` and `just vet` guard the supply chain; `just release X.Y.Z`
cuts a release.

## Architecture

```
crates/clapier         the server: CLI, router, JSON API, fleet listener, the rabbit remote
crates/clapier-vl      the file service in the rabbit's 2006 HTTP dialect
crates/clapier-pages   the embedded web app, directory listings
crates/clapier-fleet   the fleet register, learned from the wire
crates/clapier-accounts  accounts, households, the rabbits they own, their storage
crates/clapier-line the line a rabbit opens home, the server's half
crates/clapier-*       journal, choreography encoder, firmware flasher
web/                   the web app: Svelte 5, Bits UI, Paraglide (fr, en)
i18n/                  its messages
garenne/               the rabbit's application (Metal bytecode, own IP stack)
docs/violet/           the original Violet and Metal documentation
```

## Standing on friendly shoulders

[Sylvain Huet](https://www.sylvain-huet.com) and the Violet team made the
rabbit and released its [sources](https://code.google.com/archive/p/nabaztag-source-code/source/default/source)
(preserved on [the Violet shelf](docs/violet/README.md));
[RedoXyde's nabgcc](https://github.com/RedoXyde/nabgcc) kept the firmware
alive; [ServerlessNabaztag](https://github.com/andreax79/ServerlessNabaztag)
showed the way.

## License

MIT. Fonts: Cal Sans and Borel (OFL 1.1, in `web/src/fonts`), Fraunces
(OFL 1.1).

### Credits for the services

- **Weather data by [Open-Meteo.com](https://open-meteo.com/)**, CC BY 4.0;
  places from [GeoNames](https://www.geonames.org/), CC BY 4.0.
- **The French voice**, Piper's `fr_FR-siwis-medium`: trained on [The
  SIWIS French Speech Synthesis Database](https://datashare.ed.ac.uk/handle/10283/2353)
  (J. Yamagishi, P.-E. Honnet, P. Garner, A. Lazaridis; University of
  Edinburgh, CSTR), CC BY 4.0 as its model card says, fine-tuned from a
  voice of Cori Samuel (below).
- **The English voice**, Piper's `en_GB-cori-medium`: trained on the
  [Hi-Fi Multi-Speaker English TTS Dataset](https://www.openslr.org/109/)
  (NVIDIA; E. Bakhturina, V. Lavrukhin, B. Ginsburg, Y. Zhang), read by
  Cori Samuel for LibriVox, CC BY 4.0.
- [Piper](https://github.com/OHF-Voice/piper1-gpl) (GPL-3.0-or-later) and
  [LAME](https://lame.sourceforge.io/) (LGPL) are run beside clapier, not
  part of it.

The web app credits each voice and the weather where they are used.
