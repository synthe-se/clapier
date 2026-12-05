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

-- The signed set: every operator artifact clapier serves now (its
-- garenne builds, the tribe's images), all signed at the same seq, the
-- key's last. Serving only reads it. When the set changes (a new build,
-- a new image, a rollback), the next seq is taken and the whole set is
-- signed again at it, so that whatever a rabbit took last, everything
-- served is at least as high.
CREATE TABLE signed (
    key TEXT NOT NULL,
    mark TEXT NOT NULL,                 -- LPRG or LFWR
    body TEXT NOT NULL,                 -- the body's SHA-256, hex
    seq INTEGER NOT NULL,
    signature BLOB NOT NULL,            -- r then s, 64 bytes
    at INTEGER NOT NULL,
    PRIMARY KEY (key, mark, body)
);
