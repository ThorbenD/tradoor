/**
 * Whether a stored theme is Cobalt Night from before Cobalt Dusk, still to be moved to it
 * (lib/cobalt-dusk, fetched only then). Small on purpose: it is checked at start.
 */
export const NIGHT_KEPT = 'cobaltNight';

export const onCobaltNight = (theme: Record<string, string> | undefined): boolean =>
  // Night's blue on its black is its own: no other theme has the two.
  !!theme && !theme[NIGHT_KEPT] && theme.background === '#000000' && theme.bear?.toUpperCase() === '#4F86F7';
