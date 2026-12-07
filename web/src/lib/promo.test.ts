/// <reference lib="deno.ns" />
import { assertEquals } from 'jsr:@std/assert@1';
import { caption, nextPromo, type Promo } from './promo-pick.ts';

const card = (id: number): Promo => ({ id, sponsor: 'BingX', title: `t${id}`, body: '', link: 'https://bingx.com', cta: '', image: null });

Deno.test('the cards take turns, round the list', () => {
  const cards = [card(10), card(20), card(30)];
  assertEquals(nextPromo(cards, 0)?.id, 10, 'none shown yet: the first');
  assertEquals(nextPromo(cards, 10)?.id, 20);
  assertEquals(nextPromo(cards, 30)?.id, 10, 'after the last, the first again');
  assertEquals(nextPromo([card(30), card(10), card(20)], 30)?.id, 10, 'in the owner’s order, not by age');
  assertEquals(nextPromo(cards, 25)?.id, 10, 'the last shown since deleted: from the top');
  assertEquals(nextPromo([], 0), null);
});

Deno.test('a caption loses its addresses, the button carries the link', () => {
  const body = '🎄 Festival is here!\n\n🗓 2026-12-02\n\nhttps://bingx.com/activity/Christmas2026?ref=WVGO7C\n\n#BingX';
  assertEquals(caption(body), '🎄 Festival is here!\n\n🗓 2026-12-02\n\n#BingX');
});
