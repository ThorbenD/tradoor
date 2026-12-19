/**
 * The themes lifted off pure black, and the one move of a workspace stored on their old
 * colours. Fetched by the page only for a workspace on pure black (lib/old-black says which).
 *
 * Pure black glows on a backlit desktop screen and bright strokes smear on it (an OLED phone
 * switches its black off and shows none of it). Cobalt Night's users move to Cobalt Dusk, its
 * softer twin; Night picked again in Settings carries `NIGHT_KEPT` and stays. Bybit keeps its
 * look on a near-black.
 */
import { onOldBlack } from './old-black';

export const COBALT_DUSK: Record<string, string> = {
  background: '#15181D', border: '#23272E', text: '#A0A5AF', crosshair: '#6E737D', labelBackground: '#252930',
  bull: '#D6D9DF', bear: '#5B87D9', ribbonFast: '#D6D9DF', ribbonSlow: '#5B87D9', ema200: '#D9646E',
  tpo: '#5B87D9', tpoOutside: '#3C414A', tpoPoc: '#D6D9DF',
  drawing: '#CDD1D8', drawingSelected: '#9FB9EA',
  study0: '#2962FF', study1: '#9C27B0', study2: '#FF9800', study3: '#00BCD4', study4: '#E91E63', study5: '#4CAF50',
  'ui.primary': '#5B87D9', 'ui.bg': '#111418', 'ui.surface': '#15181D', 'ui.border': '#272B32', 'ui.text': '#C9CDD4', 'ui.bull': '#D6D9DF', 'ui.bear': '#5B87D9',
};

export const BYBIT: Record<string, string> = {
  background: '#0C0C0E', border: '#212124', text: '#9E9E9E', crosshair: '#6B6B6B', labelBackground: '#212124',
  bull: '#06C167', bear: '#F63649', ribbonFast: '#06C167', ribbonSlow: '#F63649', ema200: '#8A63D2',
  tpo: '#C78500', tpoOutside: '#3A3A3A', tpoPoc: '#E6E6E6',
  drawing: '#F7A600', drawingSelected: '#FFCB66',
  study0: '#E4AF27', study1: '#E05BB0', study2: '#8A63D2', study3: '#43AFC4', study4: '#E5534B', study5: '#7BC96F',
  grid: '1', gridColor: '#1C1C1F',
  'ui.primary': '#F7A600', 'ui.bg': '#08080A', 'ui.surface': '#101013', 'ui.border': '#232327', 'ui.text': '#E0E0E0', 'ui.bull': '#06C167', 'ui.bear': '#F63649',
};

/** A stored theme on Cobalt Night or the old Bybit, moved; any other as it is. A switch of its own (borders, font) is kept. */
export function fromOldBlack(theme: Record<string, string>): Record<string, string> {
  if (!onOldBlack(theme)) return theme;
  const bear = theme.bear?.toUpperCase();
  if (bear === '#4F86F7') return { ...theme, ...COBALT_DUSK };
  if (bear === '#F63649' && theme['ui.primary']?.toUpperCase() === '#F7A600') return { ...theme, ...BYBIT };
  return theme;
}
