/**
 * tradoor's broker codes, by exchange: sent with every order tradoor places
 * so the exchange counts it as tradoor's. They are tradoor's own and the same
 * in every build — local, self-hosted, the VPS — so they live here, in the
 * source. A Docker build may pass its own (`VITE_BITGET_API_CODE`, set to the
 * same code in the Dockerfile), never needed to get tradoor's.
 */
export const BROKER = {
  /** Bitget's "Channel API Code" (FD broker): the `X-CHANNEL-API-CODE` header on REST, `apiCode` on WebSocket orders. */
  bitget: ((import.meta as { env?: Record<string, string | undefined> }).env?.VITE_BITGET_API_CODE) || 'b59zu',
  gate: ((import.meta as { env?: Record<string, string | undefined> }).env?.VITE_GATE_CHANNEL_ID) || 'tradoortradoor',
} as const;
