-- The year before the recording began, read once from free daily figures
-- (CoinMarketCap's total and Bitcoin's and Ether's shares, DefiLlama's
-- stablecoins): no free source keeps the ten largest coins' worth, so those
-- rows leave `top10` empty and OTHERS starts with the recording.
ALTER TABLE market_cap ALTER COLUMN top10 DROP NOT NULL;
