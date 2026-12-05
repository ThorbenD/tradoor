/** The sponsors' cards as the server sends them, and which comes next (lib/promo). */
export interface Promo {
  id: number;
  sponsor: string;
  title: string;
  body: string;
  link: string;
  cta: string;
  image: string | null;
}

/** The card after the one last shown, round the list. */
export function nextPromo(cards: readonly Promo[], last: number): Promo | null {
  return cards.find((c) => c.id > last) ?? cards[0] ?? null;
}

/** The caption without its addresses: the button carries the link. */
export const caption = (body: string): string =>
  body
    .replace(/https?:\/\/\S+/g, '')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
