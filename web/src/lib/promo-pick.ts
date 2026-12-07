/** The sponsors' cards as the server sends them, and which comes next (lib/promo). */
export interface Promo {
  id: number;
  sponsor: string;
  title: string;
  body: string;
  link: string;
  cta: string;
  image: string | null;
  /** Seconds before it can be closed. */
  closeAfter?: number;
}

/** The card after the one last shown, round the list in the owner's order; the first when that one is gone. */
export function nextPromo(cards: readonly Promo[], last: number): Promo | null {
  const at = cards.findIndex((c) => c.id === last);
  return cards[(at + 1) % cards.length] ?? null;
}

/** The caption without its addresses: the button carries the link. */
export const caption = (body: string): string =>
  body
    .replace(/https?:\/\/\S+/g, '')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
