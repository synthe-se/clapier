# What a rabbit does by itself

Violet's server made the 2006 rabbit useful by itself: it slept at night,
showed the weather on its belly, said the hour. Clapier's services do the
same, on the household's own server. Nothing of Violet's code is used
(it has no licence); what follows was written from what the rabbit was
known to do.

Each rabbit has a list of services, each on or off with its settings, and
a clock: the time zone its hours are counted in and the language it
speaks. They are kept in the accounts' database beside the rabbit
(`migrations/0006_services.sql`: `services`, `rabbit_clock`), and go with
it when it is let go, claimed elsewhere or its household is gone.

| Service | What it does | Needs |
|---|---|---|
| **Sleep at night** | Per weekday, an hour it wakes and an hour it sleeps. Asleep: silent (`stop`), lights off (`color 000000`, `led 1..3 000000`), ears down. Awake: ears up, its colour back, a warm glow on its belly for a moment. Asleep, it hears nothing from its services. | nothing |
| **Sleep now / wake now** | A hand on it until the week would have changed it anyway (or until the other gesture when the week is off). | nothing |
| **The weather on its belly** | A place found by name; its sky in one of six patterns on the three belly LEDs, refreshed every 15 minutes, said aloud once a day at an hour chosen. | network to Open-Meteo |
| **The talking clock** | Each full hour it is awake: the burrow's own two-note chime, then the hour in its language. | the voice |
| **Make it say** | A sentence typed (200 characters at most) said in its voice. | the voice |

## The wall

Every route names a rabbit and asks `my_rabbit` first: a rabbit of another
household and one that does not exist are the same `unknown_rabbit`. The
wall tests (`crates/clapier/tests/wall.rs`) try every services route on
another household's rabbit, and check the rabbit heard nothing and its
services did not change. What a person types is kept in its household's
folder (`overlay/households/<id>/vl/.voice/`), which the burrow serves to
that household's rabbits only; the hours, the same for everyone, in
`overlay/common/vl/.voice/`.

| Route | |
|---|---|
| `GET /api/rabbits/{mac}/services` | everything the section shows |
| `PUT /api/rabbits/{mac}/clock` | `{tz, lang}`: an IANA zone, `fr` or `en` |
| `PUT /api/rabbits/{mac}/services/{sleep,weather,clock}` | `{enabled, settings}` |
| `POST /api/rabbits/{mac}/sleep` | `{asleep}`: sleep now, wake now |
| `POST /api/rabbits/{mac}/try/{weather,clock}` | now, with settings not kept yet if given |
| `POST /api/rabbits/{mac}/say` | `{text}` |
| `GET /api/places?q=&lang=` | places by name |

## The scheduler

One task (`services/schedule.rs`), every 20 seconds, walks every rabbit
with services, each on its own task, and tells it what its week, its clock
and its weather say. Everything goes through `order()`: over the rabbit's
line, or its control port on the LAN, the same as a person's gestures.

- **Survives restarts.** The settings are in the database, and so is when
  each service last ran. What it did to each rabbit (asleep, its belly)
  is in memory: after a restart, a sleeping rabbit is told again it
  sleeps; an awake one is not greeted again.
- **Never hours late.** Something due (the hour, the spoken weather) is
  done if it is less than ten minutes late, never later: a burrow down
  at 7:30 does not say the weather at 11:00.
- **Respects sleep.** Asleep, nothing from the services; a person's own
  gestures from the tile still go (they asked), but "try it now" and
  "make it say" are refused (`asleep`) until it is woken.
- **A sleeping rabbit is told again** every 30 minutes (it may have
  restarted, lights on); a belly is drawn again every 30 minutes.
- **Its hours** are counted in its zone with `jiff` and the system's time
  zone database (bundled on Windows): across midnight (a bedtime earlier
  than the wake-up hour is the next morning's), across DST (an hour the
  change skips happens just after the gap).

## The weather

[Open-Meteo](https://open-meteo.com/): no key, free for non-commercial use
("private or non-profit websites or apps that do not have subscriptions
or advertising", "personal home automation"), under 10,000 calls a day,
5,000 an hour, 600 a minute per address; data CC BY 4.0, credited next to
where it is shown ("Weather data by Open-Meteo.com", linked). Places by
name from its geocoding API (GeoNames data, CC BY 4.0). Read on
2026-12-05 from open-meteo.com/en/terms, /en/licence, /en/pricing,
/en/docs, /en/docs/geocoding-api.

- `GET /v1/forecast?latitude=&longitude=&current=temperature_2m,weather_code,is_day&timezone=auto`
- One cache for the burrow, keyed by the place to a hundredth of a degree
  (about a kilometre): the rabbits of a town cost one request per 15
  minutes (the model's current conditions move every 15 minutes). A
  failure is retried after 5 minutes, the last good answer kept 3 hours,
  the failure shown in the section; nothing stops the server. It keeps
  4096 places at most (about 400 KiB), the one asked about longest ago
  going first: more towns than a clapier's rabbits live in, and whoever
  tries places by the thousand only costs a fetch again. Tested:
  `the_cache_keeps_the_places_asked_about_last`.
- `--weather-url off` turns the weather off; `--weather-url`,
  `--geocoding-url` point at a self-hosted Open-Meteo.

| Sky | WMO codes | Belly (left, middle, right) |
|---|---|---|
| sun | 0, 1 | `ffa000 ffd23f ffa000` |
| clouds | 2, 3 (and any code unknown) | `607080 c8d4e0 607080` |
| fog | 45, 48 | `282c30 404850 282c30` |
| rain | 51–57, 61–67, 80–82 | `0030c0 2b7bff 0030c0` |
| snow | 71–77, 85, 86 | `c0e8ff ffffff c0e8ff` |
| storm | 95, 96, 97, 99 | `6000c0 ffe000 6000c0` |

The patterns are still lights, set with garenne's `led` verb: nothing was
added to garenne. Violet's patterns moved (a sun that pulsed, rain that
fell); an animated belly needs a garenne verb that loops a pattern, not
written yet.

## The voice

Optional. With `--piper`, `--voices` and LAME, the burrow speaks; without,
the talking clock and "make it say" are absent from the web app, and the
weather is shown, not said.

- **Piper** ([OHF-Voice/piper1-gpl](https://github.com/OHF-Voice/piper1-gpl),
  `piper-tts` 1.9.0 of 2026-12-03, GPL-3.0-or-later) is run as a separate
  program, never linked: clapier writes the sentence on its input and
  reads the WAV it writes. The GPL's FAQ calls that two programs
  communicating ("pipes, sockets and command-line arguments"), an
  aggregate that may sit beside an MIT program. Whoever ships Piper
  with clapier ships its licence and source with it. The archived
  rhasspy/piper (MIT) release of 2023 cannot read the voices retrained
  in 2026 ("Requires Piper 1.5 or higher") and carries GPL espeak-ng
  anyway.
- **Voices** (rhasspy/piper-voices): `fr_FR-siwis-medium` and
  `en_GB-cori-medium`, both CC BY 4.0, credited in the section where
  they are used. Avoid `en_US-lessac` (Blizzard 2013, research only),
  `en_US-ryan`, `hfc_*` (non-commercial), `en_GB-alan` (all rights
  reserved), `fr_FR-tom` (AGPL).
- **LAME** (LGPL, a separate program) makes the MP3 the rabbit's decoder
  likes: `lame --quiet -t -m m --resample 32 --cbr -b 48` (MPEG-1
  Layer III, 32 kHz, mono, 48 kbit/s constant, no tag). An hour said is
  about 17 KB.
- **Bounded by design**, for a server that shares its machine:
  - one sentence at a time, eight waiting at most (`voice_busy` beyond);
  - Piper and LAME at the lowest CPU priority (`nice -n 19`), 45 seconds
    at most each;
  - **cached by (voice, words, chime)**: the hours and the weather are
    the same few sentences for every rabbit; the next hour is made ahead
    from ten to the hour, once per language and zone in use, so at :00 a
    hundred rabbits are served one file and the voice has nothing to do;
  - typed sentences: 200 characters, twelve gestures a minute per
    person, twenty sentences an hour per household; kept a day, the
    hours forty, by last use.
- **One process per sentence, not a resident one.** Measured on
  2026-12-05 with piper-tts 1.9.0 and `fr_FR-siwis-medium` (Apple M1 Max,
  macOS; a modest x86_64 VPS core is slower, perhaps two to three times):

  | | wall | CPU (user) | peak memory |
  |---|---|---|---|
  | Piper starting, nothing to say | 0.49 s | 0.33 s | 150 MB |
  | "Il est dix-huit heures." (1.3 s of sound) | 1.25 s | 1.07 s | 175 MB |
  | 174 characters (9.6 s of sound) | 2.74 s | 4.09 s | 303 MB |
  | the same through one long-lived Piper | 0.4–0.6 s a short sentence, 2.5 s the long one | | 310 MB, resident |
  | clapier end to end, Piper + chime + LAME, under `nice`, other builds running | 2.3 s an hour with its chime, 8.6 s 174 characters | | |

  A resident Piper would save the half second of start-up and keep
  310 MB of memory for good; with the cache, the start-up is paid once
  per new sentence. Piper 1.9.0 could be kept running (`-d DIR` writes a
  WAV per line of its input and logs `Wrote …`), if ever needed.
- **A CPU quota for the whole service** is the deployment's: proposed
  `CPUQuota=50%` in clapier's systemd unit (half a core for clapier and
  its voice together; the voice then takes a few seconds more per new
  sentence, and never more than half a core from its neighbours).

### Installing the voice (operator)

```console
$ python3 -m venv /opt/piper && /opt/piper/bin/pip install piper-tts==1.9.0
$ mkdir -p /opt/piper/voices && cd /opt/piper/voices
$ base=https://huggingface.co/rhasspy/piper-voices/resolve/main
$ for v in fr/fr_FR/siwis/medium/fr_FR-siwis-medium en/en_GB/cori/medium/en_GB-cori-medium; do
    curl -fLO "$base/$v.onnx" && curl -fLO "$base/$v.onnx.json"; done
$ apt install lame        # or the distribution's own
$ clapier … --piper /opt/piper/bin/piper-tts --voices /opt/piper/voices
```

Sizes: the `piper-tts` wheel 35 MB and onnxruntime 28 MB (plus Python);
each medium voice 60 MB (`.onnx`) and 6 KB (`.onnx.json`). Clapier says
at start which languages its voice speaks (`a voice: fr, en`), or why it
has none.

## What is proven, what is not

- Proven here: the week, the hour, the moments due, on a fake clock
  (`sleep.rs`, `schedule.rs` tests); every order a stand-in rabbit hears,
  asleep, awake, the belly, the hour, a sentence
  (`crates/clapier/tests/services.rs`); the wall; the store across a
  restart and a rabbit let go; the web section in a real Chrome against a
  stand-in rabbit and a stand-in Open-Meteo (`just services-e2e`), with
  the real Piper 1.9.0 and LAME 4.0: an hour said is 19,440 bytes, 90
  frames, every one MPEG-1 Layer III, 32 kHz, mono, 48 kbit/s; what was
  typed for one rabbit is refused to another (2026-12-05).
- **Not proven: a real rabbit.** No service has run on a Nabaztag yet:
  whether its 2006 decoder plays these MP3s well, whether `ears 8 8` is
  "down" on every rabbit, how the belly colours look through its plastic.
- Not proven: the live Open-Meteo answer through the scheduler (the
  tests use recorded answers; the research agent's live call of
  2026-12-05 matched them); Piper's speed on the VPS itself.
