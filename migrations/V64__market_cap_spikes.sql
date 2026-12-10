-- The recorded minutes CoinGecko's coin list spoiled: a coin listed at
-- hundreds of trillions for a few minutes (TOTAL 237,553 on 8 November).
-- A minute goes when any of its parts is a fifth or more off its hour's
-- median; the days before the recording (top10 empty) are left as they are.
DELETE FROM market_cap m
USING (
    SELECT at / 3600000 AS hour,
           percentile_cont(0.5) WITHIN GROUP (ORDER BY total) AS total,
           percentile_cont(0.5) WITHIN GROUP (ORDER BY btc) AS btc,
           percentile_cont(0.5) WITHIN GROUP (ORDER BY eth) AS eth,
           percentile_cont(0.5) WITHIN GROUP (ORDER BY usdt) AS usdt,
           percentile_cont(0.5) WITHIN GROUP (ORDER BY top10) AS top10
    FROM market_cap WHERE top10 IS NOT NULL GROUP BY 1
) h
WHERE m.top10 IS NOT NULL AND m.at / 3600000 = h.hour
  AND (abs(m.total / h.total - 1) > 0.2 OR abs(m.btc / h.btc - 1) > 0.2 OR abs(m.eth / h.eth - 1) > 0.2
       OR abs(m.usdt / h.usdt - 1) > 0.2 OR abs(m.top10 / h.top10 - 1) > 0.2);

-- The recording's hours are rolled up again from the minutes left, at the
-- server's start (it rolls up from the last hour it holds): some kept a
-- spoiled minute's low after the minute itself was written over.
DELETE FROM index_hour WHERE open_time >= (SELECT min(at) / 3600000 * 3600000 FROM market_cap WHERE top10 IS NOT NULL);
