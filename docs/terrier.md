# The terrier: the line a rabbit opens to its clapier

A home router lets nothing in. So the rabbit calls: it opens one TCP
connection to the clapier its settings name and keeps it open, and
everything between them travels over it, both ways. A clapier at home
may still reach a rabbit on its LAN the old way (UDP control port 9998,
the rabbit's `/status` page); a clapier on the internet only has the
line.

The rabbit's half is `garenne/terrier.mtl`, the server's
`crates/clapier-terrier` (wired in `crates/clapier/src/terrier.rs`).

## The call

garenne resolves the server's name if it has one (`garenne/net/dns.mtl`,
below), connects to the port its bytecode came from (80 unless the
settings say otherwise) and sends:

```
GET /vl/terrier?m=<mac, 12 hex>&v=<garenne version>&n=<nonce, 16 hex>&k=<key id, 8 hex | 0> HTTP/1.1
Host: <the server, as the settings name it>
User-Agent: garenne/0.16.0
Connection: Upgrade
Upgrade: terrier/1
```

- `101 Switching Protocols` (`Upgrade: terrier/1`): the line is open,
  frames follow, the server's first.
- `400`: the call is malformed. `403`: the server does not know the
  key the rabbit holds, or holds one for it that the rabbit did not
  present. The rabbit calls again in ten minutes.
- `429` or `503`, with `Retry-After`: too many calls from this address,
  or the server is full. The rabbit waits that long, plus up to a
  quarter more at random.
- Anything else (an older clapier answers `404`): the server does not
  speak terrier. The rabbit calls again in ten minutes; everything else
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
(`terrier/1`) and in the WELCOME; a new version is a new token.

Every verb of the control port works over the line, through the same
table (`ctl_exec` in `garenne/ctl.mtl`): `ping`, `color`, `led`, `ears`,
`play`, `stop`, `vol`, `dance`, `chor`, `fw`, `fwcheck`, `server`,
`reboot`, `conf`, `lapin`, `heap`, plus `status` (the status page's
lines), `terrier` (the line's own state) and `unpair`.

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
`cargo run --release -p clapier --example terrier_load -- 1000` (one
machine, the rabbits' half in the same process): about 11 KB of memory
a line, a thousand keyed lines up in 0.11 s, an order to all thousand at
once answered in 40 ms. Their keepalives are twenty small frames a
second.

## Names

The settings' server may be a name (`clapier.example.org/vl`), as the
boot always allowed. garenne asks the resolver the boot's DHCP lease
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
  (`Data::claim`), destroyed when it is let go, kept in
  `state/clapier.json`. clapier hands it to the rabbit in a KEY frame,
  over the line that just proved the claim; the rabbit keeps it in its
  settings sector (offset 0xE00, 40 bytes: `TER1`, a mark of the
  server's name and port, the key) and answers `ok key <id>`. It
  presents it by its id (`k`: 4 bytes of its SHA-256), never itself.
  Tied to the server's name: a rabbit that moves house starts without
  one.
- **Each call.** `Ks = HMAC-SHA256(K, "terrier1" ‖ MAC ‖ Nr ‖ Ns)`, the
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
- **When keys are given.** After a claim, on the line that proved it
  (`claim` then `terrier::hand_key`). At home, also to an owned rabbit
  that calls without its key (claimed while away, or taken over by the
  first account): trust on first contact, right where a stranger cannot
  call first. A hosted clapier (`--hosted`) gives keys after a claim
  only.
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
- **Proof of presence.** `claim NONCE`: the body lights blink, the
  rabbit waits 45 s for a press on its head, then answers `claim
  pressed`, followed when it holds a key by 16 bytes of
  `HMAC-SHA256(K, "claim" ‖ MAC ‖ NONCE)`. A rabbit claimable has no key
  on the server's side, so today the press stands on two things: it is
  said by the line the rabbit opened, and the accounts require the
  person near the rabbit (the same public address: the household's
  router). Someone calling in the rabbit's name from elsewhere is not
  near; someone on the same network is within the household's walls.
- **Its files.** A rabbit with its key adds to every fetch the ticket
  it gives (`&t=`, 16 bytes of `HMAC-SHA256(K, "terrier ticket")`).
  From outside a home network, clapier serves a household's files only
  to a fetch carrying the right ticket; on a home network, the MAC
  still suffices, as before. The bytecode itself (`bc.jsp`, fetched by
  the boot, which knows no key) and the tribe's files are anyone's.

What an attacker can do, honestly:

| Who | Can | Cannot |
|---|---|---|
| Anyone on the internet, off the path | call in a rabbit's name (its MAC is printed under it) | get a line in the name of a keyed rabbit, nor push it aside; inject into a line (the TCP sequence numbers are unguessable from afar); order a keyed rabbit |
| Anyone, on the internet, knowing a rabbit's MAC | fetch the tribe's files and the rabbit's bytecode; hold an open line in the name of a rabbit nobody owns | claim it (they are not near the person); fetch its household's files (no ticket); take its key |
| A passive observer on the path (the Wi-Fi, the ISP) | read everything: orders, statuses, events, the rabbit's MAC, its ticket, its sounds, and the key when it is handed over | forge a call or an order without having seen the key's handover |
| An active attacker on the path | everything: the rabbit fetches its bytecode over plain HTTP at every start, so whoever can rewrite that fetch runs their own code on the rabbit; until then, drop or delay the line, and inject frames the rabbit does not check (pings, byes) | inject an order on a keyed line between two starts without the key |

The last row is the real ceiling, and it is not the line's: it is the
boot's unauthenticated fetch of `bc.jsp`. Closing it takes the firmware.

## What lapin could add (proposed, not depended on)

- **A native HMAC-SHA256** (`hmacSha256 key msg` → 32 bytes). lapin
  already carries SHA-256 for WPA3: the native would cost microseconds
  where bytecode costs 133 ms a block, and every frame could be tagged
  without a pause in the sound. The frame format already has room: the
  flag is per frame, the policy (which frames must be tagged) is the
  receiver's, and a garenne that finds the native can tag everything.
- **A signed `bc.jsp`.** lapin also carries P-256: the boot bytecode
  could refuse a bytecode not signed by its server's key (ECDSA, the
  public key kept beside the server's address in the settings). That,
  not the line, is what would stand against an attacker on the path.
- **A reserved slot.** garenne keeps its key at 0xE00 in the settings
  sector, clear of Violet's 226 bytes, lapin's identity card (0xF00)
  and its last word; lapin should not use it.

## Where the accounts meet the lines

- `clapier::order(app, mac, cmd)` is the one door to a rabbit, called
  after the accounts decided the person may: `orders::send` takes the
  line when there is one, the LAN control port when the rabbit lives on
  a private network, and nothing else.
- `terrier::StoreKeyring` reads the rabbits' keys from the accounts'
  store and never makes one; `Hub::give_key` hands one over a line.
- `claim.rs`: a claim by the button sends `claim NONCE` over the line
  and settles on the rabbit's answer, or on a press said as an event or
  on the LAN's log channel; a settled claim hands the new key over.
  `leave.rs`: a release first has the rabbit `unpair`.
- `serve_content`: a household's files need the ticket from outside a
  home network.
