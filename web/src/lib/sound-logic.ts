/**
 * The arithmetic of the page's sounds, apart from Web Audio so it can be
 * tested: what a stored setting reads as, how a size turns into loudness,
 * length and pitch, and the gate that keeps a burst from becoming a wall of
 * sound. No imports: the panels carry it, and the synth (lib/sounds) plays it.
 */

/** The ten sounds, by id. Their names and voices are lib/sounds'. */
export const SOUND_IDS = ['chime', 'double', 'bell', 'thud', 'rise', 'fall', 'click', 'coin', 'pop', 'alarm'] as const;
export type SoundId = (typeof SOUND_IDS)[number];

/** One place a sound plays: whether, which, and how loud (0 to 1). */
export interface SoundUse {
  on: boolean;
  sound: SoundId;
  volume: number;
}

/** A sound for things with a size: nothing below `minUsd`. */
export interface SizedUse extends SoundUse {
  minUsd: number;
}

export interface SoundPrefs {
  alerts: SoundUse;
  liquidations: SizedUse;
  trades: SizedUse;
  /** Sounds a second at most, alerts aside. */
  perSecond: number;
}

/** Smallest sizes that sound, down to a dollar: a small coin's liquidations are small. */
export const SOUND_MIN_USD = [1, 10, 100, 1_000, 10_000, 50_000, 100_000, 250_000, 500_000, 1_000_000] as const;
export const PER_SECOND = [1, 2, 3, 4, 5, 6, 8, 10, 15, 20, 30] as const;

export const SOUND_DEFAULTS: SoundPrefs = {
  alerts: { on: true, sound: 'chime', volume: 0.6 },
  liquidations: { on: false, sound: 'double', volume: 0.5, minUsd: 10 },
  trades: { on: false, sound: 'click', volume: 0.4, minUsd: 10_000 },
  perSecond: 15,
};

const isSound = (v: unknown): v is SoundId => SOUND_IDS.includes(v as SoundId);
const unit = (v: unknown, fallback: number): number => (typeof v === 'number' && v >= 0 && v <= 1 ? v : fallback);

function useOf(raw: unknown, base: SoundUse): SoundUse {
  const r = (raw && typeof raw === 'object' ? raw : {}) as Partial<SoundUse>;
  return { on: typeof r.on === 'boolean' ? r.on : base.on, sound: isSound(r.sound) ? r.sound : base.sound, volume: unit(r.volume, base.volume) };
}

function sizedOf(raw: unknown, base: SizedUse): SizedUse {
  const min = (raw as Partial<SizedUse> | null)?.minUsd;
  return { ...useOf(raw, base), minUsd: typeof min === 'number' && min > 0 && min <= 1e9 ? min : base.minUsd };
}

/** Stored settings as they read: anything missing or wrong is the default. */
export function readSoundPrefs(raw: unknown): SoundPrefs {
  const r = (raw && typeof raw === 'object' ? raw : {}) as Partial<Record<keyof SoundPrefs, unknown>>;
  const d = SOUND_DEFAULTS;
  return {
    alerts: useOf(r.alerts, d.alerts),
    liquidations: sizedOf(r.liquidations, d.liquidations),
    trades: sizedOf(r.trades, d.trades),
    perSecond: PER_SECOND.includes(r.perSecond as (typeof PER_SECOND)[number]) ? (r.perSecond as number) : d.perSecond,
  };
}

/** How far past its minimum a size is: 0 at it, 1 at a hundred times it, on a log scale. */
export function sizeReach(usd: number, minUsd: number): number {
  if (!(usd > 0) || !(minUsd > 0) || usd <= minUsd) return 0;
  return Math.min(1, Math.log10(usd / minUsd) / 2);
}

/** What a sound of a size plays as: `gain` and `length` multiply the voice, `pitch` its frequencies. */
export interface Shape {
  gain: number;
  length: number;
  pitch: number;
}

/** Semitones of a major pentatonic over an octave and a half: any of them sound well together. */
const PENTATONIC = [0, 2, 4, 7, 9, 12, 14, 16, 19, 21] as const;

/**
 * A note of the scale: the upper side on its top five, the lower an octave
 * under, the bigger the lower. A burst then plays as a run of notes in one key.
 */
export function scaleNote(reach: number, up: boolean): number {
  const step = Math.round(Math.min(1, Math.max(0, reach)) * 4);
  return 2 ** ((PENTATONIC[(up ? 9 : 4) - step] ?? 0) / 12) / 2;
}

/** A liquidation: louder, longer and lower the bigger, a long closed out an octave under a short. */
export function liquidationShape(usd: number, minUsd: number, long: boolean): Shape {
  const r = sizeReach(usd, minUsd);
  return { gain: 0.45 + 0.55 * r, length: 1 + 1.2 * r, pitch: scaleNote(r, !long) };
}

/** A trade: buys up the scale, sells an octave under; louder and a touch longer the bigger. */
export function tradeShape(usd: number, minUsd: number, buy: boolean): Shape {
  const r = sizeReach(usd, minUsd);
  return { gain: 0.4 + 0.6 * r, length: 1 + 0.5 * r, pitch: scaleNote(r, buy) };
}

/** A sound let through, and how long after now it plays (ms). */
export interface Slot<T> {
  item: T;
  delay: number;
}

/**
 * The gate for bursts. Sounds asked for within `batchMs` of each other wait
 * together; when the batch is let go they play one after another, biggest
 * first, `1000 / perSecond` apart, so a burst is a run of notes rather than
 * a wall or a few survivors. Only a sound that would wait past `backlogMs`
 * stays quiet, and the biggest of a batch still plays at once if it outweighs
 * everything heard in the last second. A key heard once is not heard again for
 * a minute, so two panels on the same feed sound once.
 */
export class SoundGate<T> {
  private waiting: { item: T; weight: number }[] = [];
  private played: { at: number; weight: number }[] = [];
  private heard = new Map<string, number>();
  private nextAt = 0;

  constructor(public perSecond: number, readonly batchMs = 60, readonly backlogMs = 2_000) {}

  /** Asks for a sound; false when its key was heard already. */
  offer(key: string, item: T, weight: number, now: number): boolean {
    if (this.heard.has(key)) return false;
    this.heard.set(key, now);
    if (this.heard.size > 4_000) for (const [k, t] of this.heard) if (now - t > 60_000) this.heard.delete(k);
    this.waiting.push({ item, weight });
    return true;
  }

  get pending(): boolean {
    return this.waiting.length > 0;
  }

  /** The batch let go: what plays and when, biggest first. */
  take(now: number): Slot<T>[] {
    this.played = this.played.filter((p) => now - p.at < 1_000);
    const gap = 1_000 / Math.max(1, this.perSecond);
    const sorted = this.waiting.sort((a, b) => b.weight - a.weight);
    this.waiting = [];
    const out: Slot<T>[] = [];
    let at = Math.max(now, this.nextAt);
    for (const w of sorted) {
      if (at - now > this.backlogMs) break;
      out.push({ item: w.item, delay: at - now });
      this.played.push({ at, weight: w.weight });
      at += gap;
    }
    this.nextAt = at;
    const top = sorted[0];
    if (top && !out.length && this.played.every((p) => top.weight > p.weight)) {
      out.push({ item: top.item, delay: 0 });
      this.played.push({ at: now, weight: top.weight });
    }
    return out;
  }
}
