/**
 * Weather over the chart's owl (components/ChartMark): a small scene in the owl's
 * own box, each kind its own chunk, fetched only once a chart shows the owl and the
 * page is idle. A scene is a few elements moved by CSS (transform and opacity, so
 * the browser's compositor runs it and no script runs per frame); the owl only tells
 * it what it did. Rain, wind and the rest are one more file each and one line below.
 */

/** A scene of weather around one owl. */
export interface Weather {
  /** The owl shook itself (a wingbeat on its perch): what lay on it falls off. */
  shake(): void;
  /** Taken off its perch: the weather breaks up. */
  scatter(): void;
  /** Back on its perch: the weather comes back, a moment later. */
  settle(): void;
  /** Its chart is paused (a desktop out of sight): nothing moves, nothing is drawn. */
  pause(paused: boolean): void;
  dispose(): void;
}

/** Makes a scene in the owl's box (its button). */
export type MakeWeather = (box: HTMLElement) => Weather;

const kinds = {
  snow: () => import('./snow'),
} satisfies Record<string, () => Promise<{ make: MakeWeather }>>;

export type WeatherKind = keyof typeof kinds;

/** The weather now; the one place it is chosen (later by season, by the market, or by a setting). */
export const weatherNow = (): WeatherKind | undefined => 'snow';

export const bringWeather = async (kind: WeatherKind): Promise<MakeWeather> => (await kinds[kind]()).make;
