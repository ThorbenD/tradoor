-- The sponsors' cards: set by the site's owner, shown one at a time in a
-- corner of the app. The picture is kept here, small, so no file on disk or
-- web-server rule is needed; views and clicks are counted for the owner.
CREATE TABLE promo (
    id BIGINT PRIMARY KEY,
    sponsor TEXT NOT NULL,
    title TEXT NOT NULL,
    body TEXT NOT NULL DEFAULT '',
    link TEXT NOT NULL,
    cta TEXT NOT NULL DEFAULT '',
    image BYTEA,
    image_type TEXT,
    image_at BIGINT,
    starts_at BIGINT,
    ends_at BIGINT,
    hide_in TEXT NOT NULL DEFAULT '',
    on_air BOOLEAN NOT NULL DEFAULT TRUE,
    views BIGINT NOT NULL DEFAULT 0,
    clicks BIGINT NOT NULL DEFAULT 0
);
