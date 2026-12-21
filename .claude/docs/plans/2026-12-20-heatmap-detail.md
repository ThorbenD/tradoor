# Plan: finer price levels in the heatmap (HD)

Spec: `.claude/docs/specs/2026-12-20-heatmap-detail-design.md` (authoritative for the requirement and acceptance).
Decision (Thorben, 2026-12-20): HD rows 5x finer, BTC 5 USD, with `ROWS` 256 -> 1024 so the reach stays the same.
This plan is self-contained: implement it without further context. Do not push or deploy; production is the Pi with its own updater.
Do not touch the foreign uncommitted changes in `crates/render/src/chart.rs`, `crates/render/src/footprint.rs`, `Heatmap-updaten/`, `ops/`, `scripts/*.frost`.

## Finding (why)

The chart draws exactly: `web/src/engine/heat-worker.ts` uses `imageSmoothingEnabled = false`, rows are scaled to the price axis (`heat_ops` in `crates/heatmap-wasm/src/lib.rs`), and there is no minimum row height. All band height comes from the captured grid: one HD row is one `step` (BTC 25 USD, the book tick is 0.10, so 250 ticks per row; SD sums 4 rows = 100 USD).

| Visible range on a 700 px chart | HD 25 USD | SD 100 USD | new HD 5 USD | new SD 20 USD |
|---|---|---|---|---|
| 4000 USD | 4.4 px | 17.5 px | 0.9 px | 3.5 px |
| 2000 USD | 8.8 px | 35 px | 1.75 px | 7 px |
| 1000 USD | 17.5 px | 70 px | 3.5 px | 14 px |
| 500 USD | 35 px | 140 px | 7 px | 28 px |

## Target grid

| Market | now (HD row) | new | ROWS 1024 reach |
|---|---|---|---|
| binance-perp:BTCUSDT | 25 | 5 | +-2560 (~2.8 % at 90k) |
| binance-perp:ETHUSDT | 1 | 0.2 | +-102 (~3.4 % at 3000) |
| binance-perp:SOLUSDT | 0.05 | 0.01 | +-5.1 (~3.9 % at 130) |
| binance-spot:BTCUSDT | 25 | 5 | +-2560, as the perpetual |
| wide/binance-spot:BTCUSDT | 100 | 20 | +-10240, as the perpetual's wide view |

BTC spot (decision Thorben, 2026-12-21) gets the perpetual's rows. Its wide grid is recorded by the server and stays four standard rows a row. Legacy spot blocks and files (25/100 USD, 256 rows) are regridded with the same `heat::regrid` as the perpetuals; the server keeps spot levels out to `REACH * 4`, which covers the wide reach while BTC is above about 43k USD.

SD stays "4 rows a cell" (`group`), so it becomes 20 USD for BTC. `REACH` (0.06) in the server stays above the new reach.
Cost: browser tape `COLUMNS * ROWS * 4 B` goes 3.7 MB -> 14.7 MB per tape; the chart picture (`HEIGHT = ROWS * 2`) goes 512 -> 2048 rows, `COLUMNS * HEIGHT * 4 B` = 7.4 MB -> 29.5 MB; the strip scratch `STRIP * HEIGHT * 4 B` = 2 MB. Server rows per column x4: measure bytes per column (was ~110 B, 64 deflated) and the size of `heatmap_block` before and after, and report it.

## Changes

1. **Constants, all in sync** (`ROWS`, `MID = ROWS / 2`, `HEIGHT = ROWS * 2`):
   - `crates/codec/src/heat.rs` (`ROWS`, doc comments incl. "Measured on..." line)
   - `crates/heatmap-wasm/src/lib.rs` (`ROWS`, `HEIGHT`, `OUT` check, header doc)
   - `web/src/lib/heatmap.ts` (`ROWS`), `web/src/engine/heat-worker.ts` (`HEIGHT`)
   - Check that `OUT = 6 * 1500` still fits `cell_ops` (it only emits where a row is at least `min_h` tall, so it should) and that `hover` still works.
2. **Server grid**: `bins/server/src/heatmap.rs` `MARKETS` steps (table above) and the doc comment; `bins/server/src/heatmap_history.rs` uses `m.step` and `ROWS` already, check its tests.
3. **Page fallback step** `heatStep` in `web/src/lib/heatmap.ts`: for markets the server does not record, use about 0.008 % of the price (factor `0.00008`) instead of 0.04 %, still never finer than the book tick; update `web/src/lib/heatmap.test.ts` (`heatStep(60_000)` -> 5, 3_000 -> 0.25 or the round candidate the function gives, 0.5 -> proportionally). It need not equal the server steps: the server's step wins when it records the market (`servedSteps`).
4. **Compatibility with existing 25-USD history** (the critical part): `heatmap_block` stores `step` per block and `GET /api/heatmap` returns one `x-heat-step` for the whole reply, so old and new blocks must not be mixed raw.
   - In `columns()` (`bins/server/src/heatmap.rs`) select `step` with `data`; blocks whose step differs from `m.step` are resampled to the new grid before they are merged: add `heat::regrid(column, from_step, to_step)` in `crates/codec/src/heat.rs` (only integer ratios; each old row's size is split evenly over its `ratio` new rows, so the summed depth is preserved and levels stay on their prices; `base` and the middle row's bids are mapped consistently; rows outside the 1024 window dropped). Old history then looks blocky (as before) but stays at the right prices; new data is fine.
   - Fallback if regridding turns out unsafe: only serve blocks with the current step, and say so in the report (history older than the change disappears from the chart).
   - The archive "bands" market (`heatmap_history.rs`) spreads Binance's percent-band depth evenly per dollar, so its minute history cannot become finer than its bands; it is regenerated at the new step where rewritten, old blocks go through `regrid`.
   - Browser side: IndexedDB hours (`heat-store.ts`) carry their own `step`; for markets the server does not record, hours with another step than the tape's are skipped (`tape_fine_in` already refuses a different step once the tape has one; make sure an old hour cannot set the tape step first), and `rowsOf` in `web/src/components/Heatmap.tsx` already drops a kept step outside [fresh/2, 2 fresh], so no migration is needed there. Check this with a test or by reading.
5. **Downscaling in the renderer** (only after the above works): when a row is drawn smaller than 1 px (e.g. 0.9 px at a 4000 USD range) nearest-neighbour copying drops rows and flickers. In `web/src/engine/heat-worker.ts` set `imageSmoothingEnabled = true` (quality `high`) for a copy where `abs(dh) < sh` (shrinking), keep `false` otherwise. Verify visually (zoom out) that it does not blur at 1:1 or when magnified. Skip if the zoom-out check shows no aliasing.
6. **SD tooltip/labels**: `web/src/components/Heatmap.tsx` tip text says "four rows a cell"; still correct, no change unless it mentions sizes.
7. **Docs**: update the numbers in comments (`Measured on Binance's BTC perpetual...`, `a round step near 0.04%`).

## Tests (TDD where practical)

- `crates/codec`: round trip with `ROWS` 1024, `regrid` 25 -> 5 (depth sum preserved, rows on the right prices, bids of the middle row), `fold` unchanged. Run `cargo test -p tradoor-codec`.
- `crates/heatmap-wasm`: existing tests with the new `ROWS`/`HEIGHT` (`sd_sums_rows_into_cells` expects `ROWS / 4`), add one: a thin wall of one row stays one row (5 USD) at HD and is summed into a 20 USD cell at SD. `cargo test -p tradoor-heatmap-wasm`.
- `bins/server`: `cargo test -p` for the server crate (heatmap tests incl. `a_book_lines_up_its_snapshot_and_changes_and_samples_into_rows`, `columns_fill_blocks_at_both_resolutions`), plus a test for mixed-step blocks in `columns()` if it is testable without Postgres (extract the merge).
- Web: the project's web test runner (see `web/package.json` / `deno.json`): `heatmap.test.ts` (`heatStep`), whatever type check/lint the repo uses (`deno check` / `tsc`).
- Whole workspace: `cargo test --workspace` except for what needs a database (state which ones were skipped and why). Report exact commands and results.

## Visual acceptance (per spec) — local preview only, never the Pi

Run the app locally (see `README.md`/`deploy/` for the dev setup; use the Orca browser if available) with BTCUSDT perp, then:
1. Same chart, same interval (e.g. 1m and 5m), same visible range and chart size: HD vs SD. HD must show fine levels that SD merges. Screenshot both.
2. At at least four zoom levels (visible range about 4000, 2000, 1000, 500 USD): bands narrow and separate, labelled prices (cells with figures at high zoom, `cell_ops`) still on their prices, check one wall against the DOM/price axis, and that nothing drifts when panning.
3. Check the old history (before the change) still sits on the right prices (blocky is expected) and the live column joins it without a jump.
4. Performance: memory of the heat worker and frame time while panning at 4000 USD range (picture is 4x larger); report numbers.
5. TradeMania.io: cannot be reproduced in the repo. Thorben compares himself: same market, similar candle size and price scale; compare band height (about 1-3 px is the target look at 2000 USD range, i.e. 5 USD rows) and whether adjacent levels stay separable. If still too coarse, the next step is 2 USD rows for BTC (needs ROWS 2560 or a narrower reach).

Report: commit hashes, measured bytes per column and DB size change, tests with results, which screenshots/zoom levels were checked and where (local preview vs deployed), open acceptance for Thorben (TradeMania comparison).

## Commits

Focused commits on `frost-anchor` with Thorben's configured git identity, no AI attribution, no Co-Authored-By lines. Suggested: (1) codec ROWS + regrid + tests, (2) wasm/web constants and heatStep, (3) server steps and mixed-step reads, (4) renderer downscale. Do not push.
