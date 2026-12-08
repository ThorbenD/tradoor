# Exchange modules

Every exchange tradoor reads is a folder here, and the same exchange is one file
in `crates/venues/src` on the server side. An exchange's API changes in one place
on each side; nothing else in the app knows its URLs or its frames.

## A folder, a file a concern

Each file is loaded only by the bundle that needs it, so keep the concerns apart:

| file | exports | read by |
|---|---|---|
| `candles.ts` | `CANDLES` (chart sockets by venue), `rows` (REST candles) | `engine/venue-pack.ts` (lazy, its own chunk) |
| `flow.ts` | `FLOW` (every trade and the book) | `engine/orderflow-venues.ts` |
| `liquidations.ts` | `LIQUIDATIONS`, and `contractSize` where sizes are contracts | `lib/liquidation-direct.ts` |
| `funding.ts` | `funding` | `lib/funding.ts` |
| `socket.ts` | a `TradeSocket` the other files share | the files above |
| `contracts.ts` | `contractSize` for perpetuals sized in contracts | `lib/orderflow.ts` |

The shared parts are in three files, split so a bundle carries only what it uses:

- `kit.ts`: numbers, the relay's address, and the shapes every module answers in
  (`Rows`, `Funding`, `ContractSize`, `LiquidationEmit`).
- `kit-bars.ts`: REST and candles (`byTime` pages a range, `barAsker` corrects
  the bar under way, `relayed` asks through the server).
- `kit-frames.ts`: socket frames (`book`, `list`, `gunzip`, `everyMarket`).
- `kit-trades.ts`: for an exchange with a trade socket and no candle socket.
  Describe the socket once as a `TradeSocket`; `tradeCandles` builds the chart's
  bars from its trades (corrected from REST every few seconds) and `tradeFlow`
  the DOM and tape socket.

Sizes stay as the exchange sends them in sockets; contracts become coins in
`lib/orderflow.ts` (`CONTRACT`) and `lib/liquidation-direct.ts` (`CONTRACTS`).
Candle volume is always in coins.

## Adding an exchange

Server (`crates/venues`):

1. `src/<exchange>.rs`: the catalogue parser, `// ---- trades` with `TRADES`
   (a `TradeFeed`), and `// ---- liquidations` with `LIQUIDATIONS` where it
   publishes them. Test each on a saved answer.
2. `src/market.rs`: the `Exchange` and its `Venue`s (id, label, kind).
3. `src/lib.rs`: the module. `src/feed.rs`: the `trades` arm, and the
   liquidation feed in `LIQUIDATION_FEEDS`.
4. `bins/server`: `catalog.rs` (fetch), `dns.rs` (domains), `relay.rs` (REST
   and socket allow-lists, if browsers need the relay).

Page (`web/src`):

1. `venues/<exchange>/`: the files above, as it has them.
2. `lib/markets.ts`: `Venue`, `VENUES`, `EXCHANGE_NAME`.
3. `lib/exchanges.tsx`: `ExchangeId`, `EXCHANGES`. `lib/exchange-marks.ts`: the
   mark, from the exchange's own artwork, never a stand-in.
4. `lib/mark-order.ts`: appended at the end, with `MARK_NAMES` in
   `crates/render/src/chart.rs` (a test compares them; rebuild the wasm).
5. `engine/venue-pack.ts` (`CANDLES`, `rows`), `engine/orderflow-venues.ts`
   (`FLOW`), `lib/liquidation-direct.ts` (`LIQUIDATIONS`),
   `lib/liquidation-venues.ts` (`PERP_VENUES`), `lib/funding.ts`.
6. `engine/intervals.ts`: the bar lengths it lacks (`LACKS`); its own names for
   the rest stay in its `candles.ts`. `engine/history.ts` `RELAYED` if its REST
   answers no browser.
7. `lib/backtest.ts` (`FEES`), `bins/server/src/flow.rs` (`MARKETS`, its BTC market),
   `crates/frost-script/sources/cvdaggregated.frost` (an input, the line, the
   total).

## Updating an exchange

An API change touches its own files only: the URL or the frame in
`venues/<exchange>/` and `crates/venues/src/<exchange>.rs`, and the saved answer
its tests read. Run `cargo test -p tradoor-venues` and `deno task test`.
