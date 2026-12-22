# Feinere Preislevels in der Orderbuch-Heatmap

## Beobachtung

Die Heatmap zeigt selbst im HD-Modus breite horizontale Preisbänder. Bei vergleichbarer Kerzenansicht wirken die Levels in TradeMania.io für Thorben deutlich filigraner.

## Anforderung

Die Tradoor-Heatmap soll im HD-Modus schmale, klar getrennte Preislevels anzeigen. Die vertikale Höhe der Bänder soll bei vergleichbarer Preisskalierung und Kerzengröße näher an der TradeMania-Referenz liegen. Nahe beieinanderliegende Levels sollen einzeln erkennbar bleiben, soweit die Orderbuchdaten sie getrennt erfassen.

## Abnahme

- Tradoor HD und SD auf demselben Chart bei gleichem Zeitintervall, sichtbarem Preisbereich und gleicher Chartgröße vergleichen. HD soll feine Levels sichtbar machen, die in SD zu breiteren Preisbändern zusammenfallen können.
- Tradoor HD mit TradeMania.io für denselben Markt und möglichst vergleichbare Orderbuchquellen vergleichen. Bei abweichenden Quellen dient der Vergleich der Darstellung. Die vertikale Bandhöhe und die Trennbarkeit benachbarter Levels sind die Vergleichsmerkmale.
- Den Vergleich in der normalen Chartansicht und bei verändertem Zoom wiederholen. Die Preislevels sollen auf ihren Preisen bleiben und fein gezeichnet werden, soweit Preisskala und Datenauflösung eine Trennung erlauben.

## Offene technische Frage

Vor der Umsetzung prüfen, wie viel der Bandhöhe aus der Preisaggregation der erfassten Daten und wie viel aus der Darstellung im Chart entsteht. Eine feste Zielhöhe oder ein konkretes Preisraster ergibt sich aus dem Vergleich.

### Befund (2026-12-20)

Die Bandhöhe kommt vollständig aus der Preisaggregation der Aufnahme, nicht aus dem Rendering.

- Rendering: `heat-worker.ts` zeichnet mit `imageSmoothingEnabled = false`, `heat_ops` skaliert die Zeilen exakt auf die Preisachse, es gibt keine Mindesthöhe und keine Glättung. Eine Zeile ist so hoch wie ihr Preisschritt auf der Skala.
- Aufnahme: eine HD-Zeile ist ein fester `step` (Server `MARKETS`, Seite `heatStep` ≈ 0,04 % des Preises). BTC 25 USD (Orderbuch-Tick 0,10, also 250 Ticks je Zeile), ETH 1, SOL 0,05. SD fasst vier Zeilen zusammen (BTC 100 USD).
- Pixelhöhe bei 700 px Charthöhe: sichtbare Spanne 4000 / 2000 / 1000 / 500 USD ergibt HD 4,4 / 8,8 / 17,5 / 35 px und SD 17,5 / 35 / 70 / 140 px.

Entscheidung (Thorben): HD-Raster 5x feiner, BTC 5 USD (ETH 0,2, SOL 0,01) bei `ROWS` 1024, damit die Reichweite bleibt (BTC ±2560 USD). Das ergibt 0,9 / 1,75 / 3,5 / 7 px. BTC-Spot bekommt dieselben Zeilen (Entscheidung Thorben, 2026-12-21): HD 5 USD und die serverseitig aufgezeichnete Wide-Spur 20 USD statt 25/100, also dieselbe Reichweite wie das Perpetual (±2560 bzw. ±10.240 USD). Die alte Spot-Historie (25/100 USD, 256 Zeilen) wird wie bei den Perpetuals auf das neue Raster umgerechnet. Umsetzung und Migration der alten 25-USD-Historie: `.claude/docs/plans/2026-12-20-heatmap-detail.md`.
