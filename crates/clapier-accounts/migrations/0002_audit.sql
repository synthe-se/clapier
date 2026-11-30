-- The audit trail moves in beside the accounts (it was a file, audit.jsonl):
-- one backup, pruned and scrubbed with the rest. No foreign keys: a line
-- outlives the account it named (which is then cleared).

CREATE TABLE audit (
    id INTEGER PRIMARY KEY NOT NULL,
    at INTEGER NOT NULL,
    action TEXT NOT NULL,
    account TEXT,
    household TEXT,
    rabbit TEXT,
    ip TEXT
);
CREATE INDEX audit_at ON audit (at);
CREATE INDEX audit_account ON audit (account);
