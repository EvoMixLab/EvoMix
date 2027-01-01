-- What a person chose for the session, like `model`. Empty where the agent's own configuration decides.
ALTER TABLE session ADD COLUMN mode TEXT;
ALTER TABLE session ADD COLUMN effort TEXT;
