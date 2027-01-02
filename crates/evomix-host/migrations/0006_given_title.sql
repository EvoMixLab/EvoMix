-- The title that the person has given the session. Without one, `title` counts, which the host makes.
ALTER TABLE session ADD COLUMN given_title TEXT;
