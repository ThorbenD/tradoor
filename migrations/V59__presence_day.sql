-- Who opened tradoor today, so the day's count survives a restart: a one-way
-- hash of each browser id, never the id; days before yesterday are let go.
CREATE TABLE presence_day (
    day BIGINT NOT NULL,
    id BYTEA NOT NULL,
    PRIMARY KEY (day, id)
);
