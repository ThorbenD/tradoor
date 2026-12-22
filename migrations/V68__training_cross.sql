-- Training's margin, cross or isolated, a coin at a time as the exchanges set
-- it. A coin named in `isolated` is isolated; any other is cross, the default.
-- A position keeps the mode it opened in; the ones open now opened isolated.
ALTER TABLE training_account ADD COLUMN isolated JSONB NOT NULL DEFAULT '{}';
ALTER TABLE training_position ADD COLUMN cross_margin BOOLEAN NOT NULL DEFAULT false;
