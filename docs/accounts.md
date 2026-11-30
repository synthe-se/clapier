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
  make other owners, let a rabbit go) or *members* (see and drive the
  rabbits, add sounds). A household always keeps an owner; its last member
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

Relations between households (ear pairing, messages between friends, a
directory one appears in by choice, blocking) are not built. They have a
place: a relation is between two household ids, proposed by one, accepted
by the other, and nothing in the model shares anything without it.

## Where it is kept

Everything above lives in **one JSON document**, `state/clapier.json`
inside the overlay (or `--state DIR`), with the audit trail beside it in
`state/audit.jsonl`. The folder is created `0700`, the files `0600`.

Each change is made under one lock on a copy of the state, written to a
temporary file, flushed to the disk and renamed over the old one; only then
is the change answered and kept in memory. A crash leaves the old state or
the new, never half of one; a change the disk refuses changes nothing.

The document carries its `version`. At start, an older one is brought up to
date step by step (`clapier-accounts/src/store.rs`, `migrate`) after a copy
of it is kept as `clapier.json.v<N>`; a newer one (someone ran an older
clapier on a newer state) stops the server rather than being misread.

**Why a file, not an embedded database.** The data is small (an account is
a few kilobytes; a thousand households fit in a few megabytes), every write
is a person's gesture, not a stream, and the file is something a person can
open, read, back up and inspect for what is kept about them. SQLite would
bring a C library into a program whose release is cross-built for six
targets without a C toolchain on most of them, and redb would bring a
format nobody can read without code. The store is behind one type
(`Store::read`, `Store::write`); should a hosted clapier outgrow rewriting a
few megabytes per change, a database fits behind the same calls.

**Backing up.** Copy the overlay folder: it holds the rabbits' burrows, the
households' files and `state/`. The state file is replaced atomically, so a
copy taken while clapier runs is a consistent one; the overlay's other
files may be mid-upload, so the safe way is `systemctl stop clapier` (or
`rc-service clapier stop`), copy, start. To restore, put the folder back
and start clapier: an older state is migrated, a newer one refused.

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
60 in all per hour; recovery links 5 per address and 3 per e-mail address
per hour; claims as below.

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
   request answers the same whether an address has an account or not.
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
0.16) adds the ticket the key gives it (`&t=`, `docs/terrier.md`): from
outside a home network a household's files go only to a fetch that
carries it. On a home network the MAC still suffices, as before.

## Claiming a rabbit

A rabbit nobody owns gets garenne at its first call and the tribe's files,
and takes no order but a claim's lights. To make it one's own, a person
signed in and *near it* (the same address, or both on a local network)
proves having it at hand:

- **by its colours**, anywhere the rabbit takes orders: its three body
  lights (which garenne's breathing leaves alone) show three colours out of
  six, the person picks them out, then three more. 6⁶ = 46 656 answers,
  one try per challenge, five failed tries per rabbit an hour: guessing
  would take years. The answer for the first round is not judged before the
  second, so neither can be guessed alone. The lights go out whatever the
  outcome; the rabbit salutes when it is claimed. The six colours are named
  in the page, never shown by colour alone.
- **by its button**, where clapier hears the rabbit's log channel (a home
  network): one short press while the claim waits. garenne already says
  `button: click` on that channel.

Both work wherever orders reach the rabbit: since garenne 0.16, over the
line the rabbit opens to its clapier (`docs/terrier.md`), so a hosted
clapier claims a rabbit behind a household's router too. By the button,
over a line, clapier sends `claim NONCE`: the rabbit blinks, waits for a
press, and answers (with an HMAC of the nonce under its key when it holds
one); a press the line reports as an event counts as well. The claim
settled, the new key is handed to the rabbit over that same line.

**Letting go.** An owner lets a rabbit go: its ownership and key, its name,
ear setting, choreographies and lines of the journal are removed; its
garenne stays, so it keeps working, nobody's until claimed again. Giving a
rabbit away is that, then the new person claims it.

## For the transport work

Orders reach a rabbit through one function, `clapier::order(app, mac,
cmd)` (`crates/clapier/src/lib.rs`): every gesture and the claim's lights
go through it, after the caller decided the person may. It takes the
rabbit's line when it holds one, its control port on a private network,
and nothing else (`crates/clapier/src/orders.rs`).

The rabbit's key:
- **created** when the rabbit is claimed (`Data::claim`, `RabbitKey::issue`),
  destroyed when it is let go or its household is deleted;
- **stored** in `state/clapier.json`, whole (an HMAC check needs the key
  itself), under `rabbits[].key`: `{ id, secret, issued }`;
- **looked up** with `Data::rabbit_key(mac)` or, from the key's public id,
  `Data::rabbit_by_key(id)`, under `app.store.read(|d| …)`.

The lines consume it (`terrier::StoreKeyring`): handed to the rabbit
after its claim, proved at every call, its ticket on every fetch. A
rabbit owned has exactly one key; a new claim means a new key; a rabbit
nobody owns has none, and its line is open. A rabbit let go is told to
forget its key first; one that still holds a key its clapier lost takes
nothing on its line but a claim.
