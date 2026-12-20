-- A username can now be changed, for the chat: a name an account leaves stays
-- that account's, so no one else can take it and pass for them in old messages.
CREATE TABLE account_username_past (
    name        TEXT PRIMARY KEY,   -- lower case
    owner       TEXT NOT NULL,
    released_at BIGINT NOT NULL
);
CREATE INDEX account_username_past_owner_idx ON account_username_past (owner);
