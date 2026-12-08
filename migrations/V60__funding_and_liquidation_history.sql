-- A coin's funding rate across its perpetuals, weighted by each one's open
-- interest, in percent per eight hours: one row a minute while recorded, one
-- an hour where backfilled from the rates the exchanges settled. Thinned and
-- kept as open interest is.
CREATE TABLE funding (
  coin  TEXT             NOT NULL CHECK (coin ~ '^[A-Z0-9]{1,20}$'),
  time  BIGINT           NOT NULL,
  rate  DOUBLE PRECISION NOT NULL,
  PRIMARY KEY (coin, time)
);
CREATE INDEX funding_time_idx ON funding (time);

-- The liquidations the server follows, summed a minute at a time on every
-- exchange together, in coins and in dollars. Kept 400 days: the raw rows in
-- `liquidation` go after a day.
CREATE TABLE liquidation_minute (
  coin       TEXT             NOT NULL CHECK (coin ~ '^[A-Z0-9]{1,30}$'),
  time       BIGINT           NOT NULL,
  long_qty   DOUBLE PRECISION NOT NULL DEFAULT 0,
  short_qty  DOUBLE PRECISION NOT NULL DEFAULT 0,
  long_usd   DOUBLE PRECISION NOT NULL DEFAULT 0,
  short_usd  DOUBLE PRECISION NOT NULL DEFAULT 0,
  PRIMARY KEY (coin, time)
);
CREATE INDEX liquidation_minute_time_idx ON liquidation_minute (time);
