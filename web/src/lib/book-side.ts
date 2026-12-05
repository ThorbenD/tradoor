/**
 * One side of an order book: size by price, kept sorted in two flat arrays.
 *
 * A Map of 10,000 levels made every reader walk all of them: the best price
 * was a scan, trimming a sort, and a DOM of sixty rows went through the whole
 * side each frame. Sorted, the best is the last entry and any price range is
 * found by bisection. Levels are stored worst first, best last (a bid's key is
 * its price, an ask's the price negated, so both ascend towards the best).
 *
 * The levels sit in the middle of the arrays with room either side, so a level
 * coming in or going out moves whichever part is shorter: changes near the best
 * and far down the book both shift few entries, and dropping the far end moves
 * none.
 */
export class Side {
  private ks = new Float64Array(64);
  private qs = new Float64Array(64);
  /** Where the levels start in the arrays, and how many there are. */
  private h = 32;
  private n = 0;

  constructor(readonly bids: boolean) {}

  get size(): number {
    return this.n;
  }

  private key(price: number): number {
    return this.bids ? price : -price;
  }

  private price(key: number): number {
    return this.bids ? key : -key;
  }

  /** First place (from the start of the levels) whose key is at or above `k`. */
  private lower(k: number): number {
    const ks = this.ks;
    let [lo, hi] = [this.h, this.h + this.n];
    while (lo < hi) {
      const mid = (lo + hi) >>> 1;
      if (ks[mid]! < k) lo = mid + 1;
      else hi = mid;
    }
    return lo - this.h;
  }

  private find(price: number): number {
    const k = this.key(price);
    const i = this.lower(k);
    return i < this.n && this.ks[this.h + i] === k ? i : -1;
  }

  get(price: number): number | undefined {
    const i = this.find(price);
    return i < 0 ? undefined : this.qs[this.h + i];
  }

  has(price: number): boolean {
    return this.find(price) >= 0;
  }

  set(price: number, size: number): this {
    if (!Number.isFinite(price)) return this;
    const k = this.key(price);
    let i = this.lower(k);
    const { ks, qs, h, n } = this;
    if (i < n && ks[h + i] === k) {
      qs[h + i] = size;
      return this;
    }
    if (i < n / 2 ? h === 0 : h + n === ks.length) {
      this.room(Math.max(64, n * 2));
      i = this.lower(k);
    }
    const at = this.h;
    if (i < n / 2) {
      // The front moves down a place.
      this.ks.copyWithin(at - 1, at, at + i);
      this.qs.copyWithin(at - 1, at, at + i);
      this.h = at - 1;
    } else {
      this.ks.copyWithin(at + i + 1, at + i, at + n);
      this.qs.copyWithin(at + i + 1, at + i, at + n);
    }
    this.ks[this.h + i] = k;
    this.qs[this.h + i] = size;
    this.n = n + 1;
    return this;
  }

  delete(price: number): boolean {
    const i = this.find(price);
    if (i < 0) return false;
    const { h, n } = this;
    if (i < n / 2) {
      this.ks.copyWithin(h + 1, h, h + i);
      this.qs.copyWithin(h + 1, h, h + i);
      this.h = h + 1;
    } else {
      this.ks.copyWithin(h + i, h + i + 1, h + n);
      this.qs.copyWithin(h + i, h + i + 1, h + n);
    }
    this.n = n - 1;
    return true;
  }

  clear(): void {
    this.n = 0;
    this.h = this.ks.length >>> 1;
  }

  /** Arrays of `size`, the levels moved to the middle of them. */
  private room(size: number): void {
    const ks = new Float64Array(size);
    const qs = new Float64Array(size);
    const h = (size - this.n) >>> 1;
    ks.set(this.ks.subarray(this.h, this.h + this.n), h);
    qs.set(this.qs.subarray(this.h, this.h + this.n), h);
    [this.ks, this.qs, this.h] = [ks, qs, h];
  }

  /**
   * The whole side from a snapshot at once. Exchanges send a side best first
   * (or worst first), which is taken as it comes; only a side out of order is
   * sorted. A level at a time would shift the lot for each.
   */
  load(levels: readonly [number, number][]): void {
    const size = Math.max(64, levels.length * 2);
    if (this.ks.length < size) [this.ks, this.qs] = [new Float64Array(size), new Float64Array(size)];
    const { ks, qs } = this;
    const h = (ks.length - levels.length) >>> 1;
    let n = 0;
    for (const [p, q] of levels) {
      if (!Number.isFinite(p) || !(q > 0)) continue;
      ks[h + n] = this.key(p);
      qs[h + n] = q;
      n += 1;
    }
    let [up, down] = [true, true];
    for (let i = h + 1; i < h + n; i++) {
      if (ks[i]! < ks[i - 1]!) up = false;
      else if (ks[i]! > ks[i - 1]!) down = false;
    }
    if (down && !up) {
      ks.subarray(h, h + n).reverse();
      qs.subarray(h, h + n).reverse();
    } else if (!up) {
      const order = Array.from({ length: n }, (_, i) => i).sort((a, b) => ks[h + a]! - ks[h + b]! || a - b);
      const [k2, q2] = [order.map((i) => ks[h + i]!), order.map((i) => qs[h + i]!)];
      ks.set(k2, h);
      qs.set(q2, h);
    }
    // The same price twice: the one sent later stands, as a Map's would.
    let w = h;
    for (let r = h; r < h + n; r++) {
      if (w > h && ks[w - 1] === ks[r]) w -= 1;
      ks[w] = ks[r]!;
      qs[w] = qs[r]!;
      w += 1;
    }
    [this.h, this.n] = [h, w - h];
  }

  /** The best price: the highest bid, the lowest ask; past the end where the side is empty. */
  best(): number {
    if (this.n === 0) return this.bids ? Number.NEGATIVE_INFINITY : Number.POSITIVE_INFINITY;
    return this.price(this.ks[this.h + this.n - 1]!);
  }

  /** The farthest price held: the lowest bid, the highest ask. */
  worst(): number {
    if (this.n === 0) return this.bids ? Number.POSITIVE_INFINITY : Number.NEGATIVE_INFINITY;
    return this.price(this.ks[this.h]!);
  }

  /** The `i`th best price, 0 the best. */
  nth(i: number): number {
    return this.price(this.ks[this.h + this.n - 1 - i]!);
  }

  /** All but the best `keep`, dropped: the exchange stops telling of them. */
  keepBest(keep: number): void {
    if (this.n <= keep) return;
    this.h += this.n - keep;
    this.n = keep;
  }

  /** Each level priced from `low` to `high`, both included, with no copy made. Nothing may change the side meanwhile. */
  within(low: number, high: number, f: (price: number, size: number) => void): void {
    const [a, b] = this.bids ? [low, high] : [-high, -low];
    const end = this.h + this.n;
    for (let i = this.h + this.lower(a); i < end && this.ks[i]! <= b; i++) f(this.price(this.ks[i]!), this.qs[i]!);
  }

  /** The prices, best first: a copy, so the side may change while they are gone through. */
  keys(): number[] {
    const out: number[] = new Array(this.n);
    for (let i = 0; i < this.n; i++) out[i] = this.price(this.ks[this.h + this.n - 1 - i]!);
    return out;
  }

  /** `[price, size]`, best first: a copy, like a Map's entries read whole. */
  *[Symbol.iterator](): IterableIterator<[number, number]> {
    const prices = this.keys();
    const sizes = Array.from(this.qs.subarray(this.h, this.h + this.n)).reverse();
    for (let i = 0; i < prices.length; i++) yield [prices[i]!, sizes[i]!];
  }
}
