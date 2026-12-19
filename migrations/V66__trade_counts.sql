-- The order system's use, counted for the status page: the trading accounts
-- connected (each by a hash of its exchange account, never the address or key)
-- and every fill of an order tradoor placed.
CREATE TABLE trade_account (
    venue      TEXT NOT NULL,
    network    TEXT NOT NULL,
    account    TEXT NOT NULL,
    owner      TEXT NOT NULL,
    first_seen BIGINT NOT NULL,
    last_seen  BIGINT NOT NULL,
    PRIMARY KEY (venue, network, account)
);

CREATE TABLE trade_fill (
    venue    TEXT NOT NULL,
    network  TEXT NOT NULL,
    account  TEXT NOT NULL,
    tid      TEXT NOT NULL,
    at       BIGINT NOT NULL,
    notional DOUBLE PRECISION NOT NULL,
    fee      DOUBLE PRECISION NOT NULL,
    taker    BOOLEAN NOT NULL,
    PRIMARY KEY (venue, network, account, tid)
);
CREATE INDEX trade_fill_at ON trade_fill (at);
