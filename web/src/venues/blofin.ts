/**
 * One exchange's public market data, as every module in this folder lays it out
 * (README.md): its chart sockets (`CANDLES`), candle pages (`rows`), and trade
 * and book sockets (`FLOW`).
 *
 * BloFin: perpetuals, speaking as OKX does with names of its own; sizes are contracts.
 */
import { num, bar, book, relay, MOST_PAGES, type Json, type Protocol, type Row, type Rows, type Funding } from './kit';

/** BloFin's names for a bar length: its bars all start where the chart's do. */
const BLOFIN_NAMES: Record<string, string> = { '1h': '1H', '2h': '2H', '4h': '4H', '6h': '6H', '12h': '12H', '1d': '1D', '1w': '1W' };

/**
 * BloFin speaks as OKX does: `{op, args: [{channel, instId}]}`, the bare word `ping`
 * to stay open, and rows `[ts, o, h, l, c, contracts, coins, quote, confirm]`.
 */
function candleSocket(urls: string[]): Protocol {
  return {
    urls,
    topic: (spec) => (spec.kind === 'kline' ? `candle${BLOFIN_NAMES[spec.interval] ?? spec.interval}|${spec.symbol}` : ''),
    frames: (op, topics) => [{ op, args: topics.map((t) => ({ channel: t.split('|')[0], instId: t.split('|')[1] })) }],
    read(m, emit) {
      const arg = m.arg as Json | undefined;
      if (!arg || !Array.isArray(m.data)) return;
      for (const r of m.data as string[][]) emit(`${arg.channel}|${arg.instId}`, bar(num(r[0]), r[1], r[2], r[3], r[4], num(r[6]), r[8] === '1'));
    },
    heartbeat: 'ping',
  };
}

/** Chart sockets, by name. */
export const CANDLES: Record<string, () => Protocol> = {
  'blofin-perp': () => candleSocket(['wss://openapi.blofin.com/ws/public', ...relay('blofin-perp')]),
};

/** Candle rows, oldest first, in coins (see kit's `Rows`). */
export const rows: Rows = async (venue, native, interval, range, limit, getJson, ms) => {
  const end = range.end ?? Date.now();
  switch (venue) {
    case 'blofin-perp': {
      // As OKX pages: newest first, `after` the newest wanted plus one, `before` the oldest less one.
      let url = `https://openapi.blofin.com/api/v1/market/candles?instId=${encodeURIComponent(native)}&bar=${BLOFIN_NAMES[interval] ?? interval}&limit=${limit}&after=${end + 1}`;
      if (range.start !== undefined) url += `&before=${range.start - 1}`;
      const body = (await getJson(url)) as { code?: string; msg?: string; data?: string[][] };
      if (body.code !== '0') throw new Error(body.msg || 'BloFin refused the candle request');
      return (body.data ?? []).map((r): Row => [num(r[0]), num(r[1]), num(r[2]), num(r[3]), num(r[4]), num(r[6])]).reverse();
    }
    default:
      throw new Error(`no candle loader for ${venue}`);
  }
};

/**
 * BloFin: OKX's frames with names of its own. Every level, a snapshot then changes,
 * each change naming the one before it; sizes are contracts, as on a trade.
 */
function flowSocket(urls: string[]): Protocol {
  return {
    urls,
    topic: (spec) => `${spec.kind === 'book' ? 'books' : 'trades'}|${spec.symbol}`,
    frames: (op, topics) => [{ op, args: topics.map((t) => ({ channel: t.split('|')[0], instId: t.split('|')[1] })) }],
    read(m, emit) {
      const arg = m.arg as Json | undefined;
      if (!arg) return;
      const topic = `${arg.channel}|${arg.instId}`;
      if (arg.channel === 'trades' && Array.isArray(m.data)) {
        for (const t of m.data as Json[]) emit(topic, { kind: 'print', time: num(t.ts), price: num(t.price), qty: num(t.size), buy: t.side === 'buy' });
      } else if (arg.channel === 'books' && m.data && typeof m.data === 'object') {
        const d = m.data as Json;
        const reset = m.action === 'snapshot';
        emit(topic, book(reset, d.bids, d.asks, { last: num(d.seqId), prev: reset ? undefined : num(d.prevSeqId) }));
      }
    },
    heartbeat: 'ping',
  };
}

/** Every trade and the book: sockets for the DOM, the tape and footprints, by name. */
export const FLOW: Record<string, () => Protocol> = {
  'blofin-perp': () => flowSocket(['wss://openapi.blofin.com/ws/public', ...relay('blofin-perp')]),
};

/** A perpetual's funding settlements from `from` to `to` (lib/funding). */
export const funding: Funding = async (native, from, to, add, ask) => {
  // As OKX's: newest first, a hundred a page, back from `after`.
        let after = to + 1;
  for (let page = 0; page < MOST_PAGES; page++) {
    const body = (await ask(`https://openapi.blofin.com/api/v1/market/funding-rate-history?instId=${encodeURIComponent(native)}&after=${after}&limit=100`)) as { code?: string; data?: { fundingTime: string; fundingRate: string }[] };
    const list = body.code === '0' ? (body.data ?? []) : [];
    if (list.length === 0) break;
    for (const f of list) add(f.fundingTime, f.fundingRate);
    after = Math.min(...list.map((f) => num(f.fundingTime)));
    if (after <= from || list.length < 100) break;
  }
};
