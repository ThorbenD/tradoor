-- The sponsors' cards in the owner's order, first shown first, and how many
-- seconds each keeps its close button waiting.
ALTER TABLE promo ADD COLUMN place INT NOT NULL DEFAULT 0;
ALTER TABLE promo ADD COLUMN close_after INT NOT NULL DEFAULT 5;
UPDATE promo SET place = ranked.n FROM (SELECT id, ROW_NUMBER() OVER (ORDER BY id) AS n FROM promo) AS ranked WHERE promo.id = ranked.id;
