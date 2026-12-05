# The line: what a rabbit opens to its clapier

A home router lets nothing in. So the rabbit calls: it opens one TCP
connection to the clapier its settings name and keeps it open, and
everything between them travels over it, both ways. A clapier at home
may still reach a rabbit on its LAN the old way (UDP control port 9998,
the rabbit's `/status` page); a clapier on the internet only has the
line.

The rabbit's half is `garenne/line.mtl`, the server's
`crates/clapier-line` (wired in `crates/clapier/src/line.rs`).

## The call

garenne resolves the server's name if it has one (`garenne/net/dns.mtl`,
below), connects to the port its bytecode came from (80 unless the
settings say otherwise) and sends:

```
GET /vl/line?m=<mac, 12 hex>&v=<garenne version>&n=<nonce, 16 hex>&k=<key id, 8 hex | 0> HTTP/1.1
Host: <the server, as the settings name it>
User-Agent: garenne/0.16.0
Connection: Upgrade
Upgrade: clapier/1
```

- `101 Switching Protocols` (`Upgrade: clapier/1`): the line is open,
  frames follow, the server's first.
- `400`: the call is malformed. The rabbit calls again in ten minutes.
- `429` or `503`, with `Retry-After`: too many calls from this address,
  or the server is full. The rabbit waits that long, plus up to a
  quarter more at random.
- Anything else (an older clapier answers `404`): the server does not
  speak `clapier/1`. The rabbit calls again in ten minutes; everything else
  it does is unchanged.

It is an HTTP upgrade so that the line uses the port the server already
serves, and crosses the reverse proxies a hosted clapier sits behind
(they must pass `Upgrade`; most do for WebSocket already).

## Frames

After the upgrade, both ways:

```
offset  size
0       1      type
1       1      flags: bit 0, a tag follows the body
2       2      body length, big-endian, at most 1024
4       2      number of this frame in its direction, from 1, no gaps
6       2      number of the frame this one answers, 0 if none
8       len    body
8+len   16     tag, when flagged
```

| Type | From | Body |
|---|---|---|
| 1 WELCOME | server, first | version (1), auth (0 open, 1 keyed), keepalive in seconds (2 bytes), server nonce (8 bytes), free text |
| 2 HELLO | rabbit, first | `garenne <version>`; tagged on a keyed line |
| 3 ORDER | server | a verb, exactly as the control port takes it (`color 7c5cff`, `play /vl/...`, `status`) |
| 4 ANSWER | rabbit | the verb's reply, as the control port gives it |
| 5 EVENT | rabbit | a line of text: `button click`, `button double`, `button long`, `ear 0`, `log <line>` |
| 6 PING | either | empty, or the rabbit's pulse line (`garenne 0.16.0 up=12s link=4 mac=... fw=... ip=...`) |
| 7 PONG | either | empty; answers a PING |
| 8 BYE | either | 2 bytes: seconds before calling again (0: the caller's own pause), then a reason |
| 9 KEY | server | the rabbit's key, 32 bytes |

A receiver ignores a type it does not know; a later version may add
some. A frame out of its number, a body over 1024 bytes, or a tag that
does not verify ends the line. The version is in the upgrade token
(`clapier/1`) and in the WELCOME; a new version is a new token.

Every verb of the control port works over the line, through the same
table (`ctl_exec` in `garenne/ctl.mtl`): `ping`, `color`, `led`, `ears`,
`play`, `stop`, `vol`, `dance`, `chor`, `fw`, `fwcheck`, `server`,
`reboot`, `conf`, `lapin`, `heap`, plus `status` (the status page's
lines), `line` (the line's own state) and `unpair`.

## Keeping it, losing it, calling again

The rabbit sends a PING when it has sent nothing for the keepalive the
WELCOME asked (50 s from clapier); its pulse rides it, instead of the
two-second broadcast a LAN clapier hears. The server takes a line that
has said nothing for two keepalives and 20 s for dead.

A line that drops is noticed by the rabbit at its next frame: its TCP
gives up after six retransmissions, under three seconds. It calls again
after a pause that doubles from 2 s to 5 minutes, drawn at random in its
upper half, so that a thousand rabbits do not come back in step to a
server that restarts; a line that stayed up a minute resets the pause.
The first call after a start waits 3 to 8 s. A server going down sends
every line a BYE asking for 30 to 60 s, spread at random.

## Kept, not polled

Measured in the emulator (nabemu, lapin, garenne 0.16, the real clapier
over the emulated Wi-Fi):

- an order over a keyed line, from the web app's API call to its
  answer: 300 to 320 ms, of which about 265 ms is the rabbit checking
  the order's tag;
- one poll (a fresh TCP connection, a GET, its answer, the close): 43 ms
  of exchanges each time, and an order then waits half a period on
  average: one second of delay costs a poll every two seconds, thirty a
  minute, each a connection and its frames on a half-duplex radio,
  where the line costs one small frame each way every fifty seconds.

A held connection costs the rabbit one TCP connection record and a
buffer of at most one frame. On the server, measured with
`cargo run --release -p clapier --example line_load -- 1000` (one
machine, the rabbits' half in the same process): about 11 KB of memory
a line, a thousand keyed lines up in 0.11 s, an order to all thousand at
once answered in 40 ms. Their keepalives are twenty small frames a
second.

## Names

The settings' server may be a name (`clapier.example.org/vl`), as the
boot always allowed. Its path may carry a claim token
(`clapier.example.org/vl/c/<token>`): the boot fetches its bytecode
under it, and garenne calls its line there too (`/vl/c/<token>/line`),
everything else at `/vl/...` as always. garenne asks the resolver the boot's DHCP lease
handed over, then the gateway if it is another machine; each three
times, one, two then four seconds apart. Answers are kept for their TTL
held between a minute and an hour. When no resolver answers, an expired
answer is used for up to a day (RFC 8767), and a name that failed is
not asked again for 30 s. Query IDs and source ports are random, and
only an answer from the resolver asked, to the port asked from,
repeating the question, is heard.

A dotted quad never asks anything: a rabbit on a LAN clapier behaves
exactly as before. A `.local` name cannot work (only multicast DNS
answers those); clapier refuses it in `--advertise` and the `server`
verb.

A server beyond the rabbit's subnet is reached through its gateway
(garenne 0.15 sent everything to the destination's own MAC, which only
works on the LAN).

## Keys: what is proved, and what is not

The rabbit cannot do TLS: nothing on the line is secret. What a key
buys is authenticity: the server knows which rabbit is calling, and the
rabbit knows it talks to the server that gave it its key.

- **The key.** The accounts' rabbit key (`docs/accounts.md`): 32
  random bytes issued when a household claims the rabbit
  (`Db::claim`), destroyed when it is let go, kept in
  `state/clapier.json`. clapier hands it to the rabbit in a KEY frame,
  over the line that just proved the claim; the rabbit keeps it in its
  settings sector (offset 0xE00, 40 bytes: `TER1`, a mark of the
  server's name and port, the key) and answers `ok key <id>`. It
  presents it by its id (`k`: 4 bytes of its SHA-256), never itself.
  Tied to the server's name: a rabbit that moves house starts without
  one.
- **Each call.** `Ks = HMAC-SHA256(K, "clapier1" ‖ MAC ‖ Nr ‖ Ns)`, the
  rabbit's nonce from its request, the server's from its WELCOME. The
  server tags its WELCOME under `Ks`, the rabbit its HELLO: each proves
  it holds `K`, fresh to this call. A tag is the first 16 bytes of
  `HMAC-SHA256(Ks, direction ‖ header ‖ body)`, the direction "S" or
  "R": a frame cannot be replayed (its number is in the header, and
  `Ks` changes every call), moved, or sent back.
- **Which frames.** The server tags everything it sends on a keyed
  line. The rabbit checks the frames that carry authority (WELCOME,
  ORDER, KEY) and refuses them untagged; it tags its HELLO. A SHA-256
  block costs its VM about 133 ms (measured: ten HMACs of a 40-byte
  frame, 2.65 s; `garenne-ctl bench`), the VM stops meanwhile, sound
  included, and a status answer would be nine blocks: the rest rides on
  the TCP connection the handshake opened, whose initial sequence number
  the rabbit draws from a generator each call reseeds. A keyed call
  costs about eleven blocks (1.5 s) once, nine (1.2 s) after; the rabbit
  makes none while it speaks.
- **Every frame, on lapin 0.2.** A garenne whose firmware's identity
  card says lapin 0.2 or later (`LAPN lapin0.2 ...`, `card_has_natives`)
  takes HMAC-SHA256, SHA-256 and the constant-time comparison from the
  firmware (`hmacSha256`, `sha256`, `cteq`: well under a millisecond a
  frame) and then tags every frame it sends and checks every frame it
  receives. It says so in its HELLO, `garenne 0.18.0 tag=all`, which its
  tag vouches for; from then on the server ends the line at an untagged
  frame from it (`clapier-line`, `tags_all`). Both ways compatible: an
  older server tags everything on a keyed line already and checks any
  tagged frame, and reads nothing of the HELLO's text; an older garenne,
  or this one on r3 or lapin 0.1, says nothing and is held to its HELLO
  as before. The wire, the version (`clapier/1`) and the keys are
  unchanged.
- **When keys are given.** After a claim, on the line that proved it,
  by that line's id (`Hub::give_key_on`, `line::hand_key_on`): a line
  that took over the MAC since gets nothing. At home, also to an owned
  rabbit that calls without its key (claimed while away, or taken over by
  the first account), only from a private address and only when no other
  open line disputes its MAC (`line::first_contact_ok`). A hosted
  clapier (`--hosted`) gives keys after a claim only, and claims there
  are by token only (`docs/accounts.md`, "Proof of presence").
- **A rabbit nobody owns** has no key: its line is open, as the LAN's
  control port always was. The accounts send it nothing but a claim's
  lights and the `claim` verb; it pulses, says its presses and events,
  and fetches the tribe's files.
- **A rabbit with a key its clapier does not hold** (let go while
  away, claimed again elsewhere): the server admits an open line, and
  the rabbit takes on it only what a claim asks (`led`, `claim`,
  `ping`, `dance`), and a new key only within two minutes of a press
  on its head during a `claim`. clapier, on its side, sends an owned
  rabbit on a line its key did not open nothing but those. Letting a
  rabbit go first tells it, over its keyed line, to `unpair`.
- **Proof of presence.** A rabbit claimable has no key on the server's
  side: nothing on its open line tells it from someone calling in its
  name, and an address proves nothing on the internet (anyone may call
  in a MAC's name from their own address, then sign in from it). The
  proof is a **claim token** its own setup page was given, in its server
  field: the rabbit calls `/vl/c/<token>/line`, and that line, by its
  id, is the one claimed and handed the key (`docs/accounts.md`). At
  home, a claim by the button also works: `claim NONCE` over the line
  that was up when the claim began, the body lights blink, the rabbit
  waits 45 s for a press on its head, then answers `claim pressed`
  (followed, when it holds a key, by 16 bytes of
  `HMAC-SHA256(K, "claim" ‖ MAC ‖ NONCE)`); the answer counts on that
  line only, and a `button click` event counts for nothing.
- **Its files.** A rabbit with its key adds to every fetch the ticket
  it gives (`&t=`, 16 bytes of `HMAC-SHA256(K, "clapier ticket")`).
  From outside a home network, clapier serves a household's files only
  to a fetch carrying the right ticket; on a home network, the MAC
  still suffices, as before. The bytecode itself (`bc.jsp`, fetched by
  the boot, which knows no key) and the tribe's files are anyone's.

What an attacker can do, honestly:

| Who | Can | Cannot |
|---|---|---|
| Anyone on the internet, off the path | call in a rabbit's name (its MAC is printed under it) | get a line in the name of a keyed rabbit, nor push it aside; inject into a line (the TCP sequence numbers are unguessable from afar); order a keyed rabbit |
| Anyone, on the internet, knowing a rabbit's MAC | fetch the tribe's files and the rabbit's bytecode; hold an open line in the name of a rabbit nobody owns (two such lines make the MAC contested: logged, no claim by button or colours for 15 min); send it at most 4 frames a second | claim it (only a token proves presence, and it never left the household's phone and the rabbit's setup page); move its address while its line is up; speak for another MAC through a pulse; fetch its household's files (no ticket); take its key, or the key of a household re-pairing it |
| A passive observer on the path (the Wi-Fi, the ISP) | read everything: orders, statuses, events, the rabbit's MAC, its ticket, its sounds, a live claim token in its path, and the key when it is handed over | forge a call or an order without having seen the key's handover |
| An active attacker on the path | everything: the rabbit fetches its bytecode over plain HTTP at every start, so whoever can rewrite that fetch runs their own code on the rabbit; until then, drop or delay the line, and inject frames the rabbit does not check (pings, byes) | inject an order on a keyed line between two starts without the key |

The last row is the real ceiling, and it is not the line's: it is the
boot's unauthenticated fetch of `bc.jsp`. Closing it takes the firmware.

## Forgetting a key

From the interfaces, never by a gesture on the rabbit.

- **Let it go** (the web app, an owner): the rabbit is nobody's at
  once, its key destroyed with its ownership. If its line is up and
  keyed, it is first told to `unpair` over it. If it is away, its key
  is kept aside (`state/keys/forget`, owner-only) and the line still
  takes it at its next call, keyed, only to send it `unpair`; then the
  key is dropped and the rabbit calls back open, nobody's. Meanwhile
  the person sees the rabbit gone from their list, as for one online;
  nothing is left to do. If someone claims it before it calls, its new
  key wins and the old one is never used again: the rabbit takes a
  line restricted to a claim, and its new key after a press.
- **The rabbit's own setup page** (lapin, coming) will forget the key
  on the rabbit's side. A rabbit that calls without the key its
  household holds: at home, from the home network and its MAC not
  contested, it is given that key again at once, or its household pairs
  it again by its button (`POST /api/claim` with `proof: "button"` works
  for a household's own rabbit whose line is up and not keyed: it
  blinks, a press answers on that line, and the key it already had goes
  back over that line). Hosted, its line is open and takes nothing but a
  claim, `/api/status` shows its `line` as not keyed, and its household
  pairs it again with a claim token (set up again through its setup
  page): the line that calls with the token gets the key back.

## Its brain, kept current

The rabbit fetches `/vl/bc.jsp` at every start (`crates/clapier/src/brain.rs`):

1. its pin: `rabbits/<mac>/vl/bc.jsp` with `rabbits/<mac>/garenne.pin`
   beside it (`just deploy <mac>`, the canary);
2. the tribe's: `common/vl/bc.jsp` (`just deploy`);
3. clapier's own `garenne.bin`, to a rabbit that names itself.

So a new clapier brings every unpinned rabbit its garenne at the
rabbit's next start, with nothing to run. A bare `bc.jsp` in a rabbit's
folder, without the pin, is the copy older clapiers left at adoption
and is passed over. A household's folder never serves code: no route
writes a `bc.jsp` anywhere, and a brain is never looked for there.

Rolling back a bad garenne: put the previous `garenne.bin` back (every
release archive has one) and restart clapier, or pin the rabbits that
need the old build. A rabbit is never bricked by its brain: the boot
fetches it again at every start.

Every `bc.jsp` is served with its signature (below).

## TLS for the line (lapin 0.2)

**What rustls offers** (0.23.46, the latest release; read on docs.rs,
not from memory): TLS 1.3 alone (`with_protocol_versions(&[&TLS13])`),
a provider cut down to one suite (`TLS13_AES_128_GCM_SHA256`) and one
group (`SECP256R1`), and RFC 7250 raw public keys on the server
(`AlwaysResolvesServerRawPublicKeys`, a `CertifiedKey` holding the
SubjectPublicKeyInfo). It has **no external PSKs**, only resumption
ones: a PSK mode would need another library, and is not needed.

**What the server does** (implemented, behind `--line-tls ADDR`):
a listener of its own, TLS 1.3 only, AES-128-GCM with SHA-256, P-256
for the exchange, the server presenting its **line key** (ECDSA P-256,
long-lived) as a raw public key. No certificate, nothing that renews,
nothing a CA vouches for. A rabbit pins the key: the pin is the
SHA-256 of its SubjectPublicKeyInfo. The port serves the same routes
as the plain one: the rabbit's call (`/vl/line`, then frames inside
TLS) and its fetches. Handshakes run each on its own task, ten seconds
at most.

- **At home** (plain HTTP on a LAN today): `--line-tls 0.0.0.0:4434`
  beside `--bind`. Nothing else changes.
- **Hosted behind Caddy**: Caddy keeps its renewing certificates for
  browsers on 443 and proxies plain HTTP to clapier as now; the line
  over TLS does not go through Caddy: clapier's TLS port is opened to
  the internet as it is (or passed through by a layer-4 proxy). A
  rabbit cannot follow a WebPKI chain nor a key that renews every 90
  days; it pins one key that does not change.

**The pin, exactly** (`keys.rs`, `P256::pin`): SHA-256 of the line
key's DER SubjectPublicKeyInfo (91 bytes: the P-256 prefix, then the
uncompressed point), in 64 hex digits; what `openssl pkey -pubout
-outform DER | openssl dgst -sha256` gives of `line.pk8`. It is the key
the listener presents, bare (RFC 7250), so the first entry of its
Certificate message is that SPKI: what lapin hashes. `/api/wake`'s
`trust.line_pin` is that pin, and the wake page hands it to lapin 0.2
as the setup form's `x`. `crates/clapier/tests/pin.rs` checks it
against the SPKI rustls itself derives from the private key.

**What the listener speaks, against lapin's client** (nabgcc's
`docs/lapin-natives.md`, "The protocol the server must speak"): TLS 1.3
alone; `TLS_AES_128_GCM_SHA256` (lapin offers it first, then its two CCM
suites, which rustls does not have); secp256r1 alone, which lapin's
first ClientHello carries, so no HelloRetryRequest; the server's
signature `ecdsa_secp256r1_sha256`; the raw public key, which lapin
offers first in `server_certificate_type`; no session tickets (lapin
offers no PSK mode, and each ticket would be a record it deciphers for
nothing). `tests/pin.rs` holds a rustls client set as lapin is (those
suites, group and scheme only, the raw key alone, SNI, a pin check on
the first Certificate entry) and checks what it negotiates. Not tested
from Rust: the CCM suites, X.509 offered second, `record_size_limit`
(rustls ignores it and sends records of at most 16 KB, which lapin
takes), and lapin's own client, which runs in nabgcc's emulator.

**How garenne finds the port: it is 4434**, on its server's host (the
settings' server, as resolved for the plain line). The setup page's
server field is the boot's `bc.jsp` address and holds one port; lapin's
keys card holds the pin and the program key and nothing else; anything
learned over plain HTTP (the WELCOME, a header) could be removed on the
path. The port needs no proof (the pin proves the server, whatever the
port), and a fixed one leaves nothing to remove. (garenne's side:
`garenne/tls.mtl`, on the `tlsline` branch.)

- **A rabbit that holds a pin never uses the plain line**, whatever
  happens: a port blocked, a handshake that fails (a wrong pin, -42; an
  impostor, -51; a downgrade, -70; any alert) is a line down, called
  again after its pause, over TLS. No first-use fallback: a blocked port
  must not downgrade a rabbit given a pin at setup.
- **A rabbit with no pin** (`tlsStart` answers -2) calls the plain line
  as today.
- clapier: `--line-tls` on 4434; hosted, TCP 4434 is opened to the
  internet straight to clapier (not through Caddy). `trust.line_tls_port`
  says the port clapier listens on, for the page and the one running it.

**Keys** (implemented, `crates/clapier/src/keys.rs`): made at the first
start, kept as PKCS#8 in `state/keys/line.pk8` and
`state/keys/bytecode.pk8`, mode 600, beside the accounts' state (back
them up with it; losing the line key strands every pinned rabbit until
it is set up again).

**Handing them to the rabbit** (implemented): `/api/wake` (the setup
page's data) carries `trust`: `line_pin` (64 hex), `line_tls_port`
(when the listener runs) and `bytecode_key`, the program key (the
uncompressed P-256 point, 130 hex). The wake page carries them from home
with lapin's image and, to a lapin of 0.2 or later, its step 5 sends
them with the Wi-Fi and the server: `x` the pin and `y` the program
key, the fields of lapin 0.2's keys card (nabgcc's `lapin/boot.patch`),
which `keysSet` keeps in the settings sector. Without them a rabbit
takes any program, as before.

**Signed programs and images** (implemented, `crates/clapier/src/signing.rs`),
as lapin 0.2 checks them (nabgcc's `docs/lapin-natives.md`):

```
body ‖ seq (4 bytes, big-endian) ‖ r (32) ‖ s (32) ‖ mark
```

ECDSA P-256 over SHA-256(body ‖ seq ‖ mark) with the program key
(`bytecode.pk8`); the mark is `LPRG` for a program, `LFWR` for a
firmware image, so one is never taken for the other.

- **`bc.jsp`**: the trailer goes *inside* the `amber` container, after
  the bytecode, and the container's length covers it: the boot keeps
  only what is inside the container and never sees the HTTP headers (the
  `x-garenne-signature` header of before was never read, and is gone).
  r3, lapin 0.1 and a rabbit given no key run the same file: their loader
  takes the bytecode's length from its own header and ignores what
  follows. Whatever the source: a pin, the tribe's, clapier's own, the
  content tree's.
- **Firmware images**: only the operator's, those of the tribe's folder
  (`common/vl/fw`, fed by `--lapin` or by hand; no route writes there):
  `/vl/fw/NAME`, the `fw` verb, the wake page's `.sim`. image ‖ trailer.
  lapin 0.2 holding a key checks it and cuts it off before writing; r3
  and lapin 0.1 write it after the image, where nothing reads it. Image
  and trailer must fit below the config sector (0x1F000): an image over
  126 904 bytes is refused (`fw_size_signed`). The `fw` verb's length
  and Adler-32 are those of the signed bytes (`just ctl fw` by hand needs
  them too). **A household's images are never signed**: a rabbit given
  the program key refuses them over the air, and its owner can still
  write anything through the setup page's update form (the button is the
  root of trust). Signing them would hand any member arbitrary code
  signed for every rabbit that trusts this clapier. For the same reason
  the wake page offers only the tribe's lapin.
- **seq, against rollback: the signed set moves together.** The set is
  every operator artifact clapier serves (its garenne, the tribe's
  `bc.jsp`, the rabbits' folders, the base tree's `bc.jsp`, the tribe's
  images), all signed at one seq, kept in the database (`signed`). When
  it changes (a new build, a new image, a build put back), the program
  key's next seq is taken (`signing_seq`, one sequence per key, programs
  and images alike) and the whole set is signed again at it. Everything
  served is thus at the highest seq ever signed: a rabbit that took an
  image at N+1 still takes garenne (also at N+1), a garenne put back
  reaches the rabbits, and each rabbit writes its flash once per change,
  never at a start that changes nothing. **Serving only reads**: the set
  is signed at start, and again only when a served operator's body is
  missing from it and the operator's files differ from the last look
  (names, sizes, times); what gets signed is found by looking at the
  operator's places, never chosen by a request, and no request writes.

**The natives** (lapin 0.2, opcodes 152 to 163): their contract is
nabgcc's `docs/lapin-natives.md`. clapier's Metal compiler knows them
(`vendor/metal`, as nabgcc's `lapin/natives.patch`), and its simulator
runs `hmacSha256`, `sha256` and `cteq` for real and the TLS natives as a
stand-in over plaintext records (`vendor/metal/compiler/mtl_simu/lapin.c`),
for garenne's suite.

Inside TLS the frames stay the same: the line's own keys still say
which rabbit is calling; TLS adds secrecy and integrity against the
path, the signature keeps the path from replacing the brain.

## What lapin added, and what it keeps clear

- **A native HMAC-SHA256**, and SHA-256 and `cteq` (lapin 0.2): every
  frame is tagged ("Every frame, on lapin 0.2").
- **Signed programs and images** (lapin 0.2): above, "Signed programs
  and images".
- **A reserved slot.** garenne keeps its key at 0xE00 in the settings
  sector, clear of Violet's 226 bytes, lapin's identity card (0xF00)
  and its last word; lapin should not use it.

## Where the accounts meet the lines

- `clapier::order(app, mac, cmd)` is the one door to a rabbit, called
  after the accounts decided the person may: `orders::send` takes the
  line when there is one, the LAN control port when the rabbit lives on
  a private network, and nothing else.
- `line::StoreKeyring` reads the rabbits' keys from the accounts'
  store and never makes one; `Hub::give_key` hands one over a line.
- `claim_token.rs`: a line that comes up with a live claim token in its
  path (`Event::Up { via, id, .. }`) is claimed, the key handed over
  that line by its id (`Hub::give_key_on`).
- `claim.rs` (home only): a claim by the button sends `claim NONCE` over
  the line that was up when it began (`Hub::order_on`, by id) and
  settles on that line's answer only, or on a press heard on the LAN's
  log channel from the rabbit's private address; a settled claim hands
  the new key over that same line.
- `line.rs`: two open lines in one name from two addresses make the MAC
  contested (`Event::Up { replaced, .. }`); a line's pulses speak for its
  own MAC only; a line says at most what `Config::open_burst` and
  `open_per_s` let it (`keyed_*` once keyed), and is closed beyond.
  `leave.rs`: a release first has the rabbit `unpair`.
- `serve_content`: a household's files need the ticket from outside a
  home network.
