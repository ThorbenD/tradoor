/**
 * Every venue the trade worker can trade on, by name: how its hub (one per
 * network) and an account's connection on it are made. The worker knows no
 * venue but through this table, so adding an exchange is a module beside the
 * others, a line here and a line in `VENUE_INFO`.
 *
 * Each module is loaded the first time an account of its venue attaches:
 * training opens with the paper venue alone, none of the exchanges' code.
 */
import type { AccountRef, Network, Venue } from '../protocol';
import type { Signer } from '../signer';
import type { Conn, Env, Hub } from './common';

/** What some venues need from the worker: the signers, loaded once. */
export interface VenueDeps {
  hlSigner: () => Promise<Signer>;
  lighterSignerUrl: () => string;
}

export interface VenueModule {
  hub(network: Network, env: Env, deps: VenueDeps): Hub;
  conn(ref: AccountRef, hub: Hub): Conn;
}

const LOADERS: Record<Venue, () => Promise<VenueModule>> = {
  hyperliquid: async () => {
    const { HlConn, HlHub } = await import('./hl');
    return { hub: (n, env, d) => new HlHub(n, env, d.hlSigner), conn: (ref, hub) => new HlConn(ref, hub as InstanceType<typeof HlHub>) };
  },
  lighter: async () => {
    const { LighterConn, LighterHub } = await import('./lighter');
    return { hub: (n, env, d) => new LighterHub(n, env, d.lighterSignerUrl), conn: (ref, hub) => new LighterConn(ref, hub as InstanceType<typeof LighterHub>) };
  },
  bitget: async () => {
    const { BitgetConn, BitgetHub } = await import('./bitget');
    return { hub: (n, env) => new BitgetHub(n, env), conn: (ref, hub) => new BitgetConn(ref, hub as InstanceType<typeof BitgetHub>) };
  },
  gate: async () => {
    const { GateConn, GateHub } = await import('./gate');
    return { hub: (n, env) => new GateHub(n, env), conn: (ref, hub) => new GateConn(ref, hub as InstanceType<typeof GateHub>) };
  },
  paper: async () => {
    const { PaperConn, PaperHub } = await import('./paper');
    return { hub: (n, env) => new PaperHub(n, env), conn: (ref, hub) => new PaperConn(ref, hub as InstanceType<typeof PaperHub>) };
  },
};

const loaded = new Map<Venue, Promise<VenueModule>>();

/** A venue's module, loaded once. */
export function moduleOf(venue: Venue): Promise<VenueModule> {
  let m = loaded.get(venue);
  if (!m) {
    m = LOADERS[venue]();
    loaded.set(venue, m);
    // A failed load (a deploy in between) is tried again next time.
    m.catch(() => loaded.delete(venue));
  }
  return m;
}
