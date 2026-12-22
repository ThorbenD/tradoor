-- Bitget and Gate fills were sent under the page's own numbering, which starts
-- again at every load: the same fill counted twice, another lost in its place.
-- They go, and the page sends them again under the exchange's own ids.
DELETE FROM trade_fill WHERE venue IN ('bitget', 'gate');

-- Real money alone is counted: testnets and demo accounts go.
DELETE FROM trade_fill WHERE network <> 'mainnet';
DELETE FROM trade_account WHERE network <> 'mainnet';

-- An account taken out of the order system stops counting; the page says so.
ALTER TABLE trade_account ADD COLUMN removed_at BIGINT;
