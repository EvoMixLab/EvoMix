CREATE TABLE session (
    id TEXT PRIMARY KEY NOT NULL,
    agent TEXT NOT NULL,
    -- Bytes, because a path does not have to be UTF-8.
    folder BLOB NOT NULL,
    -- Set until the last event of the session is stored.
    running INTEGER NOT NULL
) STRICT;

CREATE TABLE event (
    session TEXT NOT NULL REFERENCES session (id),
    number INTEGER NOT NULL CHECK (number > 0),
    body TEXT NOT NULL,
    -- Only for messages from people.
    message_id TEXT,
    PRIMARY KEY (session, number)
) STRICT, WITHOUT ROWID;

CREATE UNIQUE INDEX event_message_id ON event (session, message_id) WHERE message_id IS NOT NULL;
