import { assertEquals } from 'jsr:@std/assert';
import type { OpenOrder } from './protocol.ts';
import { waitingExits } from './waiting-exits.ts';

const o = (oid: number, buy: boolean, size: number, x: Partial<OpenOrder> = {}): OpenOrder => ({ coin: 'BTC', oid, cloid: null, buy, price: 44_000, size, origSize: size, kind: 'Limit', trigger: null, triggerCondition: '', reduceOnly: false, positionTpsl: false, tif: 'Gtc', time: 0, ...x });
const stop = (oid: number, size: number, x: Partial<OpenOrder> = {}) => o(oid, false, size, { kind: 'Stop Market', trigger: 40_214, reduceOnly: true, ...x });

Deno.test("a ladder's stops wait on its buys, one each, size for size", () => {
  const orders = [o(1, true, 0.00073), o(2, true, 0.0011), stop(11, 0.00073), stop(12, 0.0011)];
  assertEquals(waitingExits(orders, 'BTC'), new Set(['11', '12']));
});

Deno.test("a stop with no resting buy its size guards the position: a partial one, or the whole one's", () => {
  const orders = [o(1, true, 0.00073), stop(11, 0.00073), stop(12, 0.004), stop(13, 0.0286, { positionTpsl: true })];
  assertEquals(waitingExits(orders, 'BTC'), new Set(['11']));
});

Deno.test('one buy answers for one stop only; a buy of the same side, another coin or a trigger does not', () => {
  const orders = [o(1, true, 0.001), stop(11, 0.001), stop(12, 0.001), o(2, false, 0.002), stop(13, 0.002), o(3, true, 0.003, { coin: 'ETH' }), stop(14, 0.003), o(4, true, 0.005, { trigger: 46_000, kind: 'Stop Market' }), stop(15, 0.005)];
  assertEquals(waitingExits(orders, 'BTC'), new Set(['11']));
});
