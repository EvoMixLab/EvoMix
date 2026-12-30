-- What people have added to messages.
CREATE TABLE attachment (
    -- Also the name of its folder in `attachments`.
    id TEXT PRIMARY KEY NOT NULL,
    -- NULL before the message is sent, and again when its session has been deleted.
    session TEXT REFERENCES session (id) ON DELETE SET NULL,
    sent INTEGER NOT NULL DEFAULT 0,
    -- `Attachment` as JSON.
    body TEXT NOT NULL
) STRICT, WITHOUT ROWID;

CREATE INDEX attachment_of_session ON attachment (session);
