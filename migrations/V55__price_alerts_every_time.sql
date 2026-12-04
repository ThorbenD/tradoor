-- A price alert set to fire every time (`repeat`) stays on after it fires,
-- but not armed: it is armed again once the price has gone far enough back
-- from its level, so a price wavering on the level does not fire it over and
-- over. Every other alert is armed, as it always was.
ALTER TABLE alert ADD COLUMN armed BOOLEAN NOT NULL DEFAULT TRUE;
