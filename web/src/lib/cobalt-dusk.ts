/**
 * Cobalt Dusk's colours, and the one move of a workspace stored on Cobalt Night to it,
 * fetched by the page only for a workspace on Night (lib/cobalt-night says which).
 *
 * Cobalt Night's pure white on pure black glows and smears on a backlit desktop screen (an
 * OLED phone switches its black off and shows none of it), so its users were moved to Dusk
 * once. Picked again in Settings, Night carries `NIGHT_KEPT` and stays.
 */
import { onCobaltNight } from './cobalt-night';

export const COBALT_DUSK: Record<string, string> = {
  background: '#15181D', border: '#23272E', text: '#A0A5AF', crosshair: '#6E737D', labelBackground: '#252930',
  bull: '#D6D9DF', bear: '#5B87D9', ribbonFast: '#D6D9DF', ribbonSlow: '#5B87D9', ema200: '#D9646E',
  tpo: '#5B87D9', tpoOutside: '#3C414A', tpoPoc: '#D6D9DF',
  drawing: '#CDD1D8', drawingSelected: '#9FB9EA',
  study0: '#2962FF', study1: '#9C27B0', study2: '#FF9800', study3: '#00BCD4', study4: '#E91E63', study5: '#4CAF50',
  'ui.primary': '#5B87D9', 'ui.bg': '#111418', 'ui.surface': '#15181D', 'ui.border': '#272B32', 'ui.text': '#C9CDD4', 'ui.bull': '#D6D9DF', 'ui.bear': '#5B87D9',
};


/** A stored theme on Cobalt Night, from before Dusk, as Dusk; any other as it is. A switch of its own (borders, grid) is kept. */
export function fromCobaltNight(theme: Record<string, string>): Record<string, string> {
  return onCobaltNight(theme) ? { ...theme, ...COBALT_DUSK } : theme;
}
