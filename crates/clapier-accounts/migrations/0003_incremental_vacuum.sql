-- no-transaction
-- Space comes back without stopping the server: free pages are handed
-- back to the file a few at a time (PRAGMA incremental_vacuum, in the
-- hourly chores). A database made before this step was made without it,
-- and auto_vacuum only changes through one VACUUM, which cannot run in a
-- transaction: hence `no-transaction` above. Safe to interrupt: VACUUM
-- commits whole or not at all, and if the server stops after it but before
-- this step is recorded, the step runs again, harmlessly. A new database
-- already has the mode (set before its first table) and only pays a
-- VACUUM of an empty file.
PRAGMA auto_vacuum = INCREMENTAL;
VACUUM;
