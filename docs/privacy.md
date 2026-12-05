# What clapier keeps, where, and for how long

An inventory of the personal data a clapier holds, for the person running
it and for the people using it. "The state" is the SQLite database
`state/clapier.db` in the overlay (or `--state`), readable by clapier's
user only. Deleting a row there deletes it: no soft deletion, the bytes
overwritten with zeros (`secure_delete`), and gone from the database's
files at the next checkpoint of its write-ahead log, within the hour.
What deletion does not reach: backups already taken, the disk's own
copies of old blocks (an SD card or SSD remaps writes; encrypt the disk
where that matters), and the operator's logs. Nothing is sent to
any third party; mail goes only through the JMAP server the operator
configured.

| What | Where | How long | How it is removed |
|---|---|---|---|
| **Login** (a name the person chose) | the state | as long as the account | deleting the account |
| **E-mail address** (optional at home; required hosted, with mail set up) and whether it is verified | the state | as long as the account, or until changed or removed | the account page (change, remove), deleting the account |
| **An account whose address must be proven and never was** (a hosted clapier): everything it holds | the state, its household's folder | two days from its creation | deleted by the hourly chores, as a deletion would |
| **Password**, as an Argon2id hash with its salt | the state | until changed, or the account deleted; removed when a recovery replaces it | the account page, deleting the account |
| **Passkeys**: the public key, credential id, signature counter, backup flags, the name given to it, when added and last used | the state | until removed | the account page, a recovery (removes all), deleting the account |
| **Recovery codes**, as digests | the state | until used, renewed, or the account deleted | using one, renewing them, deleting the account |
| **Sessions**: a digest of the cookie's token, when opened and last used (to the quarter of an hour), the address and a short user agent it was opened from | the state | 30 days unused or a year at most (pruned at start and every hour); a recovery session 15 minutes | signing out, *sign out everywhere*, a new password, a recovery, deleting the account |
| **Links sent by mail** (address check, recovery), as digests | the state | until used or expired: 24 hours (address), 30 minutes (recovery) | using it, a newer one of the same kind, deleting the account |
| **Invitations**, as digests, who made them, when | the state | until used, withdrawn or expired (7 days) | using it, withdrawing it, the maker deleting their account |
| **Households**: name, members and roles, since when | the state | as long as a member remains | its last member leaving or deleting their account |
| **A rabbit's MAC address**, which household owns it, who claimed it, when, its key | the state | as long as the household owns it | letting it go, the household's deletion |
| **A rabbit's name, ear setting, choreographies** | `overlay/rabbits/<mac>/` | as long as it is owned | letting it go, the household's deletion (its bytecode stays: the rabbit keeps working) |
| **What a rabbit does by itself** (docs/services.md): its time zone and language, its sleep hours per weekday, the place chosen for its weather (a name and coordinates) and the hour to say it, which services are on, when each last ran | the state (`services`, `rabbit_clock`) | as long as the household owns it | changing them, letting it go, the household's deletion |
| **What the voice said**: an MP3 named by a digest of the voice and the words (the words themselves are not kept, but the MP3 says them) | a sentence typed: `overlay/households/<id>/vl/.voice/`; the hours: `overlay/common/vl/.voice/` | a day after its last use (typed), forty days (the hours) | pruned every hour, the household's deletion |
| **The weather**: each place's last conditions, keyed by its coordinates to a hundredth of a degree | memory only | until clapier restarts | a restart |
| **A household's sounds and firmware images**. Where the clapier has LAME, an uploaded MP3 is kept as the copy made for the rabbit (mono, 32 kHz, 48 kbit/s, its tags dropped); the file as it was sent is not kept | `overlay/households/<id>/vl/` | until removed | removing a sound, the household's deletion |
| **Pairs** ("mariage d'oreilles"): which two rabbits are paired, since when. **Relations between two households** (docs/partners.md): the two households, which rabbit each offered, the invitation as a digest, the households one blocked | the state | a pair until either side ends it; an invitation a week; a relation or a block until ended or lifted | unpairing, ending the relation, letting a rabbit go, the household's deletion |
| **Messages to a partner**: the MP3 made of a voice (recorded in the web app, chosen as a file, or spoken to the rabbit's head) or the sound sent. The recording itself is not kept: it is read, made an MP3, and dropped. What two paired rabbits' ears did is relayed, never kept | the partner's folder, `overlay/rabbits/<mac>/vl/msg/` | the last three messages; older ones go when a new one comes | the next messages, letting that rabbit go, its household's deletion |
| **The journal**: the requests rabbits made (address, path and query without the ticket `t=`, status, size, time) | memory only | the last 200 requests, or until clapier restarts | letting a rabbit go forgets its lines; a restart forgets all |
| **The fleet**: which MAC was last seen at which IP, its state (uptime, Wi-Fi strength, ears) | memory only | until clapier restarts | a restart |
| **The audit trail**: sign-ins (and failures), accounts made, passkeys added or removed, recovery used, rabbits claimed, flashed, sent to another server, restarted or let go, invitations, membership changes; with the account, the household, the rabbit's MAC and the IP address | the `audit` table of the state | a year (pruned at start and every hour) | deleting an account removes its id and the addresses from its lines, in the same transaction; the action and its date stay |
| **The rabbits' keys**, whole (the server checks HMACs with them) | the state, and in memory for the lines | as long as the rabbit is owned | letting it go, its household's deletion |
| **The JSON state of before** (`clapier.json`, `audit.jsonl`), once imported | the state folder, as `*.imported` | until the person running the clapier removes them | by hand: they hold what the database held at import |
| **Rate limits**: addresses, logins and rabbits that tried recently | memory only | the window (15 minutes to an hour), or a restart | expiry, a restart |
| **Server logs**: every request's address and path, never its query (a rabbit's MAC, its ticket); mail subjects sent or failed (never a body, a link or a token); a rabbit's MAC only where the operator needs it to tell one rabbit's trouble from another's: its line opening, refused or closing, its key kept or forgotten, its adoption, a claim by its button that failed | wherever the operator sends clapier's output | the operator's choice | the operator's |

What **leaves** the clapier: mail, when configured, through the operator's
JMAP server, to the account's address (address check, recovery link,
notices of a passkey added or the address changed) or to an address a
household owner typed (an invitation). The weather, when a rabbit's
household turns it on (`--weather-url off` turns it off for everyone):
the clapier asks [Open-Meteo](https://open-meteo.com/en/terms) for the
conditions at the place's coordinates, rounded to a hundredth of a degree
(about a kilometre), every 15 minutes at most per place, and sends it
the place name someone types to find it; from the server's address, with
nothing of the account or the household. Nothing else. The voice runs
on the server itself.

What a person can **take away**: *Download everything* on the account page
gives a tar archive of their account (without secrets), every household
they belong to (members, rabbits, names, ear settings, choreographies,
what each rabbit does by itself, sounds, firmware images), the journal lines of their rabbits still in
memory, and the audit lines that name them.

## On clapier.synthe.se

The community clapier is this program and this inventory, with these
facts of its own:

- **Who runs it.** Léonard Cherouvrier, under the Synthèse name
  ([synthe.se](https://synthe.se), its legal notice there), who decides
  what it keeps and why. Write to hi@synthe.se for anything about your
  data.
- **Where.** One server in France, on hardware rented from OVH SAS
  (2 rue Kellermann, 59100 Roubaix). Nothing is kept elsewhere but its
  backups (below), and nothing is sold, shared or used for advertising. Mail goes through
  Synthèse's own mail server; the weather is asked of Open-Meteo, as
  said above, without anything of yours.
- **Why each thing is kept.** Your account, your households and your
  rabbits, because you asked for the service and it cannot work without
  them. The audit trail, the rate limits and the server's log, to keep
  the service and its people safe (who signed in, what was done to which
  rabbit). Nothing is kept to study you.
- **An e-mail address is asked for** and must be confirmed: it is the
  way back into your account, and how you are told that something
  changed on it. It is used for nothing else.
- **One cookie**, the session's, set when you sign in. No tracking, no
  analytics, no third-party script: the page loads nothing from anyone
  else.
- **Your rabbit talks to it from your home**: the server sees the
  address your home has on the internet, each time your rabbit calls
  and each time you open the web app. That address is in the server's
  log (kept by the system's journal, on the server only) and in the
  audit trail for a year.
- **Your Wi-Fi password never comes here.** The page that sets up a
  rabbit hands it to the rabbit directly, on the rabbit's own network.
- **Backups**: every night, encrypted, to a machine of Synthèse's own,
  kept seven days. What you
  delete is gone from the server within the hour, and from the last
  backup that held it a week later.
- **Your rights** (the GDPR's: to see, correct, take away, erase, limit,
  object). The account page does most of it without asking anyone:
  *Download everything*, change or remove your address, delete your
  account and what goes with it. For the rest, hi@synthe.se. If an
  answer does not satisfy you, the CNIL ([cnil.fr](https://www.cnil.fr))
  takes complaints.
- **Children.** A rabbit is a family object; an account is an adult's.

**Not done yet**: retention periods (two days for an unproven address,
a year for the audit trail, 30 days for an unused session) are fixed in
the code, not settings;
the server log is not filtered of addresses; an operator can read the
state file (it is theirs to keep safe: hosted, encrypt the disk); a
backup keeps what was deleted after it was made until the backup itself
is deleted.
