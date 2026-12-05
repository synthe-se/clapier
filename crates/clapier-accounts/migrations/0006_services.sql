-- What a rabbit does by itself (docs/services.md): the services its
-- household turned on, their settings, and the clock they keep. Both go
-- with the rabbit: let go, claimed elsewhere, its household gone.

-- The rabbit's clock: the time zone its hours are counted in, the
-- language it speaks.
CREATE TABLE rabbit_clock (
    mac TEXT PRIMARY KEY NOT NULL REFERENCES rabbits (mac) ON DELETE CASCADE,
    tz TEXT NOT NULL,
    lang TEXT NOT NULL CHECK (lang IN ('fr', 'en'))
);

-- One service of one rabbit: its kind (sleep, weather, clock), on or off,
-- its settings as clapier checked them (JSON), and when the scheduler last
-- acted on it, so that a restart neither repeats nor replays it hours late.
CREATE TABLE services (
    mac TEXT NOT NULL REFERENCES rabbits (mac) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    enabled INTEGER NOT NULL,
    settings TEXT NOT NULL,
    last_run INTEGER,
    updated INTEGER NOT NULL,
    PRIMARY KEY (mac, kind)
);
