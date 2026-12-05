-- What clapier signed with its program key, for lapin 0.2's rollback
-- protection (docs/line.md, "Signed programs and images"). A signed
-- program or image ends with seq (4 bytes, big-endian), r, s and its mark
-- (LPRG, LFWR); the rabbit takes a seq no lower than the highest it has
-- seen, and writes its flash only when it is higher.
--
-- The sequence of each program key, shared by programs and images: it
-- only ever rises.
CREATE TABLE signing_seq (
    key TEXT PRIMARY KEY NOT NULL,      -- the program key, 130 hex digits (04, x, y)
    last INTEGER NOT NULL
);

-- A body keeps its seq and its signature once signed, so that the same
-- garenne served at every start is the same bytes, and the rabbit writes
-- nothing. A body signed again (a rollback) takes a new, higher seq.
CREATE TABLE signed (
    key TEXT NOT NULL,
    mark TEXT NOT NULL,                 -- LPRG or LFWR
    body TEXT NOT NULL,                 -- the body's SHA-256, hex
    seq INTEGER NOT NULL,
    signature BLOB NOT NULL,            -- r then s, 64 bytes
    at INTEGER NOT NULL,
    PRIMARY KEY (key, mark, body)
);

-- The highest seq handed to each rabbit under each key: a body whose seq
-- is lower (the release rolled back, a pin removed, an image flashed
-- since) is signed again above it, or the rabbit would refuse it.
CREATE TABLE signed_for (
    key TEXT NOT NULL,
    mac TEXT NOT NULL,
    seq INTEGER NOT NULL,
    PRIMARY KEY (key, mac)
);
