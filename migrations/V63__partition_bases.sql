-- Five and fifteen minutes and four hours are stored too where an exchange
-- keeps few bars of each (Hyperliquid): see tradoor_store::BASES.
ALTER TABLE partition DROP CONSTRAINT partition_base_check;
ALTER TABLE partition ADD CONSTRAINT partition_base_check CHECK (base IN ('1m', '5m', '15m', '1h', '4h', '1d'));
