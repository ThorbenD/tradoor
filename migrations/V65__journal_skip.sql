-- Exchange trades taken out of the journal: the sync leaves them out from then on.
CREATE TABLE journal_skip (
    owner  TEXT NOT NULL,
    source TEXT NOT NULL,
    at     BIGINT NOT NULL,
    PRIMARY KEY (owner, source)
);
