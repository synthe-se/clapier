# Accounts, households and the rabbits they own

Clapier is one program for two places: a home, where it runs on a
Raspberry Pi for one family, and a host on the internet, where it runs for
many households. Both have accounts. This note says how they work and why,
for someone reading the code for the first time.

## The model, in one page

```
account ──┬── member of ──▶ household ──owns──▶ rabbit (MAC, key)
          │   (owner or member)        │
          │                            └── its files: sounds, firmware images
          ├── ways in: passkeys, a password, recovery codes
          ├── an e-mail address (optional at home), verified by a link
          └── sessions (one per device)
```

- **Account**: a person. A `login` (a name, unique on this clapier whatever
  its case), a random WebAuthn user handle, its ways in, ten recovery codes
  (kept as digests), an optional address, the language mail is written in.
  The first account of a clapier is its *admin*: it sees the requests no
  rabbit signed and invites people to the clapier itself.
- **Household**: who shares rabbits. Members are *owners* (invite, remove,
  make other owners, let a rabbit go, send it to another server, write it
  a firmware) or *members* (see and drive the rabbits, restart them, add
  sounds). Sending a rabbit to another server gives that server its
  bytecode, which is giving the rabbit away; a firmware is what it runs
  beneath: both are an owner's, like letting it go. A household always
  keeps an owner; its last member
  leaving takes it with them. A person may belong to several households
  (their own, a parent's).
- **Rabbit**: owned by one household, identified by its MAC. Every member
  sees and drives it; nobody else does, not even the admin. When a rabbit is
  claimed it gets a **key** of its own (256 bits, with a short public id),
  destroyed when the rabbit is let go. Rabbits nobody owns are not in the
  model at all: the fleet knows them from the wire.
- **Invitation**: a link (`/join#<token>`), used once within a week, into a
  household (as a member) or to the clapier (with a household of one's own).
- **Session**: one per device, opened by a passkey, a password, a recovery
  code or a recovery link. A *recovery* session lasts a quarter of an hour
  and may only add a new way in.

Relations between households: a relation is between two household ids,
proposed by one (a code used once within a week), accepted by the other,
and nothing in the model shares anything without it. Ear pairing and the
messages between paired rabbits stand on it, and a household may block
another (`docs/partners.md`; tables `relations`, `blocks`, `offers`,
`partners`, migration 7). A directory one appears in by choice is not
built.

## Where it is kept

Everything above lives in **one SQLite database**, `state/clapier.db`
inside the overlay (or `--state DIR`), the audit trail included. The
folder is created `0700`, the database `0600`. The server reaches it
through [sqlx](https://github.com/launchbadge/sqlx) on its own tokio
runtime, with SQLite built in from its sources (no system library to
match, the same on every target).

```
accounts        id, login (unique whatever its case), handle, password hash,
                locale, email, email_verified, created, admin
passkeys        id, account →, cred_id (unique), name, added, used, key (JSON)
recovery_codes  account →, digest
households      id, name, created
members         household →, account →, role (owner|member), since
rabbits         mac, household →, claimed, claimed_by →, key_id, key_secret, key_issued
invitations     id, digest, household → (or none: to the clapier), by_account →, expires
sessions        id, digest, account →, kind (full|recovery), created, seen, ip, agent
tokens          digest, account →, purpose (verify|recover), address, expires
audit           at, action, account, household, rabbit, ip   (no foreign keys)
```

Every arrow is a foreign key with `ON DELETE CASCADE` (or `SET NULL`
for who claimed a rabbit): deleting an account or a household takes what
hangs from it in the same statement. Secrets are digests, as before; a
rabbit's key is kept whole, as the server checks HMACs with it.

- **One transaction per operation.** A change begins an immediate
  transaction (`Store::write`, the write lock taken at once, so two
  writers queue rather than fail half-way), runs its rules on `Db`, and is
  kept only by `Db::commit`; a refusal, an error or an early return drops
  it, which rolls it back. A look (`Store::read`) is one deferred
  transaction: a consistent view that never waits for a writer.
- **WAL**, a **busy timeout** of five seconds, **foreign keys on**.
- **`synchronous = FULL`.** A commit waits for the disk. Changes are a
  person's gestures, a few a minute at most, and the common home is a
  Raspberry Pi on an SD card that gets unplugged: `NORMAL` keeps the
  database whole after a power cut but may lose its last commits, a claim
  among them.
- **The rabbits' keys are also kept in memory** (`Store::rabbit_key`),
  reloaded at each committed claim or release: the lines read them on
  every call a rabbit makes, without a query or a wait. If they cannot be
  read again after a change (three tries), no key at all is served, never
  a stale one (a released rabbit's key must not outlive its release),
  and they are read again every second until they are. Tested:
  `stale_keys_are_never_served`.
- **Migrations** are the numbered files of
  `crates/clapier-accounts/migrations/`, built into the program and
  applied in order at start. A released one is never edited; a change is
  a new file. A database migrated by a newer clapier (a step this one does
  not know) stops the server rather than being misread. The tests open an
  empty file, a database left at each earlier step, and a newer one.
- **A check at start**: `PRAGMA integrity_check` and
  `PRAGMA foreign_key_check`; a database that fails either is not served
  (restore a backup, below).
- **Queries are checked at compile time** against the schema
  (`sqlx::query!`), from the offline data committed in `.sqlx/`: building
  (CI, the release) needs no database and no network. After changing a
  query or adding a migration, `just sqlx` (sqlx-cli) checks them against
  a fresh database and writes `.sqlx/` anew.
- **The JSON state of the first accounts** (`state/clapier.json` and
  `state/audit.jsonl`, from before this database) is imported once into
  an empty database at start, then set aside as `*.imported`, never
  deleted: remove them yourself once the clapier runs well.

**Deletion, space and the database's routine.**
- **What is deleted is overwritten** (`secure_delete = ON`): a deleted
  account's rows, its passkeys, codes, sessions and links, a released
  rabbit's key, are zeroed where they were, also when a whole page of them
  goes to the free list. `FAST` would skip the overwrite whenever it costs
  an extra write, which is exactly when a whole page goes free; `ON`
  costs a few more page writes per deletion, which a person's gestures
  never notice.
- **The write-ahead log.** A commit first writes whole pages to
  `clapier.db-wal`; the pages a deletion zeroes reach the database at the
  next checkpoint: automatic every 256 pages (`wal_autocheckpoint`, 1 MiB),
  and a `TRUNCATE` checkpoint every hour and at clean shutdown, which
  empties the log file (`journal_size_limit` keeps it at 1 MiB at most
  otherwise). So a deleted secret leaves the database's files within the
  hour (at the next checkpoint, often sooner; one a long read keeps busy
  waits for the next). Tested: `a_deleted_secret_is_gone_from_the_file`.
- **What deletion does not reach**: backups already taken (they keep what
  they held until they are deleted), the file system's or the disk's own
  copies of old blocks (an SD card or SSD remaps writes; only an encrypted
  disk makes those unreadable), and the operator's logs.
- **Space comes back without stopping the server** (`auto_vacuum =
  INCREMENTAL`, set before the first table; migration 3 converts a
  database made before, with one `VACUUM` that is safe to interrupt and
  to run again): the hourly chore hands free pages back to the file
  system 256 at a time, the write lock released between steps, at most
  64 steps an hour, then runs `PRAGMA optimize` (the planner's
  statistics) and the `TRUNCATE` checkpoint, and records what it did
  (the `maintenance` table, kept ninety days). Tested:
  `space_comes_back_after_deletions_and_a_chore`.
- **What the operator sees**: the log at start and after each chore, and
  `clapier --overlay overlay --db-status` (size, free pages, the log's
  size, schema, `auto_vacuum`, `secure_delete`, the last maintenance).

**Backing up.** Not by copying `clapier.db` while clapier runs (a WAL
database is more than one file, and a copy may catch it mid-commit):

```console
$ ./clapier --overlay overlay --backup /backups/clapier-2026-12-01.db
```

writes a whole, consistent copy (`VACUUM INTO`), whether clapier runs or
not, then opens it and checks it whole (`integrity_check`): a copy that
would not restore is removed and the command fails. The target must not
exist yet. Keep it with a copy of the overlay's other folders (`rabbits/`,
`households/`, `common/`). To restore: stop clapier, put the copy in
place as `state/clapier.db` (and remove `clapier.db-wal` and
`clapier.db-shm` beside it), start clapier: it checks the copy, and
migrates it if it is older.

## Getting in

The page asks `GET /api/session` what this clapier offers and shows only
the ways that work **from that very page**:

| where the page is | what it offers |
|---|---|
| a secure context at the configured `--public-origin` (HTTPS, or `http://localhost`) | passkeys, the default; a password too if allowed |
| plain HTTP at home (`http://192.168.1.10`) | a password (WebAuthn does not exist there) |
| anywhere else, passwords off | a link to the public origin |

**Passkeys** use [webauthn-rs](https://github.com/kanidm/webauthn-rs)
(kanidm), the most used and audited Rust relying party, pure Rust since 0.6
(its crypto is RustCrypto through `crypto-glue`), MPL-2.0, which cargo-deny
now allows. The relying-party id and the one accepted origin come from
`--public-origin`, never from a request. Registration asks for a
discoverable credential with user verification required; several passkeys
per account; a passkey can be renamed and removed, never the last way in.
A ceremony's state stays on the server under a random id, serves once and
for five minutes: a replayed answer finds nothing, an answer signed for
another origin or relying party fails the library's checks, a signature
counter that goes backwards is refused, and the counter and backup flags
are updated after each sign-in as the spec says.

**Passwords** are Argon2id (19 MiB, 2 passes, 1 lane, the RFC 9106 second
recommendation), at least 10 characters, at most 256 bytes, no composition
rules. Hashing runs off the async threads, two at a time at most (a
Raspberry Pi 1 has 512 MB). A login that does not exist costs the same
time as one that does. A hosted clapier turns passwords off by default
(`--passwords on` to keep them); an account made with a password at home
can add a passkey once the clapier has an HTTPS origin.

**Sessions** are a random 256-bit token in a cookie, kept on the server as
its BLAKE2s digest: `HttpOnly`, `SameSite=Lax`, `Path=/`, and over HTTPS
`Secure` with the `__Host-` prefix. A session ends after 30 days unused or
a year in all; *sign out everywhere* ends them all; a new password ends the
others.

**Cross-site requests.** Every request that changes something must not be
announced by the browser as cross-site (`Sec-Fetch-Site`), must carry an
`Origin` that is this clapier's when it has one, and once signed in must
carry `x-clapier-csrf`, a value derived from the session's token that only
the page was given. JSON bodies add a fourth wall: no form can send them.

**Limits** (in memory, per sliding window): sign-in 20 tries per address
and 5 failures per login every 15 minutes; registration 5 per address and
60 in all per hour (counted whether they succeed or not); recovery links 5
per address and 3 per e-mail address per hour; claims as below. An IPv6
address counts as its /64 (`limits::by_address`): one host may take any
address of its network, and would otherwise bring a fresh budget with
each; a provider that gives a home a /56 or a /48 still gives it many,
which the limits in all are there for.

**The doors take no write lock to refuse.** The database has one writer
at a time, and each commit waits for the disk: a door anybody may knock
at must not queue its refusals behind the gestures of those signed in.
A recovery code, a link from a mail, a sign-out cookie, a recovery asked
for an address are looked up first in a read; a write is opened only
when there is a row to change (a code to spend, a link to use, a session
to close, a link to make). A failed recovery code is written to the
audit trail when its login exists, naming it, after the answer (so that
the answer's time says nothing of the login); a failed passkey sign-in
when it spent a ceremony (begun within the sign-in limit); a try that
names no one is not worth a write. Tested:
`refusals_at_the_doors_take_no_write_lock`.

**What one person can make it hold in memory** (a hosted clapier is
given 512 MiB, a Raspberry Pi 1 has as much in all):
- uploads are read four at a time on the whole clapier and one at a
  time per household, the others waiting for a turn with their bytes
  unread (two minutes, then `busy`): whoever sends slowly holds one turn
  of the four, never all; a sound is 4 MiB at most and an image a
  quarter of that, each given two minutes to arrive: 16 MiB in all;
- *Download everything* is sent as it is written, a file read 64 KiB at
  a time with four chunks waiting at most: about 320 KiB per export,
  whatever the households' files weigh;
- the setup page's lapin is found reading one image at a time, the best
  so far kept: two images in memory (124 KiB each at most).

Tested: `uploads_are_read_four_at_a_time_one_per_household_four_mib_at_most`,
`an_export_is_sent_as_it_is_written`.

**Open doors.** A hosted clapier that sends mail takes registrations from
anybody by default (`--registration invite` closes them; without mail it
is by invitation, as nothing could prove an address). What keeps that
safe, each tested in `crates/clapier/tests/doors.rs`:
- every account gives an address, and proves it (the link sent to it)
  before it may claim a rabbit, keep a sound or an image, or invite
  anyone (`email_unverified` until then; the one running the clapier is
  not asked);
- the registration limits above, per address and in all;
- a household keeps 50 MB at most (`--quota-mb`), its uploads counted
  and kept one at a time, so that several sent together cannot pass it;
- an account whose address is never proven is deleted two days after it
  was made, with its household and files, by the hourly chores: an open
  door keeps nothing of those who only passed by.

**The first account.** A clapier without accounts asks its first visitor
for one. At home that visitor must come from a local address (a home
clapier exposed to the internet by mistake cannot be taken from outside);
hosted, they must type the code clapier printed in its log at start. The
first account takes over every rabbit the burrow already knew: those with
a folder under `overlay/rabbits/`, and those heard since start. This is
the **upgrade path**: someone upgrading a home clapier opens its page,
makes their account, and finds their rabbits, names and sounds as they
were.

**Losing every way in.**
1. A recovery code (ten, shown once at creation, renewable from the
   account page) opens a recovery session.
2. On a clapier that sends mail, a link sent to the account's *verified*
   address does the same (`/recover#<token>`, single use, 30 minutes). The
   request answers the same whether an address has an account or not,
   and as fast: it is answered before the link is made and sent.
3. In a recovery session the person registers a new passkey (or, where
   passwords are allowed, sets one). **The old passkeys are removed and
   every session ends**: whoever lost them may not be the only one holding
   them. A notice goes to the verified address.
4. With no code and no address: the one running the clapier runs
   `clapier --overlay overlay --recovery-codes-for <login>`, which prints
   ten new codes (the old ones stop working). At home that is the person
   themself, with the machine; hosted, the operator, after checking who is
   asking by a way of their own.

## Mail

Optional, and absent from the interface when not configured. Clapier sends
through JMAP (RFC 8620, RFC 8621) to a mail server the operator runs:
`--jmap-url https://mail.example.org --jmap-from clapier@example.org`, with
a bearer token (a Stalwart API key: scoped and revocable on its own, the
recommended credential) in `--jmap-token-file` or `CLAPIER_JMAP_TOKEN`, or
an account and an app password over Basic (`--jmap-user`,
`--jmap-password-file` or `CLAPIER_JMAP_PASSWORD`). No secret is ever in
the repository or the logs; message bodies and links are never logged.

One message is one discovery (cached: `/.well-known/jmap`, the account that
may submit, the identity whose address is the From, the Drafts mailbox)
and one request: `Email/set` creates the message in Drafts (RFC 8621 wants
it in a mailbox; Drafts is where an unsent message belongs), and
`EmailSubmission/set` sends it with `onSuccessDestroyEmail`, so the server
keeps no copy once it is on its way. A response naming another
`sessionState`, or refusing the credentials, drops the cache. Links are
built from `--public-origin` only, never from a request's `Host`.

What is sent: a link to confirm an address (24 hours), a recovery link (30
minutes), a notice when a passkey is added or the address changes (to the
old address), an invitation when its maker gives an address. In French or
English, plain text with a minimal HTML part.

## Who sees what

Every route of the JSON API but the doors (`/api/session`, sign-in,
registration, recovery, an invitation's peek) needs a session, and every
route that names a rabbit or a household checks the person belongs to its
household. A rabbit of another household and one that does not exist get
the same `unknown_rabbit`: the wall says nothing of what is behind it.
`/api/status` answers the person's rabbits, their households' sounds and
images (and the tribe's, `overlay/common/`, which the operator shares with
everyone), the requests their rabbits made; where the burrow lives on disk
and the requests no rabbit signed, only to the admin.

What a rabbit fetches (`/vl/…`) is resolved through its own folder
(`overlay/rabbits/<mac>/vl/`), then its household's
(`overlay/households/<id>/vl/`), then the tribe's: a household's sound
reaches its rabbits and no other. A rabbit's own folder answers under
`/vl/` only: its name and ear setting are not for the wire.

`crates/clapier/tests/wall.rs` proves the wall: two accounts, two rabbits,
every route tried across, nothing signed in, a forged CSRF token, a
cross-site request.

**What is proven, and where.** The rabbit says who it is with the `m`
parameter of its requests, its MAC. A rabbit holding its key (garenne
0.16) adds the ticket the key gives it (`&t=`, `docs/line.md`): from
outside a home network a household's files go only to a fetch that
carries it. On a home network the MAC still suffices, as before.

## Claiming a rabbit

A rabbit nobody owns gets garenne at its first call and the tribe's files,
and takes no order but a claim's lights. To make it one's own, a person
signed in proves having it at hand.

### Proof of presence: what proves it, and what does not

A rabbit nobody owns has **no key**. Its MAC is printed under it, and
anything it sends can be sent by anyone in its name: a fetch with `?m=`,
a line opened in its name, a pulse, a press said on that line. So none of
those prove anything about who holds the rabbit, and neither does an
address: on the internet, anyone can fetch or call in a MAC's name from
their own address and then sign in from it. Before this was understood, a
stranger who knew a MAC could open a line in its name, start a claim by
the button from the same address, answer `claim pressed` on that line,
and be handed the rabbit and its key (or read a colour claim's lights on
it, or swap their line in during a household's re-pair and take its
existing key). That is closed, and the tests in
`crates/clapier/tests/presence.rs` keep it closed.

What a stranger on the internet cannot see is the person's phone on the
**rabbit's own Wi-Fi**, in setup mode (its head held down at power-on,
blue lights): only someone at the rabbit gets there. That is where the
proof goes.

**A claim token** (`crates/clapier/src/claim_token.rs`), on every clapier,
and **the only proof on a hosted one** (`--hosted`):

1. Signed in (and, hosted, with a verified address), the person asks for a
   token: `POST /api/claim/token`. 14 characters of base32, 70 bits, for
   them and a household, good for 30 minutes, three at a time per account
   at most, ten an hour. Only its digest is kept, in memory: a restart of
   clapier forgets the tokens under way (the person asks again).
2. The phone writes into the rabbit's setup page the server field with
   the token in its path: `clapier.example.org/vl/c/<token>`. "Wake a
   rabbit" does it at step 5; a rabbit set up by hand gets it typed in
   ("A rabbit set up by hand", which shows the field to type). The setup
   page keeps **39 characters** (lapin's boot writes 39 and its end), so
   the server's own field may be 22 characters at most for the token to
   fit (`clapier.synthe.se/vl` is 20).
3. The rabbit fetches its bytecode at `/vl/c/<token>/bc.jsp` and calls
   its line at `/vl/c/<token>/line` (garenne takes the line's path from
   its server field when it carries a token, `url_line_path` in
   `garenne/net/conf.mtl`). clapier serves both exactly as `/vl/...`.
4. The line that comes with a live token is the rabbit's. Nobody's, it
   is claimed for the token's household, and the key goes over **that
   line, by its id**, never to whatever line holds the MAC a moment later.
   Already that household's (its setup page forgot its key), it is handed
   its key back the same way. Another household's: refused, said to the
   person, nothing changes.
5. A token serves **one rabbit**: the first MAC whose line brings it.
   Another MAC calling with it gets nothing (and the audit trail says so).
   It is **spent** when that rabbit confirms its key; it expires anyway.

After that the token stays in the rabbit's settings: its every boot
fetches `/vl/c/<spent token>/bc.jsp` and calls `/vl/c/<spent
token>/line`, which clapier serves as `/vl/...`, granting nothing. A spent
token in a rabbit's settings, seen by anyone, is worth nothing. Setting
the rabbit up again (another token, or the plain field) changes nothing
else.

What a token does not protect against: someone on the path between the
rabbit and the clapier (the household's Wi-Fi, its ISP) reads the token
in the clear while it is live, as they read everything a rabbit says
until its line runs over TLS; they could then race the rabbit's line with
it. The same attacker can already replace the rabbit's bytecode at boot
(`docs/line.md`, the last row of the table); the token is not the weak
point there.

**At home** (a clapier on a home network, not `--hosted`), two more
proofs remain, for a person *near* the rabbit (the same address, or both
on a local network):

- **by its colours**: its three body lights (which garenne's breathing
  leaves alone) show three colours out of six, the person picks them out,
  then three more. 6⁶ = 46 656 answers, one try per challenge, five failed
  tries per rabbit an hour: guessing would take years. The answer for the
  first round is not judged before the second, so neither can be guessed
  alone. The lights go out whatever the outcome; the rabbit salutes when
  it is claimed. The six colours are named in the page, never shown by
  colour alone.
- **by its button**: one short press while the claim waits.

A claim at home picks **one road** when it starts (`orders::Road`): the
rabbit's line as it is then (by its id), its caller near the person; or,
with no line up, the LAN control port at the rabbit's private address. Its
lights, its `claim NONCE` order, the press that answers it and the key
that follows all keep to that road: a line that takes over meanwhile gets
nothing, and the claim fails rather than follow it. Over a line the press
is the rabbit's answer to `claim NONCE`, on the very line it went to; a
`button click` said as an event proves nothing (anyone may say it on an
open line). Without a line, the press is heard on the LAN's log channel
from the rabbit's own private address.

Two open lines in one MAC's name, from two addresses, mean one is not the
rabbit and nothing says which: the MAC is **contested** for 15 minutes
(logged, and `rabbit.line_contested` in the audit trail). Meanwhile it is
not listed nearby, takes no claim by its colours or its button, and is
given no key on first contact. A token claim still works: the token, not
the line, proves it.

**Who gets a key back without a claim.** At home only, a household's own
rabbit that calls without its key (claimed while it was away, by its
colours over the LAN) is handed it at once, if it calls from the home
network (a private address, where the LAN's control port already obeys
anyone) and its MAC is not contested. Never from the internet, and never
on a hosted clapier: there a rabbit that lost its key gets it back through
a token of its household, nothing else.

**What else a stranger cannot do any more.** A fetch in a MAC's name
(`/vl/...?m=`) does not move the rabbit's address while a line speaks
for it. A line's pulse speaks for the MAC the line was opened for only,
whatever MAC its text names. A hosted clapier does not listen to the
LAN's log channel (UDP 9999) at all. An open line may send 40 frames at
once and 4 a second after that, a keyed one 120 and 20: beyond, it is
closed with a BYE asking for ten minutes. Its log lines go to the server's
debug log only. A fetch in an unknown MAC's name makes no folder on the
disk; the fleet register keeps 4096 rabbits at most, forgetting the
oldest that are neither owned nor on a line, and a hosted clapier keeps
none that are neither.

**Letting go.** An owner lets a rabbit go: its ownership and key, its name,
ear setting, choreographies and lines of the journal are removed; its
garenne stays, so it keeps working, nobody's until claimed again. Giving a
rabbit away is that, then the new person claims it.

## For the transport work

Orders reach a rabbit through one function, `clapier::order(app, mac,
cmd)` (`crates/clapier/src/lib.rs`): every gesture and the claim's lights
go through it, after the caller decided the person may. A person's orders
(`/api/ctl`, `/api/firmware`) pass `allowed` first: `server`, `fw` and
`fwcheck` are an owner's only (`owners_only` otherwise), and `server`,
`fw`, `fwcheck` and `reboot` are written to the audit trail
(`rabbit.moved`, `rabbit.flashed`, `rabbit.firmware_checked`,
`rabbit.rebooted`: who, which household, which rabbit, from where) when
they are ordered, whether the rabbit answers or not. The gestures (lights,
ears, sounds, a dance) and the questions (`ping`, `conf`, `heap`) are not
kept. Tested: `only_owners_move_or_flash_a_rabbit_and_the_trail_says_who`.
It takes the
rabbit's line when it holds one, its control port on a private network,
and nothing else (`crates/clapier/src/orders.rs`).

The rabbit's key:
- **created** when the rabbit is claimed (`Db::claim`, `RabbitKey::issue`),
  destroyed when it is let go or its household is deleted;
- **stored** in the `rabbits` table of `state/clapier.db`, whole (an HMAC check needs the key
  itself), under `rabbits[].key`: `{ id, secret, issued }`;
- **looked up** with `Store::rabbit_key(mac)` (in memory, no query) or,
  in a transaction, `Db::rabbit_key(mac)` and, from the key's public id,
  `Db::rabbit_by_key(id)`.

The lines consume it (`line::StoreKeyring`): handed to the rabbit
after its claim, proved at every call, its ticket on every fetch. A
rabbit owned has exactly one key; a new claim means a new key; a rabbit
nobody owns has none, and its line is open. A rabbit let go is told to
forget its key first; one that still holds a key its clapier lost takes
nothing on its line but a claim.
