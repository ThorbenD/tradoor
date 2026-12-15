/**
 * Every venue the trade worker can trade on, by name: how its hub (one per
 * network) and an account's connection on it are made. The worker knows no
 * venue but through this table, so adding an exchange is a module beside the
 * others, a line here and a line in `VENUE_INFO`.
 */
import type { AccountRef, Network, Venue } from '../protocol';
import type { Signer } from '../signer';
import { BitgetConn, BitgetHub } from './bitget';
import { GateConn, GateHub } from './gate';
import type { Conn, Env, Hub } from './common';
import { HlConn, HlHub } from './hl';
import { LighterConn, LighterHub } from './lighter';

/** What some venues need from the worker: the signers, loaded once. */
export interface VenueDeps {
  hlSigner: () => Promise<Signer>;
  lighterSignerUrl: () => string;
}

export interface VenueModule {
  hub(network: Network, env: Env, deps: VenueDeps): Hub;
  conn(ref: AccountRef, hub: Hub): Conn;
}

export const MODULES: Record<Venue, VenueModule> = {
  hyperliquid: { hub: (n, env, d) => new HlHub(n, env, d.hlSigner), conn: (ref, hub) => new HlConn(ref, hub as HlHub) },
  lighter: { hub: (n, env, d) => new LighterHub(n, env, d.lighterSignerUrl), conn: (ref, hub) => new LighterConn(ref, hub as LighterHub) },
  bitget: { hub: (n, env) => new BitgetHub(n, env), conn: (ref, hub) => new BitgetConn(ref, hub as BitgetHub) },
  gate: { hub: (n, env) => new GateHub(n, env), conn: (ref, hub) => new GateConn(ref, hub as GateHub) },
};
