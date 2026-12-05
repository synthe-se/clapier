-- Rabbits paired ("mariage d'oreilles": a hand moves one's ears, the
-- other's follow), and the relations between households that pairs
-- across two of them stand on. docs/partners.md says how they work.
-- (5 and 6 are the natives' and the scheduled services'.)

-- One household invites another: a code, used once within a week, then
-- a relation both sides are in until either ends it. Nothing is shared
-- before it is accepted.
CREATE TABLE relations (
    id TEXT PRIMARY KEY NOT NULL,
    proposer TEXT NOT NULL REFERENCES households (id) ON DELETE CASCADE,
    -- NULL while the invitation is open
    accepter TEXT REFERENCES households (id) ON DELETE CASCADE,
    -- the invitation code's digest, until it is taken
    digest TEXT UNIQUE,
    by_account TEXT REFERENCES accounts (id) ON DELETE SET NULL,
    created INTEGER NOT NULL,
    -- the invitation's end; NULL once accepted
    expires INTEGER,
    accepted INTEGER,
    CHECK (accepter IS NULL OR accepter != proposer)
);
CREATE INDEX relations_proposer ON relations (proposer);
CREATE INDEX relations_accepter ON relations (accepter);
-- one relation between two households, whichever proposed it
CREATE UNIQUE INDEX relations_between
    ON relations (min(proposer, accepter), max(proposer, accepter))
    WHERE accepter IS NOT NULL;

-- A household that will not hear from another again: its invitations
-- are refused, and nothing it does reaches the one that blocked it.
CREATE TABLE blocks (
    household TEXT NOT NULL REFERENCES households (id) ON DELETE CASCADE,
    blocked TEXT NOT NULL REFERENCES households (id) ON DELETE CASCADE,
    since INTEGER NOT NULL,
    PRIMARY KEY (household, blocked)
);
CREATE INDEX blocks_blocked ON blocks (blocked);

-- Each side's rabbit for a relation: when both sides chose, they pair.
CREATE TABLE offers (
    relation TEXT NOT NULL REFERENCES relations (id) ON DELETE CASCADE,
    household TEXT NOT NULL REFERENCES households (id) ON DELETE CASCADE,
    mac TEXT NOT NULL UNIQUE REFERENCES rabbits (mac) ON DELETE CASCADE,
    PRIMARY KEY (relation, household)
);

-- Rabbits paired, one row each way: a rabbit has one partner at most.
-- Within one household (relation NULL) or on a relation.
CREATE TABLE partners (
    mac TEXT PRIMARY KEY NOT NULL REFERENCES rabbits (mac) ON DELETE CASCADE,
    partner TEXT NOT NULL UNIQUE REFERENCES rabbits (mac) ON DELETE CASCADE,
    relation TEXT REFERENCES relations (id) ON DELETE CASCADE,
    by_account TEXT REFERENCES accounts (id) ON DELETE SET NULL,
    since INTEGER NOT NULL,
    CHECK (mac != partner)
);
CREATE INDEX partners_relation ON partners (relation);
