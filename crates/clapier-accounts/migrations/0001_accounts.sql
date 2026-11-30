-- Accounts, households, the rabbits they own, the ways in.
-- A released migration is never edited: a change is a new file.

CREATE TABLE accounts (
    id TEXT PRIMARY KEY NOT NULL,
    login TEXT NOT NULL,
    login_key TEXT NOT NULL UNIQUE,
    created INTEGER NOT NULL,
    admin INTEGER NOT NULL DEFAULT 0,
    handle TEXT NOT NULL UNIQUE,
    password TEXT,
    locale TEXT NOT NULL DEFAULT 'fr',
    email TEXT,
    email_verified INTEGER NOT NULL DEFAULT 0,
    email_since INTEGER
);
-- one verified address opens one account's recovery
CREATE UNIQUE INDEX accounts_verified_email ON accounts (lower(email)) WHERE email_verified = 1;

CREATE TABLE passkeys (
    id TEXT PRIMARY KEY NOT NULL,
    account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    cred_id BLOB NOT NULL UNIQUE,
    name TEXT NOT NULL,
    added INTEGER NOT NULL,
    used INTEGER,
    -- the credential as webauthn-rs keeps it: public key, counter, backup flags
    key TEXT NOT NULL
);
CREATE INDEX passkeys_account ON passkeys (account);

CREATE TABLE recovery_codes (
    account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    digest TEXT NOT NULL,
    PRIMARY KEY (account, digest)
);

CREATE TABLE households (
    id TEXT PRIMARY KEY NOT NULL,
    name TEXT NOT NULL,
    created INTEGER NOT NULL
);

CREATE TABLE members (
    household TEXT NOT NULL REFERENCES households (id) ON DELETE CASCADE,
    account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (role IN ('owner', 'member')),
    since INTEGER NOT NULL,
    PRIMARY KEY (household, account)
);
CREATE INDEX members_account ON members (account);

CREATE TABLE rabbits (
    mac TEXT PRIMARY KEY NOT NULL,
    household TEXT NOT NULL REFERENCES households (id) ON DELETE CASCADE,
    claimed INTEGER NOT NULL,
    claimed_by TEXT REFERENCES accounts (id) ON DELETE SET NULL,
    -- the rabbit's own key, whole: the server checks an HMAC with it
    key_id TEXT NOT NULL UNIQUE,
    key_secret TEXT NOT NULL,
    key_issued INTEGER NOT NULL
);
CREATE INDEX rabbits_household ON rabbits (household);

CREATE TABLE invitations (
    id TEXT PRIMARY KEY NOT NULL,
    digest TEXT NOT NULL UNIQUE,
    household TEXT REFERENCES households (id) ON DELETE CASCADE,
    by_account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    created INTEGER NOT NULL,
    expires INTEGER NOT NULL
);
CREATE INDEX invitations_household ON invitations (household);

CREATE TABLE sessions (
    id TEXT PRIMARY KEY NOT NULL,
    digest TEXT NOT NULL UNIQUE,
    account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('full', 'recovery')),
    created INTEGER NOT NULL,
    seen INTEGER NOT NULL,
    ip TEXT,
    agent TEXT
);
CREATE INDEX sessions_account ON sessions (account);

CREATE TABLE tokens (
    digest TEXT PRIMARY KEY NOT NULL,
    account TEXT NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    purpose TEXT NOT NULL CHECK (purpose IN ('verify', 'recover')),
    address TEXT,
    expires INTEGER NOT NULL
);
CREATE INDEX tokens_account ON tokens (account);
