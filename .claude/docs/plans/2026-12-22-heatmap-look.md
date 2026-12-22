# Plan: the TradeMania look for the heatmap (colour, rows, columns, aggregation)

Spec, authoritative for requirements and acceptance: `.claude/docs/specs/2026-12-22-heatmap-look-design.md`. Background: `.claude/docs/specs/2026-12-20-heatmap-detail-design.md` and `.claude/docs/plans/2026-12-20-heatmap-detail.md` (5 USD rows, `ROWS` 1024, PR #20). The comparison report with screenshots is `/Users/thorben.dreier/dev/projects/tradoor/.claude/sdd/tradermania-compare/report.md`.

This plan is self-contained. Implement it without further context.

## Ground rules

- **Branch:** `ThorbenD/heatmap-look`, the branch that holds this plan. It is based on `ThorbenD/fork-sync-v015` (PR #20). It becomes a separate follow-up PR. Do not commit to `ThorbenD/fork-sync-v015`. Do not touch the main checkout, `frost-anchor`, or the `fork-sync-v015` worktree. A local preview runs from that worktree: do not stop it. Start your own preview on another port.
- **Commits:** use Thorben's configured git identity (`thodre`). Add no AI attribution: no `Co-Authored-By`, no "Generated with" line, no mention of Claude or Codex. Make focused commits, one per item below. Do not push or open a PR unless the coordinator asks.
- **Production:** the Pi with its own updater. Never deploy, and never test against the Pi.
- **Questions:** behaviour, design and trade-off questions go straight to Thorben, in short German with a recommendation. Then continue on your own. Only the finished result goes back to the coordinator.
- Read the repository's `README.md` and `AGENTS.md` or `CLAUDE.md`, if present, before you start.

## Decisions already taken (Thorben, 2026-12-22)

1. Colour: "Abyss" (navy, blue, cyan, white) becomes the default for every layer. Its floor is opaque and near black. The visibility threshold drops: "med" goes to about the 30 % quantile, from 75 %. In split mode, spot and perp share this map and are mixed additively (`screen`) instead of drawing red over teal.
2. Rows: when zoomed out, fold rows so that a cell is at least about 2 device px tall. Keep 5 USD rows when zoomed in.
3. Columns: one heatmap column per candle. A column's value is the book at the candle's close. The live candle shows the book as it stands.
4. Aggregation: both fixes. `auto` now means the chart's own venue plus its spot or perp twin. An aggregated tape, one with several markets joined by `+`, is never filled with its own market's history.

## Where things are

| Concern | File |
|---|---|
| Colormaps, ramp alpha, settings, defaults, parsing (`readHeat`, `writeHeat`), `heatStep`, `heatArchive` | `web/src/lib/heatmap.ts`, tests in `web/src/lib/heatmap.test.ts` |
| Worker: tapes, column width (`WIDTHS`, `widthFor`), history fill (`tapeOf`, `remote`, `ownMarket`), layer compositing (`Chart.paint`), passing the view to Rust (`Layer.prepare`, `chart_view`) | `web/src/engine/heat-worker.ts` |
| Drawing the picture onto the chart: the area filter when rows shrink (`drawPriceRows`) and the log-strip seam handling (`drawHeatStrips`) | `web/src/engine/heat-rows.ts`, tests in `web/src/engine/heat-rows.test.ts` |
| Rust: tape, `levels` (quantile floor by sensitivity), `shade`, `Chart` (`group` = SD rows a cell, `cells_of`, `cell_at`, `paint_column`, `relevel`, `begin_build`, `heat_ops`, `cell_ops`, `profile_ops`, `hover`), FFI `chart_view` and `chart_set` | `crates/heatmap-wasm/src/lib.rs` (tests at the bottom) |
| Venue selection for Aggregate (`listed`, `chosen`, `markets`), the layers sent to the worker, the settings UI and tips | `web/src/components/Heatmap.tsx` |
| Server fold for `every` (last sample of the wider column) | `crates/codec/src/heat.rs` `fold`, `bins/server/src/heatmap.rs` (`every` must be a multiple of 3 s; `every % 60 s == 0` reads minute blocks) |

### Guarantees that already exist and must hold

- **Device pixels:** the chart canvas is drawn 1:1 on device pixels (`dpr` in `Chart.paint`). Picture copies use `imageSmoothingEnabled = false`.
- **Shrink filter:** when a picture row maps to less than one device px, `drawHeatStrips` switches to the filtered path. `drawPriceRows` then draws each source row onto the device rows it covers, weighted by its area, into a shared buffer with `lighter`. A thin row keeps its total weight and does not spread across time. Tests: `vertical area filtering preserves an isolated thin row…`.
- **Log seam fix:** on a log axis, Rust emits strips of `LOG_STRIP` (16) rows. Adjacent strips share a partial device pixel exactly once, in both axis directions. Test: `adjacent mixed log strips cover shared device pixels once in both directions`.
- **Prices exact:** rows are global `floor(price / step)` rows. The picture's `g_top` anchors them, so levels stay on their prices when panning. Hover, cell values and the book profile use the same cells as the picture.

None of the four items may change `heat-rows.ts` semantics. Row folding happens in Rust before the picture is coloured, so the filter and the seam code see an ordinary picture: folded cells are just runs of equal-coloured picture rows.

## Item 1: colour scale (commit "Make the heatmap's default colours as contrasty as TradeMania's")

**`web/src/lib/heatmap.ts`**
- Add `abyss: { name: 'Abyss', stops: [0x0a1030, 0x122a6e, 0x1d5fc4, 0x22a8ec, 0x7fe3ff, 0xffffff] }` as the first entry of `COLORMAPS`. These are the stops of the mockup Thorben chose. Keep the other maps.
- `HEAT_DEFAULTS`: `colormap: 'abyss'`, `sources.spot.colormap: 'abyss'`, `sources.perp.colormap: 'abyss'`. Make `colormap()` fall back to `'abyss'` instead of `'ember'`.
- `ramp()` alpha on dark charts: change `0.45 + 0.55 * t` to `0.85 + 0.15 * t`. The heat canvas lies under the chart, so candles still draw on top. The light-chart formula stays.
- **Migration:** add a settings field `look: number`, default `2`, written by `writeHeat` like the other fields. In `readHeat`, when the raw string has no `look=2`, map each colormap equal to an old default to `'abyss'`: `spot.colormap=fire`, `perp.colormap=ice`, combined `colormap=ember`. Leave any other explicit map as it is. Then set `look = 2`. A configuration that does not exist (`raw === undefined`) gets the defaults.

**`crates/heatmap-wasm/src/lib.rs` `levels`**
- Change the floor quantiles `[0.55, 0.75, 0.9]` (high, med, low) to `[0.15, 0.30, 0.55]`. Keep `hi = at(0.995).max(lo * 1.5)`.
- Update the doc comment.
- Update the `shades_and_levels` test.

**`web/src/engine/heat-worker.ts` `Chart.paint`** (split mode with two layers)
- Draw the back layer with `source-over` at `s.opacity`. Draw every further layer with `ctx.globalCompositeOperation = 'screen'` at `s.opacity`, instead of the lead layer at `0.75` opacity over the other. Reset to `source-over` afterwards.
- Keep the draw order: the chart's own market is drawn last.
- Screen mixing must also hold on the filtered path. There, `drawHeatStrips` composites its buffer with one `ctx.drawImage`, so setting the operation on `ctx` around `layer.paint` is enough. `drawHeatStrips` must not reset `ctx.globalCompositeOperation`. Its own `lighter` is on the separate `layer` context.
- On a light chart (`isLight`), `screen` would wash out. Keep `source-over` with the old 0.75 opacity there.

**`web/src/components/Heatmap.tsx`:** the colormap picker lists `COLORMAPS`, so Abyss appears automatically. Check that the legend gradient (`gradient()`) and the profile bars use the new map. They should, through `colors()`.

**Tests (`heatmap.test.ts`)**
- Abyss runs dark to white. Its floor alpha is at least 0.85 on dark charts. The luma of stop 0 is below 25 and the luma of colour 255 is above 240.
- Adapt `a colormap runs dark and faint to bright and solid`.
- Migration: `readHeat('mode=split;spot.colormap=fire;perp.colormap=ice;colormap=ember')` gives Abyss for all three. `readHeat('mode=split;spot.colormap=gold')` keeps `gold`. A string that already contains `look=2;spot.colormap=fire` keeps `fire`. The round trip `readHeat(writeHeat(s))` still holds.
- Rust: `levels` with sensitivity 1 puts `lo` at the 30 % quantile.

## Item 2: zoom-adaptive row folding (commit "Fold heatmap rows to at least two device pixels when zoomed out")

**Idea:** Rust already sums `group` rows into one cell for SD (`group` = 4). Add a second, zoom-driven factor `fold` and draw with `rows = max(group, fold)`. Both are powers of two, so the cells nest: a fold of 8 contains whole SD cells. A cell starts on global row `g.div_euclid(rows) * rows`, so its borders sit on fixed prices, for example every 40 USD, and do not move when panning.

**Value:** the cell sums its rows' depth, as SD does and as TradeMania's price step does. The intensity range is worked out again from the folded cells, so the colours rescale. If the visual check shows walls getting lost in wide cells, ask Thorben about using the maximum row instead. The report suggested max, but sum was chosen to match SD and the cell values.

**`crates/heatmap-wasm/src/lib.rs`**
- `Chart`: add `fold: i64` (default 1) and `fn rows(&self) -> i64 { self.group.max(self.fold) }`. Replace every use of `self.group` that defines a cell with `self.rows()`: `value`, `cells_of`, `cell_at`, `paint_column`, `cell_ops` (`ch`, `g_lo/g_hi`, `y0`), `profile_ops`, `hover` (`rows`). Keep `chart_set`'s `group` meaning unchanged.
- FFI: `chart_view(…, extend, dpr)` gets a trailing `dpr` argument. Update the header table in the module doc. `View::new` stores nothing new. `Chart::set_view(view, dpr)` works out the fold:
  - `row_px` is the device height of one tape row at the view's middle price: `|v.y(p) - v.y(p + step)| * dpr`. `v.y` is already in CSS px (the engine passes the prices at CSS y 0, 500 and 1000, and `heat_ops` hands `v.y` to the TS side, which multiplies by `dpr`). Use `tape.step`. For `p`, take the price at the middle of the pane, `v.price(v.foot / 2)`, which also covers a log scale.
  - Find the smallest power of two `f` in `1..=64` with `f * row_px >= MIN_CELL_PX` (`const MIN_CELL_PX: f64 = 2.0`).
  - Hysteresis: keep the current fold while `cur * row_px` lies in `[MIN_CELL_PX * 0.8, MIN_CELL_PX * 2.5)`. Only change it outside that band.
  - When `rows()` changes, set `self.built = false`. The next `sync` then calls `begin_build`, which colours the picture again and re-levels.
- `begin_build` and `relevel` already work on `self.cells`, so the levels follow the fold.
- Cost: a full rebuild is `COLUMNS x HEIGHT` pixel writes (about 7.4 M). It happens only when a fold step is crossed. Measure the frame in which it happens and report it. If it is above about 50 ms, spread the rebuild over frames: `sync` already works in `STRIP` runs, and `prepare` can stop after a time budget and request another frame.

**`web/src/engine/heat-worker.ts`:** in `Layer.prepare`, pass `dpr` to `chart_view` (from `this.options.dpr` through `Chart.paint`). The `Heat` interface gets the new argument.

**`web/src/components/Heatmap.tsx`:** `rowSize()` (the lens' price step label) uses `priceStep * (sd ? 4 : 1)`. It has to show the effective cell size. Take it from Rust: add the effective `rows` as a 7th value of `chart_levels`' output and as `HeatLevels.rows`, and show `priceStep * rows`. The lens' 3x3 or 5x5 cells come from `hover`, which uses `rows()`.

**Tests (Rust)**
- The fold choice for a linear view: at 0.9 device px per row, fold 4 (3.6 px). At 3.5 px, fold 1. Hysteresis: at 1.7 px with fold 1 it stays 1, at 1.5 it goes to 2. At 4.9 px with fold 2 it stays 2, at 5.1 it goes to 1.
- With fold 4 and SD group 4, `rows()` is 4. With fold 8 and group 4, it is 8. Cells start on multiples of `rows()`.
- A one-row wall at fold 4 lies in the cell that contains its price, with the summed depth. `cell_ops` and `hover` report the folded cell's price and size.
- On a log view the fold uses the price at the middle of the pane.
- Existing tests stay green: `sd_sums_rows_into_cells`, `a_thin_wall_is_one_five_dollar_row_or_one_twenty_dollar_cell`, `an_inverted_view_draws_the_same_cells_and_book_mirrored`, `dense_cell_values_extend_to_the_right_edge`.
- `web/src/engine/heat-rows.test.ts` stays green unchanged. This is the proof that the shrink filter and the log seam fix are untouched.

## Item 3: one column per candle (commit "Draw one heatmap column per candle")

**`web/src/engine/heat-worker.ts`:** replace `widthFor(barMs)` with the largest `w` in `WIDTHS` (`3 s, 15 s, 1 m, 5 m, 15 m, 1 h`) for which `barMs % w === 0`, falling back to `SAMPLE_MS`. Examples: 1m gives 60 s, 5m gives 300 s, 3m gives 60 s, 10m gives 300 s, 30m gives 900 s, 4h gives 3600 s (4 columns a candle), and 1s or 2s bars give 3 s. Move it as a pure function `columnWidth(barMs)` into `web/src/lib/heatmap.ts`, export `WIDTHS` there, and test it in `heatmap.test.ts`.

The tape already folds by "latest sample wins": `tape_put` writes each sample into every width's tape, and a wider column is overwritten until it closes. The server's `every` replies fold the same way (`heat::fold`). Columns stay aligned to candles because `k = floor(time / ms)` and candles start on multiples of their length. Check that against the chart's session or timezone handling for 1h bars. If the engine's hourly candles can be offset (they should not be for crypto), say so in the report.

The 3 s tape (`tapeOf(m.market, SAMPLE_MS)`) is still made in `Layer.set`. It is the recorder for this browser's kept hours. Do not remove it.

Check:
- `MAX_COLUMNS` in the server request (`/api/heatmap` refuses `to - from` over `MAX_COLUMNS * every`): `COLUMNS * ms` at 3600 s is 150 days. The server keeps minute blocks only as long as it does, so a shorter reply is expected.
- `hover`'s `group` (10 px minimum) still works with wide columns.
- `cell_ops`' `MAX_CELL_SPAN`.

**Tests:** `columnWidth` as in the examples. One Rust test: a tape with `ms` 60 000 that gets 20 samples inside one minute holds one column, with the last sample's sizes. An existing test may already cover this. If so, name it in the report.

## Item 4: aggregation (commit "Keep aggregated heatmap tapes to one source set")

**Default `auto` (`web/src/components/Heatmap.tsx` `chosen`):** in split mode, `auto` selects only the chart's own venue and its twin of the other kind on the same exchange (`binance-perp` and `binance-spot`, `bybit-perp` and `bybit-spot`, and so on), where `listed()` has it. Extract this as a pure `autoVenues(own: Venue, listed: readonly { venue: Venue }[]): Set<Venue>` in `web/src/lib/heatmap.ts` and test it. Combined mode keeps `auto` = own only, as today. The stored value stays `'auto'`, so saved charts get the new meaning without migration. Update the comment on `HeatSettings.exchanges` and any UI tip text that says "all compatible venues".

In split mode, each layer then holds one market: the perp layer `binance-perp:BTCUSDT`, the spot layer `binance-spot:BTCUSDT`. Both are recorded by the server, so they get full history and no `+` tape.

**No own-market fill for aggregated tapes (`web/src/engine/heat-worker.ts` `tapeOf`):** when `market !== own` (the key contains `+`):
- Do not call `remote()`. The server holds only the own market.
- Load only `loadHours(market, …)`, not `own`'s hours.
- The price step stays as today, `heatArchive(own, serverSteps)?.target`, so the rows match the sampler's grid. Only the data fill is dropped.
- Keep `history.set(...)` consistent: `reload` must not fetch for aggregated tapes. Make `remote` a no-op for them. This keeps the step re-alignment loop (`for (const [other, job] of history)`) working.
- The live `col` handling is unchanged.

**Tests:**
- `autoVenues`: BTC perp on Binance with 38 listed venues gives `{binance-perp, binance-spot}`. A venue without a twin gives itself only.
- The worker branch is hard to unit test. Extract a pure helper `fillSources(market): { server: boolean; stored: string[] }` (own: `{ server: true, stored: [own] }`; aggregated: `{ server: false, stored: [market] }`), use it in `tapeOf`, and test it.

## Interplay summary

- **Folding rows (item 2) and SD:** `rows = max(group, fold)`. SD is the minimum, fold grows it when zoomed out.
- **Folding rows and the shrink filter:** the picture still has one pixel per 5 USD row. Folded cells are runs of equal colour, and the filter averages identical rows into the same colour. Only a cell border pixel blends two cells, which is the intended anti-aliasing. Because each cell is at least 2 device px, nothing collapses into hairlines.
- **Folding rows and the log axis:** strips of 16 picture rows stay. A fold of 32 or 64 spans strips, which is fine because the seam code works on picture rows, not cells. Test both axis directions in the visual check.
- **Columns per candle (item 3) and the shrink filter:** time columns are always nearest neighbour (`drawPriceRows` draws `dw` whole). With one column per candle a column is as wide as a candle, so there is no horizontal aliasing.
- **Colour (item 1) and folding:** both relevel from the cells. Check the luma targets after item 2, not only after item 1.
- **Aggregation (item 4) and colour:** the luma targets apply to the default (Binance pair). An aggregated tape has larger sizes, but its auto range adapts.

## Size budgets and performance

Before the first change, run `npm run build && npm run size` in `web/` (or the repo's documented command) and note the figures. Run it again after each item.

| Budget | Limit (`web/package.json`) | Rule |
|---|---|---|
| heatmap worker js | 4.9 kB | Must stay within. If item 4's helpers push it over, keep them in `lib/heatmap.ts`, which is bundled where the limit allows. Do not raise a limit without Thorben's OK. |
| heatmap wasm | 27 kB gzip | Folding adds little. Do not use `std` sort or float formatting. Follow the module's "imports nothing" rule. |
| app js | 80.8 kB | `autoVenues`, `columnWidth` and the migration are small. |

Memory does not change: the picture stays `COLUMNS x HEIGHT`. Measure:
- the frame time while panning at a span of about 7,500 USD before and after the change;
- the rebuild frame when the fold changes.

Report both numbers.

## Test commands

Run them, and report the exact commands and results:
- `cargo test -p tradoor-heatmap-wasm`
- `cargo test -p tradoor-codec`
- `cargo test --workspace`. Name the tests skipped because they need a database.
- `cd web && npm test` (this runs `deno test`), `npm run check` (`tsc --noEmit`), and `npm run build && npm run size`.
- Rebuild the wasm before the web build with `scripts/build-wasm.sh` (it builds `tradoor-heatmap-wasm` for `wasm32-unknown-unknown` and copies it to `web/src/wasm/heatmap/heatmap.wasm`).

## Visual acceptance (local preview only)

Start a local preview from this worktree on a free port. See `README.md` for the dev setup, and ask Thorben if it needs the server and Postgres. Use the Orca browser. Use BTCUSDT Binance perp, the dark theme, DPR 2 and default heatmap settings: a fresh chart, or one with old defaults to check the migration.

Measure as in the report: composite the chart canvases at device resolution, then take a vertical run-length profile and a luma profile over the heatmap area. Save x4 crops next to the full screenshots in `.claude/sdd/heatmap-look/` in this worktree, which is excluded from git (`.git/info/exclude`). Name the files like the reference shots so they can be paired:

| Check | 1m | 5m |
|---|---|---|
| Spans 9,000, 5,500, 2,000, 500 and 190 USD: median cell height ≥ 2 device px, 5 USD rows visible at 500 and 190 | yes | yes |
| Luma at about 500 USD: median 8–25, p90 ≥ 55, max ≥ 240. At about 7,500 USD: p90 ≥ 30 | yes | yes |
| One column per candle, walls are horizontal bars (compare `tm-z3-crop-x4.png`) | yes | yes |
| A wall at a round price stays on its price at every span. Zooming slowly across a fold step does not oscillate. Panning keeps cell borders fixed | yes | once |
| Log axis, both directions: no seams, walls on their prices | once | — |
| Split mode: one Abyss map, no red-over-teal tint (compare `tradoor-1m-z3-550usd.png`) | yes | — |
| Aggregate default shows Binance perp and spot. Reload or hide the tab for 2 min: no jump in the columns. With 3 extra venues chosen: a gap after reload, not Binance blocks (compare `tradoor-1m-30min-anomaly.png`) | yes | — |
| Migration: a chart saved with fire/ice now shows Abyss. One saved with gold keeps gold | once | — |

The reference screenshots are in `/Users/thorben.dreier/dev/projects/tradoor/.claude/sdd/tradermania-compare/`: `tm-1m-z1-9200usd.png`, `tm-1m-z1-5500usd.png`, `tm-1m-z3-480usd.png`, `tm-1m-auto-470usd.png`, `tm-1m-z4-190usd.png`, and the crops `tm-z1-crop-x4.png` and `tm-z3-crop-x4.png`.

5m needs 3–6 h of history in the preview. If it is not there, report 5m as open. The final comparison against TradeMania is Thorben's, so list it as open acceptance.

## Report (worker_done)

Report:
- the commit hashes per item;
- the size-limit figures before and after;
- the frame times;
- the tests run, with their results;
- which screenshots and spans were checked, and that they were checked in the local preview;
- the luma and run-length figures next to the targets;
- any deviation from this plan, with a reason;
- the open acceptance for Thorben (the TradeMania comparison at 1m and 5m).
