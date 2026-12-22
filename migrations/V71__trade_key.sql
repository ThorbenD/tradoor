-- One random key per account, the outermost lock on the trading keys its
-- browsers keep. Handed only to a signed-in session; the trading keys
-- themselves never come here, so this alone opens nothing.
CREATE TABLE trade_key (
    owner      TEXT PRIMARY KEY,
    secret     BYTEA NOT NULL,
    created_at BIGINT NOT NULL
);
