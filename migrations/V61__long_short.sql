-- The share of accounts long on each exchange, percent, every five minutes
-- for the coins open interest is recorded for. Only days not yet closed into
-- the metric files are kept here.
CREATE TABLE long_short (
  coin     TEXT             NOT NULL CHECK (coin ~ '^[A-Z0-9]{1,20}$'),
  time     BIGINT           NOT NULL,
  binance  DOUBLE PRECISION,
  bybit    DOUBLE PRECISION,
  okx      DOUBLE PRECISION,
  PRIMARY KEY (coin, time)
);
CREATE INDEX long_short_time_idx ON long_short (time);
