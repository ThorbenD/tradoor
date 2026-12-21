/**
 * Bitget's account connection, driven end to end: a socket that keeps what tradoor sends and answers as
 * Bitget does, and the server relay standing in for REST. What Bitget pushes (account, positions, orders,
 * fills, TP / SL) must read into the same state, and each kind of order must go out as the same request,
 * whatever changes around it (algos, tickets, chart). The pushes are in the fields of Bitget's UTA (API v3).
 */
import { assert, assertEquals } from 'jsr:@std/assert';
import { BROKER } from '../broker.ts';
import { DEFAULT_GUARDS, type AccountRef, type OrderRequest } from '../protocol.ts';
import { BitgetConn } from './bitget.ts';

// Timers the connection keeps (its throttled notices, a request's timeout) outlive a test by design.
const test = (name: string, fn: () => Promise<void> | void) => Deno.test({ name, fn, sanitizeOps: false, sanitizeResources: false });

const BTC = { coin: 'BTC', symbol: 'BTCUSDT', szDecimals: 4, pxDecimals: 1, maxLeverage: 100, minUsd: 5, tick: 0.1, step: 0.0001, minQty: 0.0001 };
const REF = { id: 'acct', venue: 'bitget', network: 'testnet', owner: '', label: 'Bitget 1', mode: 'trade', agent: 'key' } as unknown as AccountRef;

/** A connection logged in on a fake socket: `sent` what went over it, `rest` what went to the relay. */
function conn(answer: (m: any) => any = (m) => ({ event: 'trade', id: m.id, code: '0', args: m.args.map(() => ({ code: '0' })) })) {
  const sent: any[] = [];
  const rest: { method: string; path: string; params: any }[] = [];
  const env = { say() {}, secret: async () => new TextEncoder().encode('{"k":"k","s":"s","p":"p"}'), activity: () => () => {}, auth: () => ({}) };
  const hub = { env, network: 'testnet', books: { BTC: { bid: 45_000, ask: 45_000.1 } }, byCoin: new Map([['BTC', BTC]]), bySymbol: new Map([['BTCUSDT', BTC]]), best: async () => ({ bid: 45_000, ask: 45_000.1 }) };
  const c = new BitgetConn(REF, hub as never) as any;
  c.stopped = false;
  c.ws = {
    readyState: WebSocket.OPEN,
    send(s: string) {
      const m = JSON.parse(s);
      sent.push(m);
      queueMicrotask(() => c.onMessage(answer(m)));
    },
  };
  c.readyNow();
  c.rest = async (method: string, path: string, params: any) => (rest.push({ method, path, params }), { error: null, data: { list: [] } });
  return { c, sent, rest, state: () => c.state as import('../protocol.ts').AccountState };
}

const order = (o: Partial<OrderRequest>): OrderRequest => ({ coin: 'BTC', buy: true, size: 0.01, kind: 'limit', price: 44_000, guards: DEFAULT_GUARDS, ...o });
const push = (topic: string, data: unknown[], action = 'update') => ({ action, arg: { instType: 'UTA', topic }, data });

// ---- what Bitget pushes, read ----

test('the account push gives its equity, margin in use and what is free', () => {
  const { c, state } = conn();
  c.onMessage(push('account', [{ totalEquity: '2320.52', imr: '53.20', coin: [{ coin: 'USDT', available: '2267.32' }] }], 'snapshot'));
  assertEquals(state().value, 2320.52);
  assertEquals(state().marginUsed, 53.2);
  assertEquals(state().withdrawable, 2267.32);
});

test('a position push reads into a signed size, entry, liquidation and margin mode', () => {
  const { c, state } = conn();
  c.onMessage(push('position', [
    { symbol: 'BTCUSDT', posSide: 'long', holdMode: 'one_way_mode', size: '0.0100', avgPrice: '45173.4', markPrice: '45135.5', unrealisedPnl: '-0.38', marginSize: '11.35', liqPrice: '44608.7', leverage: '40', marginMode: 'crossed', totalFundingFee: '-0.01', positionStatus: 'normal' },
    { symbol: 'BTCUSDT', posSide: 'short', size: '0', avgPrice: '0' },
  ], 'snapshot'));
  const [p] = state().positions;
  assertEquals(state().positions.length, 1);
  assertEquals(p, { coin: 'BTC', size: 0.01, entry: 45_173.4, value: 0.01 * 45_135.5, pnl: -0.38, roe: -0.38 / 11.35, liquidation: 44_608.7, leverage: 40, cross: true, margin: 11.35, funding: -0.01 });
  assertEquals(state().twoSided, false);
});

test("a short is a negative size, isolated is not cross, and hedge mode holds the account's two sides apart", () => {
  const { c, state } = conn();
  c.onMessage(push('position', [{ symbol: 'BTCUSDT', posSide: 'short', holdMode: 'hedge_mode', size: '0.5', avgPrice: '45000', markPrice: '44900', unrealisedPnl: '50', marginSize: '1125', liqPrice: '0', leverage: '20', marginMode: 'isolated' }], 'snapshot'));
  const [p] = state().positions;
  assertEquals(p!.size, -0.5);
  assertEquals(p!.cross, false);
  assertEquals(p!.liquidation, null);
  assertEquals(state().twoSided, true);
});

test('an ended position leaves the list', () => {
  const { c, state } = conn();
  c.onMessage(push('position', [{ symbol: 'BTCUSDT', posSide: 'long', size: '0.01', avgPrice: '45000', marginMode: 'crossed' }], 'snapshot'));
  c.onMessage(push('position', [{ symbol: 'BTCUSDT', posSide: 'long', size: '0.01', avgPrice: '45000', positionStatus: 'ended' }]));
  assertEquals(state().positions, []);
});

test('a live order is open with what is left of it; filled, it leaves the open list for the history', () => {
  const { c, state } = conn();
  const o = { symbol: 'BTCUSDT', orderId: '1234567890123456789', clientOid: 'td1', side: 'buy', orderType: 'limit', price: '44000', qty: '0.0100', cumExecQty: '0.0040', timeInForce: 'post_only', reduceOnly: 'no', createdTime: '1700000000000', updatedTime: '1700000001000' };
  c.onMessage(push('order', [{ ...o, orderStatus: 'partially_filled' }]));
  const [open] = state().orders;
  assertEquals(state().orders.length, 1);
  assertEquals([open!.coin, open!.buy, open!.price, open!.size, open!.origSize, open!.kind, open!.tif, open!.reduceOnly, open!.cloid], ['BTC', true, 44_000, 0.006, 0.01, 'Limit', 'Alo', false, 'td1']);
  c.onMessage(push('order', [{ ...o, cumExecQty: '0.0100', orderStatus: 'filled' }]));
  assertEquals(state().orders, []);
  assertEquals(c.closed[0].status, 'filled');
});

test("Bitget's 19-digit order ids keep their own small ids, the same each time", () => {
  const { c, state } = conn();
  const o = { symbol: 'BTCUSDT', side: 'sell', orderType: 'limit', price: '46000', qty: '0.01', cumExecQty: '0', orderStatus: 'live' };
  c.onMessage(push('order', [{ ...o, orderId: '1234567890123456789' }, { ...o, orderId: '1234567890123456790' }]));
  const [a, b] = state().orders;
  assert(a!.oid !== b!.oid);
  c.onMessage(push('order', [{ ...o, orderId: '1234567890123456789', price: '46100' }]));
  assertEquals(state().orders.find((x) => x.price === 46_100)!.oid, a!.oid);
});

test('a fill reads its side, open or close, fees and maker or taker, once however often it is pushed', () => {
  const { c, state } = conn();
  const f = { symbol: 'BTCUSDT', execId: '99', orderId: '1234567890123456789', clientOid: 'td1', side: 'sell', tradeSide: 'close', execPrice: '45200', execQty: '0.004', execPnl: '1.2', execTime: '1700000002000', tradeScope: 'taker', feeDetail: [{ feeCoin: 'USDT', fee: '-0.108' }] };
  c.onMessage(push('fill', [f]));
  c.onMessage(push('fill', [f]));
  assertEquals(state().fills.length, 1);
  const [x] = state().fills;
  assertEquals([x!.coin, x!.buy, x!.price, x!.size, x!.dir, x!.pnl, x!.fee, x!.crossed, x!.cloid, x!.time], ['BTC', false, 45_200, 0.004, 'Close Long', 1.2, 0.108, true, 'td1', 1_700_000_002_000]);
});

test("one TP / SL order holding both legs lists as a take profit and a stop, the whole position's", () => {
  const { c, state } = conn();
  c.onMessage(push('position', [{ symbol: 'BTCUSDT', posSide: 'long', size: '0.01', avgPrice: '45000', marginMode: 'crossed' }], 'snapshot'));
  c.onMessage(push('strategy-order', [{ symbol: 'BTCUSDT', orderId: '555', posSide: 'long', status: 'live', tpslMode: 'full', takeProfit: '47000', stopLoss: '44000', qty: '', createdTime: '1700000000000' }]));
  const tp = state().orders.find((o) => o.kind === 'Take Profit Market')!;
  const sl = state().orders.find((o) => o.kind === 'Stop Market')!;
  assertEquals([tp.trigger, tp.buy, tp.size, tp.reduceOnly, tp.positionTpsl], [47_000, false, 0.01, true, true]);
  assertEquals([sl.trigger, sl.buy, sl.size, sl.positionTpsl], [44_000, false, 0.01, true]);
});

test('a partial stop is a part of the position, not the whole one', () => {
  const { c, state } = conn();
  c.onMessage(push('position', [{ symbol: 'BTCUSDT', posSide: 'long', size: '0.01', avgPrice: '45000', marginMode: 'crossed' }], 'snapshot'));
  c.onMessage(push('strategy-order', [{ symbol: 'BTCUSDT', orderId: '556', posSide: 'long', status: 'live', tpslMode: 'partial', triggerType: 'stopLoss', stopLoss: '43633', qty: '0.004' }]));
  const [sl] = state().orders;
  assertEquals([sl!.kind, sl!.trigger, sl!.size, sl!.positionTpsl], ['Stop Market', 43_633, 0.004, false]);
});

// ---- what tradoor sends ----

test("a limit buy goes on the socket as Bitget's place-order, with tradoor's broker code", async () => {
  const { c, sent } = conn();
  assertEquals(await c.place(order({ price: 44_000.06, size: 0.01234 })), null);
  assertEquals(sent.length, 1);
  const { args, ...m } = sent[0];
  assertEquals({ ...m, id: undefined }, { op: 'trade', id: undefined, category: 'usdt-futures', topic: 'place-order', apiCode: BROKER.bitget });
  const { clientOid, ...o } = args[0];
  assert(/^td[0-9a-z]+$/.test(clientOid) && clientOid.length <= 32);
  // The size rounded down to the step, never up; the price to the tick.
  assertEquals(o, { symbol: 'BTCUSDT', qty: '0.0123', orderType: 'limit', side: 'buy', price: '44000.1', timeInForce: 'gtc' });
});

test('post-only, a reduce-only market sell, and an entry with its TP and SL', async () => {
  const { c, sent } = conn();
  await c.place(order({ tif: 'Alo' }));
  await c.place(order({ buy: false, kind: 'market', price: undefined, reduceOnly: true, guards: { ...DEFAULT_GUARDS, slippage: 0.02 } }));
  await c.place(order({ tp: 47_000, sl: 43_500 }));
  assertEquals(sent[0].args[0].timeInForce, 'post_only');
  const { clientOid: _, ...market } = sent[1].args[0];
  assertEquals(market, { symbol: 'BTCUSDT', qty: '0.0100', orderType: 'market', side: 'sell', reduceOnly: 'YES', slippageTolerance: '0.02' });
  assertEquals([sent[2].args[0].takeprofit, sent[2].args[0].stoploss], ['47000.0', '43500.0']);
});

test('in hedge mode an order says the side it opens or closes, and carries no reduce-only', async () => {
  const { c, sent } = conn();
  c.onMessage(push('position', [{ symbol: 'BTCUSDT', posSide: 'long', holdMode: 'hedge_mode', size: '0.01', avgPrice: '45000', marginMode: 'crossed' }], 'snapshot'));
  await c.place(order({ buy: true }));
  await c.place(order({ buy: false, price: 46_000, reduceOnly: true }));
  assertEquals([sent[0].args[0].side, sent[0].args[0].posSide, sent[0].args[0].reduceOnly], ['buy', 'long', undefined]);
  assertEquals([sent[1].args[0].side, sent[1].args[0].posSide, sent[1].args[0].reduceOnly], ['sell', 'long', undefined]);
});

test("what is refused before it is sent: a stop, a size under Bitget's least, past the price guard", async () => {
  const { c, sent } = conn();
  assert(/Stop orders on Bitget/.test(await c.place(order({ kind: 'stop', trigger: 46_000 }))));
  assert(/smallest size/.test(await c.place(order({ size: 0.00001 }))));
  assert(/price guard/.test(await c.place(order({ price: 50_000 }))));
  assertEquals(sent, []);
});

test("Bitget's refusal comes back in words", async () => {
  const { c } = conn((m) => ({ event: 'trade', id: m.id, code: '0', args: [{ code: '25232', msg: 'reduce only' }] }));
  assertEquals(await c.place(order({ reduceOnly: true })), 'Reduce only, and there is no position for it to reduce');
  const { c: d } = conn((m) => ({ event: 'error', id: m.id, code: '99999', msg: 'something new' }));
  assertEquals(await d.place(order({})), 'something new (99999)');
});

test('an order is cancelled and moved on the socket; a TP / SL over REST, as Bitget keeps them apart', async () => {
  const { c, sent, rest } = conn();
  c.onMessage(push('position', [{ symbol: 'BTCUSDT', posSide: 'long', size: '0.01', avgPrice: '45000', marginMode: 'crossed' }], 'snapshot'));
  c.onMessage(push('order', [{ symbol: 'BTCUSDT', orderId: '777', side: 'buy', orderType: 'limit', price: '44000', qty: '0.01', cumExecQty: '0', orderStatus: 'live' }]));
  c.onMessage(push('strategy-order', [{ symbol: 'BTCUSDT', orderId: '888', posSide: 'long', status: 'live', tpslMode: 'full', stopLoss: '43000', triggerType: 'stopLoss' }]));
  const limit = c.state.orders.find((o: any) => o.kind === 'Limit');
  const stop = c.state.orders.find((o: any) => o.kind === 'Stop Market');
  await c.move(limit, 43_950);
  await c.cancel([{ coin: 'BTC', oid: limit.oid }]);
  assertEquals(sent.map((m) => [m.topic, m.args[0]]), [
    ['modify-order', { orderId: '777', symbol: 'BTCUSDT', price: '43950.0', autoCancel: 'no' }],
    ['cancel-order', { orderId: '777' }],
  ]);
  await c.move(stop, 43_100);
  await c.cancel([{ coin: 'BTC', oid: stop.oid }]);
  const posts = rest.filter((r) => r.method === 'POST');
  assertEquals(posts.map((r) => [r.path, r.params]), [
    ['/api/v3/trade/modify-strategy-order', { category: 'USDT-FUTURES', orderId: '888', qty: '0.0100', stopLoss: '43100.0' }],
    ['/api/v3/trade/cancel-strategy-order', { category: 'USDT-FUTURES', orderId: '888' }],
  ]);
});

test("a position's TP / SL: the whole one placed, then changed where it is; a part of it beside", async () => {
  const { c, rest } = conn();
  c.onMessage(push('position', [{ symbol: 'BTCUSDT', posSide: 'long', size: '0.01', avgPrice: '45000', marginMode: 'crossed' }], 'snapshot'));
  await c.exits('BTC', 47_000, 44_000);
  const [placed] = rest.filter((r) => r.method === 'POST');
  const { clientOid: _, ...whole } = placed!.params;
  assertEquals(whole, { category: 'USDT-FUTURES', symbol: 'BTCUSDT', posSide: 'long', marginMode: 'crossed', tpTriggerBy: 'mark', slTriggerBy: 'mark', tpOrderType: 'market', slOrderType: 'market', type: 'tpsl', tpslMode: 'full', takeProfit: '47000.0', stopLoss: '44000.0' });
  c.onMessage(push('strategy-order', [{ symbol: 'BTCUSDT', orderId: '900', posSide: 'long', status: 'live', tpslMode: 'full', takeProfit: '47000', stopLoss: '44000' }]));
  await c.exits('BTC', null, 44_500);
  await c.exits('BTC', 48_000, null, 0.5);
  const [, changed, part] = rest.filter((r) => r.method === 'POST');
  assertEquals([changed!.path, changed!.params], ['/api/v3/trade/modify-strategy-order', { category: 'USDT-FUTURES', orderId: '900', qty: '0.0100', stopLoss: '44500.0' }]);
  assertEquals([part!.path, part!.params.tpslMode, part!.params.qty, part!.params.takeProfit, part!.params.stopLoss], ['/api/v3/trade/place-strategy-order', 'partial', '0.0050', '48000.0', undefined]);
  assertEquals([part!.params.tpTriggerBy, part!.params.slTriggerBy, part!.params.slOrderType], ['mark', undefined, undefined], 'a TP alone carries no SL settings');
});

test("a position's SL alone, or TP alone, goes with its own settings only", async () => {
  const { c, rest } = conn();
  c.onMessage(push('position', [{ symbol: 'BTCUSDT', posSide: 'short', size: '0.02', avgPrice: '45000', marginMode: 'isolated' }], 'snapshot'));
  await c.exits('BTC', null, 46_000);
  const [sl] = rest.filter((r) => r.method === 'POST');
  const { clientOid: _, ...alone } = sl!.params;
  assertEquals(alone, { category: 'USDT-FUTURES', symbol: 'BTCUSDT', posSide: 'short', marginMode: 'isolated', slTriggerBy: 'mark', slOrderType: 'market', type: 'tpsl', tpslMode: 'full', stopLoss: '46000.0' });
  const { c: c2, rest: rest2 } = conn();
  c2.onMessage(push('position', [{ symbol: 'BTCUSDT', posSide: 'long', size: '0.01', avgPrice: '45000', marginMode: 'crossed' }], 'snapshot'));
  await c2.exits('BTC', 47_000, null);
  const [tp] = rest2.filter((r) => r.method === 'POST');
  assertEquals([tp!.params.takeProfit, tp!.params.tpTriggerBy, tp!.params.tpOrderType, tp!.params.stopLoss, tp!.params.slTriggerBy], ['47000.0', 'mark', 'market', undefined, undefined]);
});

test("an algo's orders: several at once as one batch, reduce-only ones one by one, each by tradoor's id", async () => {
  const { c, sent } = conn();
  const kid = (id: string, price: number, reduceOnly = false) => ({ id, coin: 'BTC', buy: true, size: 0.002, price, tif: 'Alo' as const, reduceOnly });
  await c.childPlace([kid('a', 44_000), kid('b', 43_900), kid('c', 43_800)], 'Scale');
  await c.childPlace([kid('d', 44_000, true), kid('e', 43_900, true)], 'Close');
  assertEquals(sent.map((m) => [m.topic, m.args.map((a: any) => a.clientOid)]), [['batch-place', ['a', 'b', 'c']], ['place-order', ['d']], ['place-order', ['e']]]);
  assertEquals(sent[0].args[1], { symbol: 'BTCUSDT', qty: '0.0020', orderType: 'limit', price: '43900.0', timeInForce: 'post_only', clientOid: 'b', side: 'buy' });
  await c.childMove(kid('a', 44_050), null);
  await c.childCancel([kid('a', 0), kid('b', 0)], null);
  assertEquals(sent.slice(3).map((m) => [m.topic, m.args]), [
    ['modify-order', [{ clientOid: 'a', symbol: 'BTCUSDT', price: '44050.0', qty: '0.0020', autoCancel: 'no' }]],
    ['batch-cancel', [{ clientOid: 'a' }, { clientOid: 'b' }]],
  ]);
});

test("an algo's order reads back from what Bitget pushes: open, then filled at its average", () => {
  const { c } = conn();
  const kid = { id: 'td-kid', coin: 'BTC', buy: true, size: 0.01, price: 44_000, tif: 'Gtc' as const, reduceOnly: false };
  c.onMessage(push('order', [{ symbol: 'BTCUSDT', orderId: '1', clientOid: 'td-kid', side: 'buy', orderType: 'limit', price: '44000', qty: '0.01', cumExecQty: '0.004', orderStatus: 'partially_filled' }]));
  assertEquals(c.childState(kid), { open: true, remaining: 0.006, filled: 0.004, avg: 0, known: true });
  c.onMessage(push('order', [{ symbol: 'BTCUSDT', orderId: '1', clientOid: 'td-kid', side: 'buy', orderType: 'limit', price: '44000', qty: '0.01', cumExecQty: '0.01', orderStatus: 'filled' }]));
  c.onMessage(push('fill', [
    { symbol: 'BTCUSDT', execId: '1', orderId: '1', clientOid: 'td-kid', side: 'buy', execPrice: '44000', execQty: '0.004', execTime: '1' },
    { symbol: 'BTCUSDT', execId: '2', orderId: '1', clientOid: 'td-kid', side: 'buy', execPrice: '43990', execQty: '0.006', execTime: '2' },
  ]));
  const s = c.childState(kid);
  assertEquals([s.open, s.filled, s.known, Math.round(s.avg * 100) / 100], [false, 0.01, true, 43_994]);
});

test("every order tradoor places on Bitget carries its broker code: an entry of each kind and an algo's, alone or in a batch", async () => {
  const { c, sent } = conn();
  const kid = (id: string, price: number, reduceOnly = false) => ({ id, coin: 'BTC', buy: true, size: 0.002, price, tif: 'Gtc' as const, reduceOnly });
  await c.place(order({}));
  await c.place(order({ tif: 'Alo', tp: 47_000, sl: 43_000 }));
  await c.place(order({ kind: 'market', price: undefined, reduceOnly: true }));
  await c.childPlace([kid('a', 44_000), kid('b', 43_900)], 'Scale');
  await c.childPlace([kid('c', 44_000, true)], 'Close');
  const placing = sent.filter((m) => m.topic === 'place-order' || m.topic === 'batch-place');
  assertEquals(placing.length, 5);
  for (const m of placing) assertEquals(m.apiCode, BROKER.bitget, m.topic);
});

test('watching only: nothing is sent', async () => {
  const { c, sent } = conn();
  c.ref = { ...REF, mode: 'watch' };
  assert(/Watching only/.test(await c.place(order({}))));
  assertEquals(sent, []);
});

test('an order refused for the position mode goes once more in the other mode, and the mode is kept', async () => {
  const { c, sent, state } = conn((m) => ({ event: 'trade', id: m.id, code: '0', args: m.args.map((a: any) => ({ code: a.posSide ? '0' : '40774' })) }));
  assertEquals(await c.place(order({ kind: 'market', price: undefined })), null);
  assertEquals(sent.length, 2);
  assertEquals(sent[0].args[0].posSide, undefined);
  assertEquals(sent[1].args[0].posSide, 'long');
  assert(sent[0].args[0].clientOid !== sent[1].args[0].clientOid);
  assertEquals(state().twoSided, true);
});

test('the position mode is read from the account settings, with no position open', async () => {
  const { c, state } = conn();
  c.rest = async (_m: string, path: string) => ({ error: null, data: path === '/api/v3/account/settings' ? { holdMode: 'hedge_mode' } : { list: [] } });
  await c.snapshot(true);
  assertEquals(state().twoSided, true);
});

test("a market's leverage is read from the account settings on connecting, with no position open", async () => {
  const { c, state } = conn();
  c.available = 1000;
  const settings = { holdMode: 'one_way_mode', symbolConfigList: [{ category: 'USDT-FUTURES', symbol: 'BTCUSDT', marginMode: 'crossed', leverage: '150' }, { category: 'COIN-FUTURES', symbol: 'BTCUSD', marginMode: 'isolated', leverage: '3' }] };
  c.rest = async (_m: string, path: string) => ({ error: null, data: path === '/api/v3/account/settings' ? settings : { list: [] } });
  // As on connecting: the socket up, the orders and fills read, and the settings with them.
  await c.snapshot(false, true);
  assertEquals(state().assetData.BTC?.leverage, 150);
  assertEquals(state().assetData.BTC?.cross, true);
  // Its sizes at that leverage, not at 10×.
  assertEquals(Math.round(state().assetData.BTC!.maxBuy * 45_000.05), 150_000);
});

test('a leverage set stays after the account is read again', async () => {
  const { c, state } = conn();
  c.rest = async (_m: string, path: string) => ({ error: null, data: path === '/api/v3/account/settings' ? { symbolConfigList: [{ category: 'USDT-FUTURES', symbol: 'BTCUSDT', marginMode: 'crossed', leverage: '150' }] } : { list: [] } });
  await c.snapshot(false, true);
  // A fresh state, as after the account's sizes are worked out anew: the setting still gives 150×.
  c.state.assetData = {};
  c.sizes();
  assertEquals(state().assetData.BTC?.leverage, 150);
});

test('the equity follows a position as its price moves, between account pushes', () => {
  const { c, state } = conn();
  c.hub.marks = { BTC: 45_000 };
  c.onMessage(push('position', [{ symbol: 'BTCUSDT', posSide: 'long', holdMode: 'one_way_mode', size: '0.1', avgPrice: '45000', markPrice: '45000', unrealisedPnl: '0', marginSize: '45', leverage: '100', marginMode: 'crossed' }], 'snapshot'));
  c.onMessage(push('account', [{ totalEquity: '100', imr: '45', coin: [{ coin: 'USDT', available: '55' }] }], 'snapshot'));
  assertEquals(state().value, 100);
  // The mark up 100: the long 0.1 up 10, and the equity with it, with no account push.
  c.hub.marks = { BTC: 45_100 };
  c.priced();
  assertEquals(Math.round(state().value * 100) / 100, 110);
});

test('a fill reads the balance again, for the margin in use and what is free', async () => {
  const { c, state, rest } = conn();
  c.stopped = false;
  c.rest = async (_m: string, path: string) => (rest.push({ method: 'GET', path, params: {} }), { error: null, data: path === '/api/v3/account/assets' ? { accountEquity: '4.82', imr: '1.43', assets: [{ coin: 'USDT', available: '3.39' }] } : { list: [] } });
  c.onMessage(push('fill', [{ symbol: 'BTCUSDT', orderId: '1', execId: '9', side: 'sell', execPrice: '45000', execQty: '0.0001', execTime: String(Date.now()), fee: [] }]));
  await new Promise((r) => setTimeout(r, 1100));
  assertEquals(rest.some((r) => r.path === '/api/v3/account/assets'), true);
  assertEquals([state().value, state().marginUsed, state().withdrawable], [4.82, 1.43, 3.39]);
});

test("removing a position's TP keeps its SL: the order holding both cancelled, the SL placed again alone", async () => {
  const { c, rest } = conn();
  c.onMessage(push('position', [{ symbol: 'BTCUSDT', posSide: 'long', size: '0.01', avgPrice: '45000', marginMode: 'crossed' }], 'snapshot'));
  // Set one at a time, as the user did: Bitget's one order for the whole position holds both.
  c.onMessage(push('strategy-order', [{ symbol: 'BTCUSDT', orderId: '901', posSide: 'long', status: 'live', tpslMode: 'full', takeProfit: '47000', stopLoss: '44000' }]));
  const tp = c.state.orders.find((o: any) => o.kind === 'Take Profit Market');
  assertEquals(await c.cancel([{ coin: 'BTC', oid: tp.oid }]), null);
  const posts = rest.filter((r) => r.method === 'POST');
  assertEquals(posts.map((r) => r.path), ['/api/v3/trade/cancel-strategy-order', '/api/v3/trade/place-strategy-order']);
  const again = posts[1]!.params;
  assertEquals([again.tpslMode, again.stopLoss, again.takeProfit, again.posSide, again.type], ['full', '44000.0', undefined, 'long', 'tpsl']);
});

test('removing both legs places nothing again', async () => {
  const { c, rest } = conn();
  c.onMessage(push('position', [{ symbol: 'BTCUSDT', posSide: 'long', size: '0.01', avgPrice: '45000', marginMode: 'crossed' }], 'snapshot'));
  c.onMessage(push('strategy-order', [{ symbol: 'BTCUSDT', orderId: '902', posSide: 'long', status: 'live', tpslMode: 'full', takeProfit: '47000', stopLoss: '44000' }]));
  await c.cancel(c.state.orders.filter((o: any) => o.trigger !== null).map((o: any) => ({ coin: 'BTC', oid: o.oid })));
  assertEquals(rest.filter((r) => r.method === 'POST').map((r) => r.path), ['/api/v3/trade/cancel-strategy-order']);
});
