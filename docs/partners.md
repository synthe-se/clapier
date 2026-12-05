# Rabbits paired: "mariage d'oreilles", and messages between them

Two rabbits are paired; when someone moves one rabbit's ears by hand, the
other's ears go to the same place. A person may also send a short voice,
or a sound of their library, through one of their rabbits to its partner.
This is what made the Nabaztag known; Violet's service is the reference
for the behaviour only (none of its code is used: it has no licence).

The pieces: garenne's ears (`garenne/ears.mtl`, `app.mtl`), the burrow's
relay (`crates/clapier/src/partners.rs`), the relations between households
(`relations.rs`, `crates/clapier-accounts/src/store/partners.rs`,
migration 7), the messages (`messages.rs`), and the web app's "Ear pairing"
on each rabbit and its "Friendly households" page (`/friends`).

## What the rabbit says

An ear's sensor counts holes, not their direction: once a hand turns an
ear, the rabbit no longer knows where it is. So garenne waits until the
ear has been still for a second (the hand let go), drives it forward to its
notch counting the holes, which says where the hand left it, and takes it
back there: one turn, two when the notch was less than three holes away
(the notch is told from the rhythm of the holes, which needs three first).
It then says, once for both ears:

- over its line, an EVENT `ears A B` (`docs/line.md`);
- on its log channel at home, `ears: A B`.

`A` is ear 0, `B` ear 1, in the rabbit's own positions (0..16), `-` for an
ear it does not know (never found since it started, or held by a hand while
the motor looked). The report leaves when the notch is found, so the
partner starts moving while this rabbit goes back.

From the hand letting go to the report: one second, then the holes up to
the notch at about 160 ms each: 1.2 to 4.5 s, the worst case a second turn.
This is the hardware's: a hand cannot be read as it turns.

Never reported: a move the motor drove (an order, the dance, the ears
perking while it speaks), nor a hole counted within 400 ms of the motor
stopping (its own momentum; counted as the motor's). A touch is said
once (`ear N`, as before), however long the hand plays.

The `ears A B` verb takes `-` for an ear to leave where it is.

## What the burrow does

On `ears A B` from rabbit X (`partners::heard`):

1. **Echo guard**: X was moved by its partner within the last 10 s: its
   report is its own motors' doing; dropped (the hint says "echo").
2. **Its partner** Y, from the store (one partner at most).
3. **Reachable?** Y's line is up, or Y was heard on the home network within
   10 s. Otherwise Y is passed over: nothing is kept for later.
4. **Calibration**: each rabbit's "ears up" (`rabbits/<mac>/ears-up`, the
   app's "Both ears are up now"): `target = A - up(X) + up(Y)` modulo 17,
   per ear; `-` stays `-`.
5. **One order**, `ears T0 T1`, through `clapier::order` (the line, or the
   control port on the home network), marked as driven by its partner for
   the echo guard; within a second of the report (measured in the tests:
   well under).

A line is heard **only when keyed**: on an open line anyone may call in a
rabbit's name (docs/line.md) and say its ears were moved, and would move
its partner's; what an open line says of ears goes nowhere. At home, a
rabbit holding its line is heard on its line only (the broadcast is not
keyed); one without its line is heard on the log channel, by its address
in the fleet register, and reached on its control port.

The live hint: the burrow keeps, in memory, the last move each rabbit's
hand made and what became of it (followed, away, silent, echo); the web
app asks `/api/partners` every three seconds while the page is looked at.

## Who may pair what

- **Within one household**: an owner pairs two of its rabbits
  (`POST /api/rabbits/{mac}/partner {partner}`), and unpairs
  (`DELETE`). A member sees the pair and sends messages, pairs nothing.
- **Across two households**, on a relation:
  - an owner makes an invitation: a code (`XXXX-XXXX-XXXX`, 60 random bits,
    Crockford's base 32, kept as a digest) and a link carrying it
    (`/friends#CODE`), shown once, used once, within a week;
  - an owner of another household opens it: it sees the inviting
    household's name, nothing else; accepts, declines, or declines and
    blocks;
  - once accepted, each side offers one of its rabbits; when both have,
    they are paired. Each side sees the other household's name and the
    name of the rabbit it offered, never its MAC nor anything else;
  - either side withdraws its rabbit, ends the relation (every pair on it
    goes), or ends it and blocks.
- **Blocks**: an invitation from a household one blocked is refused
  (`relation_blocked`, said to the one who blocked); an invitation from one
  who blocked you, taken by you, is "unknown", as if it did not exist.
- **The wall**: a rabbit of another household, or nobody's, is
  `unknown_rabbit` to every route; nobody drives a rabbit through a pair
  their household is not in; a rabbit let go or a household deleted takes
  its pairs, offers and relations with it (foreign keys).
- Taking codes is limited (20 per quarter of an hour, per account and per
  address); making them, 20 an hour.

## Messages

`PUT /api/rabbits/{mac}/message` (a WAV) or `POST` (a sound of the
library), through the person's rabbit `mac`, to its partner:

- **The voice.** The browser records (`MediaRecorder`), or takes a
  recording the person picks (a phone's voice memo), decodes and resamples
  it with Web Audio (no library) to 16-bit PCM, mono, 32 kHz, the first 20
  seconds, and sends a WAV. The burrow reads it in its household's upload
  turn (one at a time a household, four on the whole clapier, as a sound
  or an image: docs/accounts.md), after it knows the message may go (a
  partner, awake, the sender within their count), checks it (that shape,
  20 s at most, 1.3 MB) and makes it the MP3 a rabbit plays with **LAME, run as a
  separate program** (LGPL, never linked), exactly as the services' voice
  does: `lame --quiet -t -m m --resample 32 --cbr -b 48`, at the lowest
  priority (`nice -n 19`), one at a time, killed after 30 s, its output
  capped and checked to look like an MP3, its files removed whatever
  happens. `--lame` (or `CLAPIER_LAME`, default `lame`) names it; it is
  found at start (`lame --version`). **Without LAME there is no voice**:
  `/api/partners` says `voice: false`, the web app offers library sounds
  only, and a voice is refused (`no_encoder`). On a Raspberry Pi:
  `apt install lame`.
  (A pure-Rust encoder, audio2mp3-core, was tried and set aside: one
  release, four days of history, no track record for what members upload.)
- **Recording in the browser needs a secure page** (HTTPS, or the
  clapier opened on the very machine it runs on): a home clapier on plain
  HTTP offers to pick a recording instead.
- **Where it waits**: the partner's own folder, `rabbits/<mac>/vl/msg/`,
  which only that rabbit's fetches reach (with its ticket from outside a
  home network); the last three are kept.
- **Now or never**: a partner away is said so (`rabbit_away`); nothing is
  queued.
- 30 messages per person per ten minutes.

## Trying it without rabbits

```console
$ cargo run -p clapier -- --bind 127.0.0.1:8099 --overlay /tmp/burrow --pulse-port 0
$ cargo run -p clapier --example two_rabbits -- 127.0.0.1:8099 0019db000001 0019db000003
```

The rabbits must be owned first (a folder each under
`/tmp/burrow/rabbits/` before the first account is made: it takes them
over). Each stand-in calls home as garenne does, is handed its key, calls
again keyed, pulses, and prints every order. Pair them on the page, then
type `1 6 2` (a hand left rabbit 1's ears at 6 and 2): rabbit 2 is ordered
there at once, and both tiles say so; `2 echo` has rabbit 2 report the pose
it was moved to, which the burrow ignores. `--pulse-port 0` keeps the
burrow deaf to the real rabbits of the house.

## Not done

- **A message from the rabbit itself** (a long press on its head records
  and sends to its partner, as Violet's did). The natives exist (`recStart`,
  `recStop`: the codec records IMA ADPCM, in the firmware and in lapin;
  the emulator records its microphone), but garenne has no recording, no
  HTTP upload (its client only GETs), and the long press is its reboot
  lever, the one way back that needs no network: the gesture is to be
  decided first. Then: record into a bounded buffer (8 kHz, 4 bits: 4 KB a
  second), upload it to the burrow, which wraps it as an IMA ADPCM WAV (the
  codec plays those) or makes it an MP3, and has the partner play it.
- **Sleep**: a partner "away" is one without its line and not heard for
  ten seconds; a rabbit's sleeping hours, when they exist, should count as
  away too.
- Nothing here has run on a real rabbit yet.
