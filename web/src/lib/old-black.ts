/**
 * Whether a stored theme is on pure black, as Cobalt Night and Bybit were before they were
 * lifted off it: such a workspace is moved once (lib/black-moves, fetched only then). Small on
 * purpose: it is checked at start.
 */
export const NIGHT_KEPT = 'cobaltNight';

export const onOldBlack = (theme: Record<string, string> | undefined): boolean => !!theme && !theme[NIGHT_KEPT] && theme.background === '#000000';
