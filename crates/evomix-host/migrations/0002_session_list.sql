ALTER TABLE session ADD COLUMN title TEXT NOT NULL DEFAULT '';
ALTER TABLE session ADD COLUMN state TEXT NOT NULL DEFAULT 'finished';
ALTER TABLE session ADD COLUMN model TEXT;
-- The agent's own identifier of the session. Empty until an agent has answered.
ALTER TABLE session ADD COLUMN resume TEXT;
-- The agent does not get the messages up to this number again.
ALTER TABLE session ADD COLUMN taken INTEGER NOT NULL DEFAULT 0;
-- Milliseconds since 1970.
ALTER TABLE session ADD COLUMN last_message INTEGER NOT NULL DEFAULT 0;

-- Folders in which a person lets agents work.
CREATE TABLE trusted_folder (
    -- The real path, after symbolic links. Bytes, because a path does not have to be UTF-8.
    path BLOB PRIMARY KEY NOT NULL
) STRICT, WITHOUT ROWID;
