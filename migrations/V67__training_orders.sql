-- Training through the order system: every kind of order it sends, and what
-- an exchange reports back — fills, orders no longer open, funding paid.

-- A resting order: a limit (good till cancelled or post only), a stop that
-- waits for the price to cross its trigger (`above`: from under it), then
-- goes at the market, or as a limit at `price` (stop_limit). Reduce only, it
-- takes off the position and never opens one. `cloid` is the order system's own id.
ALTER TABLE training_order
    ADD COLUMN kind        TEXT NOT NULL DEFAULT 'limit',
    ADD COLUMN trig        DOUBLE PRECISION,
    ADD COLUMN above       BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN reduce_only BOOLEAN NOT NULL DEFAULT false,
    ADD COLUMN tif         TEXT NOT NULL DEFAULT 'gtc',
    ADD COLUMN cloid       TEXT,
    ADD COLUMN orig_qty    DOUBLE PRECISION;
UPDATE training_order SET orig_qty = qty;
ALTER TABLE training_order ALTER COLUMN orig_qty SET NOT NULL;

-- Every fill: its order, what it closed made (`pnl`), the fee, taker or maker.
CREATE TABLE training_fill (
    id      BIGSERIAL PRIMARY KEY,
    owner   TEXT NOT NULL,
    run     INTEGER NOT NULL,
    symbol  TEXT NOT NULL,
    buy     BOOLEAN NOT NULL,
    price   DOUBLE PRECISION NOT NULL,
    qty     DOUBLE PRECISION NOT NULL,
    fee     DOUBLE PRECISION NOT NULL,
    pnl     DOUBLE PRECISION NOT NULL,
    -- Open Long, Close Short, Liquidation…
    dir     TEXT NOT NULL,
    oid     BIGINT NOT NULL,
    cloid   TEXT,
    crossed BOOLEAN NOT NULL,
    at      BIGINT NOT NULL
);
CREATE INDEX training_fill_owner_idx ON training_fill (owner, run, id DESC);

-- An order no longer open, and how it ended: filled, cancelled, triggered, rejected.
CREATE TABLE training_past_order (
    id          BIGINT NOT NULL,
    owner       TEXT NOT NULL,
    run         INTEGER NOT NULL,
    symbol      TEXT NOT NULL,
    side        TEXT NOT NULL,
    kind        TEXT NOT NULL,
    price       DOUBLE PRECISION NOT NULL,
    trig        DOUBLE PRECISION,
    qty         DOUBLE PRECISION NOT NULL,
    orig_qty    DOUBLE PRECISION NOT NULL,
    reduce_only BOOLEAN NOT NULL,
    tif         TEXT NOT NULL,
    cloid       TEXT,
    status      TEXT NOT NULL,
    created_at  BIGINT NOT NULL,
    status_at   BIGINT NOT NULL
);
CREATE INDEX training_past_order_owner_idx ON training_past_order (owner, run, status_at DESC);

-- A funding payment on a position: taken above zero, paid below; `qty` signed.
CREATE TABLE training_funding (
    owner  TEXT NOT NULL,
    run    INTEGER NOT NULL,
    symbol TEXT NOT NULL,
    at     BIGINT NOT NULL,
    amount DOUBLE PRECISION NOT NULL,
    rate   DOUBLE PRECISION NOT NULL,
    qty    DOUBLE PRECISION NOT NULL
);
CREATE INDEX training_funding_owner_idx ON training_funding (owner, run, at DESC);
