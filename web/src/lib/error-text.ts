/** What went wrong, as words: an Error's message, or whatever was thrown, written out. Imports nothing, so workers take it alone. */
export const errorText = (e: unknown): string => (e instanceof Error ? e.message : String(e));
