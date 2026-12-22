<p align="center">
  <a href="https://tradoorterminal.com/">
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="web/public/logo-full-dark.svg">
      <img src="web/public/logo-full.svg" width="220" alt="Tradoor Terminal">
    </picture>
  </a>
</p>

<p align="center">
  <b>A high-performance, open-source trading terminal in the browser.</b><br>
  Charts, market profile, footprints, an order book heatmap, a DOM, alerts, your own indicators and backtests, drawn by a Rust engine in WebAssembly, live from twenty-six exchanges.
</p>

<p align="center">
  <img alt="Rust and WebAssembly" src="https://img.shields.io/badge/Rust-WebAssembly-b7410e?style=flat-square&logo=rust">
  <img alt="WebGL2" src="https://img.shields.io/badge/WebGL2-OffscreenCanvas-990000?style=flat-square&logo=webgl&logoColor=white">
  <img alt="SolidJS" src="https://img.shields.io/badge/UI-SolidJS-2c4f7c?style=flat-square&logo=solid&logoColor=white">
  <img alt="PostgreSQL 18" src="https://img.shields.io/badge/PostgreSQL-18-336791?style=flat-square&logo=postgresql&logoColor=white">
  <img alt="License: AGPL-3.0" src="https://img.shields.io/badge/license-AGPL--3.0-3a3a3a?style=flat-square">
  <a href="https://github.com/tradoor-terminal/tradoor/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/tradoor-terminal/tradoor?style=flat-square&color=aafd35&labelColor=3a3a3a"></a>
</p>

<p align="center">
  <a href="https://tradoorterminal.com/"><img alt="Open Tradoor Terminal" src="https://img.shields.io/badge/Open%20tradoor-tradoorterminal.com-aafd35?style=for-the-badge&labelColor=070907" height="36"></a>
</p>

<p align="center">
  <a href="https://discord.gg/zCaWsFpXq4"><img alt="Join the tradoor Discord" src="https://img.shields.io/badge/Discord-Join-5865F2?style=for-the-badge&logo=discord&logoColor=white&labelColor=070907" height="36"></a>
  <a href="https://t.me/tradoorterminal"><img alt="tradoor announcements on Telegram" src="https://img.shields.io/badge/Telegram-News-26A5E4?style=for-the-badge&logo=telegram&logoColor=white&labelColor=070907" height="36"></a>
  <a href="https://t.me/+atMVUetB5DE5Y2E1"><img alt="tradoor chat on Telegram" src="https://img.shields.io/badge/Telegram-Chat-26A5E4?style=for-the-badge&logo=telegram&logoColor=white&labelColor=070907" height="36"></a>
</p>

<p align="center">
  <a href="https://ko-fi.com/rsalianto"><img alt="Support tradoor on Ko-fi" src="https://img.shields.io/badge/Ko--fi-Support%20tradoor-72A4F2?style=for-the-badge&logo=kofi&logoColor=white&labelColor=070907" height="36"></a>
  <a href="https://github.com/sponsors/rsalianto"><img alt="Support tradoor on GitHub" src="https://img.shields.io/badge/GitHub-Support%20tradoor-DB61A2?style=for-the-badge&logo=githubsponsors&logoColor=white&labelColor=070907" height="36"></a>
</p>

<p align="center">
  <a href="https://trendshift.io/repositories/324109?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-324109" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/324109/daily?language=Rust" alt="tradoor-terminal%2Ftradoor | Trendshift" width="250" height="55"/></a>
</p>

<p align="center">
  <a href="#features">Features</a> ·
  <a href="#frost-script">Frost Script</a> ·
  <a href="#run-it">Run it</a> ·
  <a href="#self-hosting">Self-hosting</a> ·
  <a href="#security">Security</a> ·
  <a href="#disclaimer">Disclaimer</a> ·
  <a href="docs/architecture.md">Architecture</a> ·
  <a href="https://github.com/tradoor-terminal/tradoor/discussions">Discussions</a> ·
  <a href="https://discord.gg/zCaWsFpXq4">Discord</a> ·
  <a href="https://t.me/tradoorterminal">Telegram</a>
</p>

https://github.com/user-attachments/assets/b2c01779-4422-43ef-a779-b952d131a8eb

**⚡ Light and fast.** The chart engine is Rust in a Web Worker, drawing with WebGL2 on an OffscreenCanvas, so the page thread never touches a candle. A minute chart with months behind it costs what one opened today does.

**📊 Order flow and market profile.** A DOM and a tape on every exchange, an order book heatmap under the candles, TPO profiles by session, footprints with bid and ask at every price, liquidations and net taker flow.

**🔥 Live from the source.** Twenty-six exchanges streamed straight to the browser: trades fold into the forming bar and order books fill the DOM, from one-second bars to a year.

**❄️ Your own indicators.** Frost Script, a small language that can only draw on its chart, with a Community to share scripts in.

**🔔 Alerts that keep watching.** RSI, Stoch RSI, crosses, MACD, Bollinger, VWAP, volume or your own Frost Script, on one market or a whole watchlist, weighed on the server and sent to Telegram, Discord or your phone with tradoor closed.

**🧪 Backtests in your browser.** Rules picked from lists or a Frost Script strategy, filled with each exchange's fees, slippage and funding, beside the chart or under it.

**✏️ 62 drawing tools.** Fibonacci, channels, pitchforks, Gann, anchored VWAP, volume profiles, long and short positions, kept with the market on every chart of it.

**📓 Journal and training.** Every position you draw becomes a trade that price settles, and a paper account trades Binance's perpetuals at live prices.

**🔓 Free and open.** AGPL-3.0, and one Docker image to host it yourself.

> **A tool, not advice.** tradoor terminal charts market data and works out technical studies from it. It is not a financial adviser or a broker, and every trade you make is your own decision. Read the [disclaimer](#disclaimer).

## Features

### Charts and workspace

<p align="center">
  <img src="docs/screenshots/charts.webp" alt="Six charts on one screen: BTCUSDT 4h with RSI and Stoch RSI, BTCUSDT 1h as TPO profiles, ETHUSDT, SOLUSDT, BTCUSDT spot and BTCUSDT on Bybit, with the watchlist, liquidations and values beside them" width="100%">
</p>

- Up to 20 charts at once; symbol, interval, crosshair and time kept in step
- Panels split, tab and dock by drag; layouts saved by name
- One second to a year, and timeframes of your own (7m, 3h, 5D, 18M…); linear, log or inverted, bar replay on any chart
- Panes that move, fold and maximize, the price scale on either side, a watermark, grid and candle colours of your own
- Drawings belong to the market and show on every chart and timeframe of it
- Watchlists, 24 themes, a US economic calendar
- Signed in with Telegram or Discord, the same workspace on every device
- tradoor messenger: one public room for everyone on the site, with how many are online
- Thirteen languages, chosen in Settings: English, Spanish, French, Portuguese, Russian, Turkish, Chinese, Japanese, Korean, Thai, Vietnamese, Indonesian and Malay

### Desktops

<p align="center">
  <img src="docs/screenshots/desktops.webp" alt="Three desktops named Swing, MTF and Scalp in the top bar, MTF on screen: four BTCUSDT charts on 4h, 1h, 15m and 5m beside the watchlist and liquidations" width="100%">
</p>

- Up to ten desktops, each a whole layout of its own with its own colours, like the virtual desktops of Linux
- Alt+1…9 (Alt+0 for the tenth) or a click on the strip in the top bar; double-click to rename one, right-click to close it
- Only the desktop on screen draws: the last two left stay paused and come back at once, the rest cost a few kB of saved layout each
- Each browser tab shows its own desktop, so two monitors can show two desktops, and the tabs' changes merge desktop by desktop
- Streams are shared: one exchange socket per venue and one trade feed per market, however many charts and desktops use them

### Themes

<p align="center">
  <img src="docs/screenshots/themes.webp" alt="The same BTCUSDT 4h chart in six themes: Ink on Paper, a white chart with white and black candles on a dark page; Cobalt Night, black with white and blue candles; Hyperliquid; Daylight, all white with green and red candles; Sketchbook, white with green and rose candles outlined in charcoal; and Binance" width="100%">
</p>

24 themes, each picked whole in Settings: dark, light, light charts on a dark page, black and white candles, and the looks of the Binance, Bybit, Hyperliquid and trade.xyz apps. Every colour can be changed after, and the theme is kept with the workspace, so it follows your account.

### Twenty-six exchanges

<p align="center">
  <img src="docs/screenshots/exchanges.webp" alt="The symbol search for BTC: the seventeen exchanges with how many markets each lists, then BTC's spot and perpetual markets on every exchange, Binance, OKX, Bybit, Hyperliquid, Bitget, Gate, Bitunix, Coinbase and on, with price, change and volume, the busiest first, and tabs for crypto, stocks, ETFs, indices, forex and commodities" width="100%">
</p>

Binance, Bybit, OKX, Bitget, Kraken, Hyperliquid, Lighter, Gate, Aster, HTX, Bitfinex, Deribit, Coinbase, Bitstamp, BingX, BloFin, Bitunix, Upbit, Bithumb, KuCoin, Crypto.com, HashKey, MEXC, WOOFi Pro, Nado and Poloniex: some 25,500 spot and perpetual markets in one search, grouped as crypto, stocks, ETFs, indices, forex and commodities. Also TOTAL, TOTAL2, TOTAL3, BTC.D and the other market measures, the VIX, Indonesia's IHSG, and the S&amp;P 500 and Nasdaq-100 as trade.xyz perpetuals.

### Indicators

<p align="center">
  <img src="docs/screenshots/indicators.webp" alt="The indicator picker: a search box, the Built-in, Community and My scripts tabs, favourites, the built-ins by what they are for, and New Frost Script" width="440">
</p>

Built-in, Community and My scripts in one searchable picker, and New Frost Script to write your own. EMA ribbon, EMA 200, RSI, Stoch RSI, MACD, Bollinger Bands, Keltner, Ichimoku, VWAP and VWAP levels, anchored VWAP, volume delta, cumulative volume delta (CVD) and CVD aggregated across exchanges, on-balance volume (OBV), volume profile, key levels, swing structure map, sessions, moon phases and open interest, each with its own settings, and those saved as the default it starts with. VWAP takes its anchor, price source, offset, bands in deviations or percent, and a timeframe of its own.

### Drawing tools

<p align="center">
  <img src="docs/screenshots/drawings.webp" alt="A Fibonacci retracement drawn over BTCUSDT's fall on the hourly chart, each level shaded and priced, with the drawing tools down the left side" width="100%">
</p>

- 46 kinds: lines, rays, channels, pitchforks, Fibonacci retracement, extension, fan and time zones, Gann box and fan, shapes, brushes, arrows, notes, price and date ranges, forecasts and bar patterns
- Anchored VWAP with bands, a fixed range volume profile with delta and up to 1,000 rows, and an anchored volume profile
- Long and short positions with targets and stops, each one a journal trade
- An object tree to hide, clone, group and delete them; styles saved by name, and a favourites bar
- Drawn in indicator panes too, on their own values; a drawing belongs to its market and shows on every chart and timeframe of it

### DOM and tape

<p align="center">
  <img src="docs/screenshots/dom-tape.webp" alt="The DOM for BTCUSDT on Binance, centred on the last price: volume, bids, sold, bought, asks and pull/stack at each price, beside the tape with its big trades lit" width="100%">
</p>

The order book by price on every exchange: bids, asks, what traded at each price, a volume profile and Pull/Stack. The tape prints every trade and lights the big ones, and can fold in the same coin's trades from other exchanges, spot, perpetual or both, each row with its exchange's mark.

### Order book heatmap

<p align="center">
  <img src="docs/screenshots/heatmap.webp" alt="A 1-minute BTCUSDT chart over the order book heatmap: bright bands where large resting orders sat, minute by minute, and the book's depth on the right edge" width="100%">
</p>

- The order book's resting size under the candles, minute by minute, so you see where the liquidity sat and when it was pulled
- Split mode starts with the chart's own book and its Spot or Perpetuals counterpart on the same exchange, where available. Change the selection in **Heatmap → Aggregate**. The book's sides can be shown together, apart, bids only or asks only.
- The server records Binance BTC, ETH and SOL perpetuals and BTCUSDT spot. Binance's older perpetual depth archive fills gaps where available. Spot history starts when the server begins collecting it. The browser can keep recordings for other markets.
- Set `TRADOOR_HEATMAP_DIR` or `--heatmap-dir` to a writable, persistent directory outside `TRADOOR_DATA_DIR` to append new samples to Zstandard files. Keep this directory in the server backup. The API also reads existing PostgreSQL history. The recorder synchronizes fine samples once a minute, retains them for seven days, and keeps minute snapshots for one year. Without this setting, the server continues recording in PostgreSQL.
- A lens that shows the size at a price, under the cursor or a finger

### Market profile and footprint

<p align="center">
  <img src="docs/screenshots/tpo.webp" alt="Three days of BTCUSDT TPO profiles on 30-minute letters, in the Ink on Paper theme: each half hour its own letter, the point of control, value area high and low, initial balance, single prints and the poor low marked" width="100%">
</p>

<p align="center">
  <img src="docs/screenshots/footprint.webp" alt="A 15-minute BTCUSDT footprint chart: sold and bought at every price side by side, a volume profile at the right, and a table of each bar's volume, delta and delta percent" width="100%">
</p>

- TPO profiles by day, week, month or session, with value area, POC, single prints and poor highs and lows
- Footprints as delta, bid and ask, volume, cluster or ladder, with a per-bar table
- Footprint history kept on the server for BTC and ETH; any other coin is recorded in your own browser, and a right-click fills an empty bar from Binance's trade history

### Bar replay

<p align="center">
  <img src="docs/screenshots/replay-footprint.webp" alt="A 15-minute BTCUSDT footprint in bar replay: the replay controls with play, one step forward, speed, step size and the date the chart stands at, the REPLAY badge, and every bar after it hidden, the per-bar table of volume and delta under the cells" width="100%">
</p>

- Pick a bar on any chart and everything after it is hidden; play the market forward from there, or a step at a time
- Half a step to ten steps a second, each step a whole bar or, where the chart's base bars are shorter, part of one: a 4-hour bar can fill in an hour at a time
- On candles and footprints alike, the indicators and the footprint's table moving with the bars; Jump to real-time brings the chart back to now

### Alerts

<p align="center">
  <img src="docs/screenshots/alerts.webp" alt="A new indicator alert for BTCUSDT: Stoch RSI %K crossing up through %D on 1h, and how often it would have fired in the last 1000 bars, with the latest times" width="100%">
</p>

- Indicator alerts on the chart's studies with your settings, or EMA, SMA, RSI and Bollinger at any length without adding them: oversold and overbought, divergences, crosses, MACD signal and histogram, bands, VWAP and last period's levels, volume spikes and price moves
- Up to four conditions, all or any of them; ready-made presets, yours from the chart and tradoor's
- How often it would have fired over the last 1,000 bars, before you save it
- One rule on a whole watchlist, each market firing on its own, and your own Frost Script with `alert()`
- Price alerts once or every time, re-armed when the price goes back
- From 15 minutes up on Binance, Bybit, OKX, Bitget, BingX and Hyperliquid they run on the server, 24/7, to Telegram, Discord or a browser notification; shorter ones and other exchanges run in your open tab, which says so
- Ten alert sounds made in the browser, for alerts, liquidations and big trades

### Liquidations, flow and signals

<p align="center">
  <img src="docs/screenshots/liquidations.webp" alt="The liquidations panel for BTCUSDT: totals and a tape of each liquidation" width="440">
</p>

- Liquidations from every perpetual exchange that publishes them, as a tape, totals and a feed on the chart
- Net taker flow per exchange, spot and perpetual: BTC and ETH on 24 markets from the server, any other coin counted in your browser
- A screener for three-drive patterns across 200 coins, with Telegram alerts

### Journal and training

<p align="center">
  <img src="docs/screenshots/journal.webp" alt="The journal's dashboard: net P&L, win rate, equity curve, P&L calendar and the latest trades" width="100%">
</p>

- Every long or short position you draw is a journal trade, settled by price
- A dashboard: P&amp;L, win rate, equity curve, calendar in money or R, by pair, side or strategy
- Paper trading: 100,000 USDT on Binance's BTC, ETH and SOL perpetuals at live prices, from the chart or the DOM
- Training mode: trade on 1m and read the trend on a timeframe you choose, 5m to 1D

### Strategy tester

<p align="center">
  <img src="docs/screenshots/strategy.webp" alt="The strategy tester under a 4-hour ETHUSDT chart: MACD with the trend over two years, its shorts and closes drawn on the chart, and the summary: net profit +90.81% against buy and hold -64.73%, drawdown, profit factor, win rate, expectancy, Sharpe, CAGR and costs" width="100%">
</p>

<p align="center">
  <img src="docs/screenshots/strategy-beside.webp" alt="The strategy tester's Strategy tab: templates, which way it trades, the MACD buy rule picked from lists, the money and leverage, and how far back it tests" width="100%">
</p>

- Backtest any chart in your browser: start from a template, pick rules from lists, or write a Frost Script strategy
- Each rule set reads back as a sentence, and the tester sits beside the chart or under it
- Filled at the next open, with each exchange's fees, slippage, funding and liquidation; a bar that hit both stop and target is decided by its 1m bars
- What the chart holds, a few months, years, a market's whole history or from a date, up to 100,000 bars
- Report: figures against buy and hold, trades on the chart, equity, drawdown, months, Monte Carlo
- Optimizer with a held-out part of the bars, the same strategy on other markets, forward testing, order notices and shareable links

### On a phone

<p align="center">
  <img src="docs/screenshots/mobile.webp" alt="tradoor on a phone: a 15-minute BTCUSDT chart with RSI and Stoch RSI, and the market, timeframe and drawing tools in the bottom bar" width="260">
</p>

The same terminal with touch gestures, on any browser with WebGL2, and a 2D canvas where there is none.

<p align="center">
  <img src="docs/screenshots/mobile-two.webp" alt="tradoor on a phone with two charts, one over the other: BTCUSDT 1h on top, its name lit as the chart in use, ETHUSDT 15m under it, and one bottom bar with the market, the timeframe and the desktop on a small monitor" width="260">
</p>

Two charts one over the other, each with its own market and timeframe, and one bottom bar for the chart last tapped. The desktops are there too: the monitor in the bottom bar shows which one, and a tap lists them all.

## Frost Script

```
input length = 20 min 2 max 500 "Length"
average = ema(close, length)
plot(average, "Average", blue)
mark(crossover(close, average), "Up", below, green)
```

tradoor's own language for indicators.

<p align="center">
  <img src="docs/screenshots/frost.webp" alt="EMA Cross's settings on the Source tab: what it does in a sentence, its whole Frost Script source with an alert on each cross, and Open a copy in Frost Script" width="440">
</p>

- **Draws:** lines, histograms, levels, fills, marks, labels, boxes, a table, background shading and candle colours.
- **Language:** texts, lists, your own functions, loops, and colours as `#hex` or `rgb()`.
- **Settings:** numbers, tick boxes, colours, choices and dates, like any built-in.
- **Alerts:** `alert(condition, "Text")` marks the bars where it held and makes the script an alert of its own, on one market or a watchlist, weighed at each close on the server or in your tab.
- **WaveTrend MTF:** a built-in momentum oscillator with a money flow (MFI) area, entry dots, the signals and divergences of other timeframes and a panel, written in Frost Script and open to read and change.
- **Other timeframes:** `timeframe("1d", f())` computes on the exchange's own daily, 4h or 5m candles from any chart, without looking ahead; and a script with its own pane can draw lines and labels on the candles.
- **Other markets:** `cvd("bybit-perp")`, `close("okx-spot:ETH")` and the like read another exchange's market on the chart's bars, loaded and streamed when first read. `close("index:US02Y")` reads one of the server's own series (the crypto caps, the VIX, IHSG, the Fed's target range and the two-year Treasury yield); the Fed Target less 2Y Yield indicator is the last two of them taken apart.
- **Built-ins as source:** most built-ins are written in Frost Script, EMA Cross and SMA Cross with their alerts among them. Open one's settings and the Source tab shows it, giving the same numbers. The five that need more than candles and their buyers say why.
- **Strategies:** `long`, `short`, `exit`, `stop` and `target` make a script a strategy for the strategy tester.
- **From Pine Script v6:** the editor copies instructions for an AI chat (Claude, ChatGPT, Gemini…) that converts a Pine v6 indicator or strategy. A conversion pasted with its line breaks lost, or with Pine left in it, is mended on the spot.
- **Community:** share a script under a username chosen once, with a description. Every public one is drawn live on the [showcase](https://tradoorterminal.com/community.html).
- **Docs:** the [reference](https://tradoorterminal.com/doc.html) has the whole language.

A script can only draw on its chart. It runs in a WebAssembly module that imports nothing, has no way to reach the network, the page or an account, and is held to limits on depth, memory and work. The worst a script can do is draw a wrong line. How it is built: [crates/frost-script](crates/frost-script/README.md).

## Run it

Needs Rust 1.95 with `wasm32-unknown-unknown`, `wasm-bindgen-cli` 0.2.128, Deno 2 and Docker (`wasm-opt` optional).

```sh
cp .env.example .env          # choose a database password
docker compose up -d          # PostgreSQL 18 on 127.0.0.1:5438
./scripts/build-wasm.sh       # chart engine and Frost Script module
cargo build --release

set -a; . ./.env; set +a
./target/release/tradoor-backfill binance-perp:BTCUSDT --from 2021-09-01 --track
./target/release/tradoor-recorder &
./target/release/tradoor-server

cd web && deno install && deno task dev   # http://127.0.0.1:5173
```

Markets are written `venue:SYMBOL`, for example `binance-perp:BTCUSDT`. One not backfilled still charts, from the exchange's REST API.

Tests: `cargo test`, then in `web/`: `deno task check`, `deno task test`, and `deno task size` after `deno task build`.

### Publishing a GitHub release

Choose a commit from `main` with the intended workspace version and `FORK_REVISION`, then create a branch such as `releases/0.14.1.2`. Use the full release tag without the leading `v`. A push to this branch checks the selected commit and publishes its aarch64 build. Create a new branch for the next release, even if only `FORK_REVISION` changes. Existing rolling branches such as `release/0.14` also work.

To run it manually, open **Actions → GitHub Release → Run workflow**, select the version branch, and choose `draft` or `publish`. The workflow skips a version that is already published at that commit. Publishing a draft keeps its release notes.

**Version and tag.** The tag is `v` plus the workspace version in `Cargo.toml`. The file `FORK_REVISION` is required and holds one positive whole number `n` of at most six digits (`1`, `2`, …, no `0`); the tag gets it as a fourth number: version `0.14.1` with revision `1` is released as `v0.14.1.1`. Without the file the release stops, because the tag would then be one that upstream can publish. That keeps this fork's releases apart from upstream's (`v0.14.1`) and ahead of them (`v0.14.1.1` is newer than `v0.14.1`). `Cargo.toml` keeps upstream's version, so merging upstream does not conflict on it. For another release of the same version, raise `FORK_REVISION` (`2`, `3`, …); after merging a new upstream version, set it back to `1`. `scripts/release-tag.sh` prints the tag; the workflow, the packaging and the Pi's updater all use these tags (three or four numbers, each without leading zeros and of at most six digits).

**A change to the updater does not travel with a release.** The updater is not part of the release archive; the Pi runs the copy that `deploy/pi/install.sh` put in `/usr/local/sbin`. After a merge that changes `deploy/pi/`, run `install.sh` on the Pi and then `sudo tradoor-update check` before you cut a release that needs the change (for example a new tag format). Until then the old updater skips what it does not understand and reports "nothing to do", without an error and without a Telegram message.

**A release that needs a newer updater is hidden from an older one.** The archive's name carries a generation, `ARCHIVE_GEN` in `deploy/pi/tradoor-update` (`scripts/release-archive.sh` prints the name). Raise it when a release must not be installed by the updater the Pi runs now. An older updater then does not find the archive: it logs that the release "has no build yet" and installs nothing. An updater of generation 2 or later also sends one Telegram message saying that the release needs a newer updater. Generation 2 starts with `v0.15.0.1`: only an updater of this generation keeps the HD heatmap when it rolls back to a database snapshot, and refuses a rollback onto a schema the older release cannot start on. An updater still installs releases of its own and every older generation, including those whose archive has the name without a generation.

**Rollout order for `v0.15.0.1`:** (1) merge, (2) on the Pi, from the merged checkout: stop the timer with `sudo systemctl stop tradoor-update.timer` and wait until `systemctl is-active tradoor-update.service` prints `inactive`, so no update runs while the script is replaced; then `sudo deploy/pi/install.sh` and `sudo tradoor-update check`; then start the timer again with `sudo systemctl start tradoor-update.timer`, (3) publish the release. The Pi installs it with the first nightly run after the 24-hour cooldown, or sooner with `sudo tradoor-update build v0.15.0.1` and `sudo tradoor-update deploy v0.15.0.1`. Step 2 can come before or after step 3: until it runs, the old updater leaves `v0.15.0.1` alone.

For a manual-only release cycle, set the repository Actions variable `RELEASE_ON_PUSH` to `false` before updating a release branch.

Keys: `a–z` symbol · `← →` timeframe · `/` or `Ctrl K` commands · `?` help · `Esc` cancel · `Delete` remove a drawing.

## Local mode

Your own tradoor, on a desktop, a home server or a VPS, with no Telegram or Discord bot. The server keeps one account, yours, and every browser you open it in signs in to that account. The journal, training, saved layouts, favourites, Frost Scripts, alerts and flow then work as they do on tradoorterminal.com, and every device shows the same data.

**With Docker:** nothing else to install.

```sh
cp .env.example .env     # set POSTGRES_PASSWORD and TRADOOR_LOCAL_PASSWORD (12+ characters)
docker compose -f compose.local.yml up -d --build
```

Open http://127.0.0.1:8080 and enter the password once in each browser. The first build takes a while.

**Without Docker:** the tools from [Run it](#run-it), then:

```sh
cp .env.example .env && docker compose up -d   # PostgreSQL only
./scripts/build-wasm.sh && cargo build --release
(cd web && deno install && deno task build)

set -a; . ./.env; set +a
./target/release/tradoor-recorder &
TRADOOR_LOCAL_MODE=true TRADOOR_WEB_DIR=./web/dist ./target/release/tradoor-server
```

Open http://127.0.0.1:8080. A browser on the same machine signs in automatically, with no password.

**Updating.** Your data lives in PostgreSQL and the data folder, which an update leaves alone. Database changes apply themselves when the server starts, and browsers stay signed in. A backup first costs a minute (without Docker for the app, drop `-f compose.local.yml`):

```sh
docker compose -f compose.local.yml exec postgres pg_dump -U tradoor tradoor > tradoor-backup.sql
```

With Docker, pull and rebuild; the containers restart on the new version:

```sh
git pull
docker compose -f compose.local.yml up -d --build
```

Without Docker, pull, rebuild all three parts, then stop and start the server and the recorder:

```sh
git pull
./scripts/build-wasm.sh && cargo build --release
(cd web && deno install && deno task build)
```

Reload the page afterwards. If a tab still shows the old version, a hard reload (Ctrl+Shift+R) fetches the new one. To go back, `git checkout` an earlier release tag and run the same steps. A newer version's database changes are not undone, so if the older server will not start, restore the backup into a fresh database.

**Who gets in.** Local mode has no guests. A request that names a browser without a session is refused, and that covers everything that belongs to someone: drawings, layouts, alerts, the journal, training. What belongs to no one stays open, as on any tradoor server: the page, the `/data` history files, and the shared market data (catalogue, relay, heatmap).

| From | Without `TRADOOR_LOCAL_PASSWORD` | With it |
|---|---|---|
| A browser on the server's machine | signs in automatically | enters the password once |
| Another device, through a proxy, or in Docker | refused | enters the password once |

"The server's machine" is checked strictly. The connection must come from loopback, carry no proxy header, and the page must be on `localhost` or `127.0.0.1`. A reverse proxy or a hostile page that points a domain at 127.0.0.1 therefore cannot get in. Wrong passwords are limited to 8 per address and 64 in total per 15 minutes. Settings → Account → **Sign out everywhere** ends every browser's session, for example after losing a phone.

**On a VPS or your network:** set the password, and put HTTPS in front so it never travels in clear text (`deploy/nginx` works as it is, or Caddy). On a machine other people can log in to, set the password even for local use. Anyone who can open a connection from that machine counts as being on it.

**Bots are optional.** With `TRADOOR_TELEGRAM_TOKEN` or the Discord keys set, Telegram or Discord can be linked to your account in Settings to receive alerts. They are never used to sign in. Browser push alerts need no keys.

**Trading keys** for the order system never reach the server, in local mode or not. They are encrypted in the browser that added them, and the browser only allows that on HTTPS or on `localhost`/`127.0.0.1`. A phone opening the server as `http://192.168.x.x` can chart but cannot add a trading account; HTTPS in front fixes that.

## How it's built

- **Engine:** Rust to WebAssembly (about 165 kB gzip) in a Web Worker, WebGL2 on an OffscreenCanvas.
- **History:** columnar partition files, about 16 bytes a minute: five years of BTCUSDT minutes in 42 MB, cached by the browser for a year.
- **Live:** exchange WebSockets straight to the browser; the server relays only when a browser can't reach an exchange.
- **Frost Script:** `crates/frost-script`, its own WebAssembly module; the server checks every saved script with the same crate.
- **Server:** Rust (Axum, Tokio) and PostgreSQL 18 for metadata only. Candles never enter the database.
- **UI:** SolidJS, about 70 kB brotli at start; the rest loads when it is first used.

```text
crates/core          candles, timeframes, indicators and studies
crates/codec         the partition format (docs/format.md)
crates/venues        the exchanges
crates/store         the data directory and PostgreSQL metadata
crates/ingest        archive and REST sync
crates/render        the chart as a pure model
crates/wasm          the browser engine
crates/frost-script  Frost Script
bins/server          API, /data and the web app
bins/backfill        download history
bins/recorder        keep tracked markets current
web/                 the SolidJS app (Vite, Deno)
migrations/          PostgreSQL schema
deploy/              compose, systemd and nginx
```

More in [docs/architecture.md](docs/architecture.md).

## Self-hosting

<details>
<summary><b>On a server</b></summary>

<br>

One image holds the binaries and the web app; `deploy/compose.yml` runs it beside PostgreSQL, and the host's nginx serves the app and proxies `/api` and `/data`.

```sh
# On your machine
docker build -t tradoor:latest .
ssh user@server 'sudo mkdir -p /var/www/tradoor && sudo chown $USER /var/www/tradoor'
docker save tradoor:latest | gzip | ssh user@server 'gunzip | docker load'
scp deploy/compose.yml deploy/nginx/tradoor.conf deploy/nginx/security-headers.conf deploy/nginx/http.conf user@server:/var/www/tradoor/
scp deploy/env.example user@server:/var/www/tradoor/.env

# On the server
cd /var/www/tradoor
nano .env        # POSTGRES_PASSWORD: openssl rand -hex 24
docker compose up -d
docker compose run --rm server tradoor-backfill binance-perp:BTCUSDT --from 2021-09-01 --track

sudo cp tradoor.conf /etc/nginx/sites-available/tradoor   # set server_name first
sudo cp security-headers.conf /etc/nginx/snippets/tradoor-security-headers.conf
sudo cp http.conf /etc/nginx/conf.d/tradoor.conf
sudo ln -s /etc/nginx/sites-available/tradoor /etc/nginx/sites-enabled/
sudo nginx -t && sudo systemctl reload nginx
sudo certbot --nginx -d tradoor.example.com
```

Migrations run when the server starts. To update, load a new image and run `docker compose up -d`. Without Docker, `deploy/systemd` runs the binaries directly.

**On a Raspberry Pi, without containers:** `deploy/pi/` holds the updater the Pi runs, `tradoor-update`, with its unit, timer, example configuration and `install.sh`. A published GitHub release carries a ready `aarch64` build (`tradoor-<tag>-linux-aarch64-gen<N>.tar.gz` and `SHA256SUMS`; releases up to `v0.14.1.1` have the name without `-gen<N>`), which the release workflow builds once. The updater itself is not in the archive: after a change in `deploy/pi/`, run `install.sh` on the Pi again and check with `sudo tradoor-update check` (an old updater ignores tags it does not know and says "nothing to do", and it does not see an archive of a newer generation, see [Publishing a GitHub release](#publishing-a-github-release)). Each night the Pi looks for a newer release that has its build and is at least 24 hours old, downloads it, checks the sum and that the build belongs to the tag's commit, takes a database snapshot, switches `/var/www/tradoor/current` to it, and rolls back by itself if the health check fails. Nothing is compiled on the Pi.

```sh
sudo tradoor-update status                 # installed and previous release, snapshots, hold
sudo tradoor-update deploy v0.14.1.1       # install a release that is already downloaded
sudo tradoor-update rollback [--with-db]   # back to the previous release, optionally with its database
sudo tradoor-update hold "reason"          # pause the nightly updates; `unhold` resumes them
```

`rollback` without `--with-db` keeps the database. An older release does not start on migrations it does not know, so the updater compares the database's newest migration with the one the previous release knows (from its `RELEASE`, or from the snapshot taken before the update) and refuses before it stops anything. From `v0.15.0.1` (migrations up to V71) back to `v0.14.1.1` (V67), use `sudo tradoor-update rollback --with-db`. If the previous release does not come up after a rollback without the database, the updater starts the current release again.

To return to a specific published build, set a hold, stage it with `sudo tradoor-update build v0.14.1.1`, and install it with `sudo tradoor-update deploy v0.14.1.1 --force`. The version must have the aarch64 archive and checksum attached, and it must know every migration in the database: from `v0.15.0.1` the old build fails its health check and the updater rolls back to `v0.15.0.1`, so use `rollback --with-db` for that step. Both the automatic health-check rollback and `rollback --with-db` copy the newer HD heatmap blocks into the matching database snapshot before restoring it. If the copy fails, the automatic rollback logs the missing history and continues; the message names the replaced `*_failed_*` database that still holds it. `prune` keeps only the newest of these after the next successful update, so save it before then. The manual command stops before switching databases. Heatmap archive files live outside the database and retain their separate HD files throughout the rollback.

The web app bakes in the site's public address (canonical URL, sitemap). Set it as the repository variable `SITE_URL` before releasing, as for the Docker image. With `MODE=stage` in `/etc/tradoor-update.conf` the Pi only downloads and reports; `MODE=auto` installs as well.

</details>

<details>
<summary><b>CI and releases</b></summary>

<br>

Every push runs the Rust tests, the WASM build, the web app's type check, build and size budget, and the script tests. A push to a version branch publishes a GitHub release with its ready `aarch64` build (see [Publishing a GitHub release](#publishing-a-github-release)). The Raspberry Pi installs it itself, with a database snapshot and a rollback if it does not come up healthy. The upstream project's Docker deploy to a server over SSH lives in `tradoor-terminal/tradoor`.

</details>

<details>
<summary><b>Options</b></summary>

<br>

- **`SITE_URL`** (repository variable): canonical URL, Open Graph image, `robots.txt` and sitemap, and links in Telegram messages.
- **Analytics:** none of tradoor's own. On Cloudflare, turn on Web Analytics for the site (Automatic setup) and Cloudflare adds its tag to each page; the page's policy allows it. Page views only, no cookie.
- **`TRADOOR_ADMIN_KEY`** (server `.env`, `openssl rand -hex 32`): opens `/online.html`, the status page, with readers, accounts, server load, Frost Script moderation and announcements.
- **Partner exchanges:** Rewards in the top bar lists referral links (`web/src/components/Referrals.tsx`), offered once per browser; `?noreferral` turns the offer off on a device.
- **Flow of other coins:** signed-in readers add up to seven coins of their own; the server records at most twenty at a time.
- **Indices:** TOTAL, BTC.D and the rest are worked out by the server from CoinGecko's figures; the VIX is Cboe's, delayed.
- **Hyperliquid minutes before December 2026** come from [Hydromancer's Reservoir](https://huggingface.co/datasets/Hydromancer/hyperliquid-reservoir) (CC BY 4.0): `tradoor-backfill hyperliquid-perp:HYPEUSD --from 2025-11-18 --hydromancer --track`.

</details>

<details>
<summary><b>Browser ids and moving data</b></summary>

<br>

Each browser makes a random id (Settings → Advanced) that its drawings, layout, watchlists, indicators and alerts are kept under. Sign in with Telegram or Discord to carry them to other devices.

```sh
docker compose exec server tradoor-server adopt <your-browser-id>   # claim drawings saved before ids existed
RSALIANTO_DATABASE_URL=postgres://… scripts/export-rsalianto-drawings.sh > drawings.jsonl
./target/release/tradoor-server import-drawings drawings.jsonl --owner <your-browser-id>
ssh user@server 'bash -s' < scripts/export-signals.sh > signals.tar.gz   # the screener's record
./target/release/tradoor-server signal-research signals.jsonl
```

</details>

## Security

- **Sessions:** a Telegram sign-in gives the browser a random token, and the server keeps only its hash. `/signout` to the bot ends every session.
- **Local mode:** no guests; a browser without a session reaches nothing of anyone's. A session comes without a password only to a browser on the server's own machine (loopback, no proxy headers, loopback `Host` and `Origin`), and otherwise for the password, compared in constant time and limited to 8 wrong tries per address and 64 in total per 15 minutes (`bins/server/src/local.rs`).
- **Rate limits** per address and per kind of request, and per exchange host for the relay (`bins/server/src/limits.rs`).
- **Relay:** only the exchanges' market data calls, over HTTPS, without following redirects.
- **Database:** every value goes in as a bound parameter.
- **Page:** a strict Content Security Policy with no inline scripts, and user text is always shown as text, never as HTML.
- **Frost Script:** limits on size, depth, memory and steps; the server checks scripts on a thread of their own, four at a time.

The server reads the visitor's address from nginx's `X-Real-IP`, so it must only be reachable through nginx; `deploy/compose.yml` publishes it on loopback. `http.conf` keys nginx's limits on Cloudflare's `CF-Connecting-IP`, which is trustworthy only where nginx admits nothing but Cloudflare (`allow` its ranges, `deny all`). After certbot adds its HTTPS block, merge `tradoor.conf`'s locations into the site by hand.

## Supporting tradoor

tradoor is free and open source, with nothing behind a paywall, and it stays
that way. Keeping it running and growing still costs something: servers,
history storage and bandwidth, the AI tools it's built with, and a lot of
development time.

Four ways to help, if you want to:

- **[Support on Ko-fi](https://ko-fi.com/rsalianto)**, a one-off tip.
- **[Sponsor on GitHub](https://github.com/sponsors/rsalianto)**, monthly or once.
- **Sign up on an exchange through tradoor's links** (Rewards, in the top bar).
  You pay the same fees or less; the exchange shares a part with tradoor.
- **Star the repo and tell a trader friend.**

<!--
Shown once the first one joins.

### Sponsors

Monthly sponsors from $50, by name or logo.

### Featured exchanges

Exchanges that support tradoor. Their links are referral links.

Being featured changes nothing in the app: every exchange tradoor supports is
charted and traded the same way.
-->

## Disclaimer

tradoor terminal ([tradoorterminal.com](https://tradoorterminal.com/)) is software: a tool that charts market data and works out technical studies from it. It is not a financial adviser, an investment adviser, a broker or an exchange, and it is not licensed or registered as any of them.

- **Not advice.** Nothing tradoor terminal shows is investment advice or a recommendation to buy, sell or hold anything: not its charts, indicators, market profile, signals, alerts or backtests, not the training account, and not the scripts people share in the Community. Signals and backtests tell you what a set of rules found in past data, and the past promises nothing about the future.
- **Your money stays with you.** tradoor terminal never holds your funds and is not a party to any trade you make on an exchange.
- **Data as the exchanges send it.** Prices, order books, trades and liquidations come straight from the exchanges and can be late, incomplete or wrong, and the site itself can be slow or unavailable.
- **Your decisions, your risk.** Trading crypto can lose all you put in, and with leverage it can happen fast. Every decision and every trade is yours, and so is its result. tradoor terminal and its authors are not liable for any loss or damage that comes from using it.
- **Where you live.** Not every exchange or product is allowed in every country. Making sure you may use them is up to you.
- **As is.** The software comes with no warranty of any kind, as sections 15 and 16 of the [license](LICENSE) set out.

## License

[GNU Affero General Public License, version 3](LICENSE). If you run a modified version for others over a network, you must offer them its source.

Copyright © 2026 rsalianto.
