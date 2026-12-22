# Heatmap-Eindruck wie TradeMania: Farbe, Zeilen, Spalten, Aggregation

Folgt auf `.claude/docs/specs/2026-12-20-heatmap-detail-design.md` (5-USD-Zeilen, PR #20). Umsetzung: `.claude/docs/plans/2026-12-22-heatmap-look.md`.

## Beobachtung (Vergleich 2026-12-22)

Vergleich Tradoor HD (PR-#20-Vorschau) mit TradeMania, BTCUSDT Binance, 1m, DPR 2. Bericht und Screenshots: `.claude/sdd/tradermania-compare/` im Haupt-Checkout (`report.md`, `tm-*.png`, `tradoor-*.png`, Ausschnitte `*-crop-x4.png`).

Tradoor HD ist jetzt geometrisch feiner als TradeMania: 5 USD je Zeile, TradeMania zeigt 10 USD und zoomabhängig 20 bis 50 USD. Die Wände liegen bei beiden auf denselben Preisen. Den TradeMania-Eindruck erreicht Tradoor trotzdem nicht. Vier Ursachen:

| # | Ursache | Messung |
|---|---|---|
| 1 | Farbskala gedämpft, im Split-Modus liegt Spot-Rot über Perp-Teal | Luma (Median/p90/Max): Tradoor 15/23/205 weit, 21/31–57/185 normal. TradeMania 12/30/158–224 weit, 13/62–73/254 bei 5.500 USD. Bei Tradoor bleiben drei Viertel der Zellen unsichtbar, die Untergrenze ist das 75-%-Quantil. Die schwache Seite der Skala ist zu 45 % deckend. |
| 2 | Zeilen beim Herauszoomen unter einem Pixel | Bei 7.600 USD Spanne ist eine 5-USD-Zeile etwa 0,9 Gerätepixel hoch. Es entstehen Haarlinien und Rauschen (`tradoor-z1-crop-x4.png`). TradeMania wählt die Preisstufe nach dem Zoom ("Preisstufe: Automatisch"). Seine Zeilen bleiben 2–4 CSS-px hoch, bei DPR 2 sind das 4–8 Gerätepixel (`tm-z1-crop-x4.png`). |
| 3 | Eine Spalte alle 3 s | Am 1m-Chart erzeugen 20 Spalten je Kerze senkrechte Sprenkel und Flimmern. TradeMania zeichnet eine Zelle je Kerze. Eine Wand ist dort ein sauberer waagerechter Balken (`tm-z3-crop-x4.png` gegen `tradoor-z3-crop-x4.png`). |
| 4 | Aggregation bricht zwischen Spalten (seit main, nicht durch PR #20) | `exchanges: 'auto'` summiert live alle 38 kompatiblen Börsen. Wo der Browser keine eigenen Spalten hat, füllt die Server-Historie (nur Binance) die aggregierte Spur. Nachbarspalten unterscheiden sich um das 20- bis 40-Fache, etwa 240 K gegen 24 M USD in derselben 5-USD-Zeile. Es entstehen weiße Blöcke neben fast schwarzen Strecken (`tradoor-1m-30min-anomaly.png`). Nur mit Binance ist das Bild stimmig (`tradoor-1m-z3-binance-only.png`). |

## Entscheidungen (Thorben, 2026-12-22)

- Alle vier Ursachen werden behoben.
- **Farbskala:** „Abyss“ wird Standard: Navy, Blau, Cyan, Weiß. Der Boden ist deckend und fast schwarz, die Spitzen sind weiß. Die Sichtbarkeitsschwelle sinkt (Stufe „Med“ etwa auf das 30-%-Quantil statt 75 %). Im Split-Modus nutzen Spot und Perp dieselbe Skala. Die Ebenen werden additiv gemischt (Screen) statt Rot über Teal gelegt. Grundlage war ein Mockup mit vier Kandidaten: heutiges Ice, Abyss, Inferno, Viridis-artig.
- **Aggregation:** Beides. `auto` bedeutet künftig: eigene Börse plus ihr Spot-/Perp-Zwilling, bei BTC also Binance Spot und Perp. Das deckt die Server-Historie. Wer manuell weitere Börsen wählt, bekommt eine aggregierte Spur ohne Binance-Historie als Füllung. Dort steht dann eine Lücke statt eines Sprungs.
- **Spalten:** eine je Kerze, wie bei TradeMania. Der Wert einer Spalte ist das Buch am Ende der Kerze. Die laufende Kerze zeigt das Buch, wie es jetzt steht.
- **Ablage:** eigener Folge-Branch `ThorbenD/heatmap-look` auf PR #20 (`ThorbenD/fork-sync-v015`) mit eigenem PR danach. PR #20 bleibt unverändert.

## Anforderungen

1. **Kontrast:** Bei Standardeinstellungen und dunklem Thema erreicht die Heatmap die Helligkeitsverteilung von TradeMania: dunkler, deckender Boden, helle Mitte, weiße Wände. Dünne Levels bleiben sichtbar und verschwinden auch bei weitem Zoom nicht im Hintergrund. Kerzen bleiben das Hellste bzw. Lesbarste auf dem Chart. Das helle Thema bleibt benutzbar.
2. **Zeilen:** Fällt eine 5-USD-Zeile unter etwa 2 Gerätepixel, fasst die Darstellung benachbarte Zeilen zu Zellen zusammen. Die Zellgrößen sind 10, 20, 40 … USD, die Tiefe wird summiert wie bei SD. Jede Zelle ist mindestens etwa 2 Gerätepixel hoch. Beim Hineinzoomen bleibt die volle 5-USD-Auflösung. Die Zellgrenzen liegen auf festen Preisen und wandern beim Verschieben nicht. Wechselt die Stufe, flackert es beim Zoomen nicht hin und her. SD bleibt als Mindestgröße von 4 Zeilen erhalten.
3. **Spalten:** Eine Heatmap-Spalte entspricht einer Kerze, sofern die Kerze ein Vielfaches einer verfügbaren Spaltenbreite ist (3 s, 15 s, 1 m, 5 m, 15 m, 1 h). Bei größeren Kerzen wird die größte passende Breite genommen. Am 1m-Chart erscheinen Wände als ruhige waagerechte Balken, ohne Sprenkel aus 3-s-Spalten.
4. **Aggregation:** Benachbarte Spalten einer Spur stammen immer aus derselben Quellmenge. Kein Spaltenpaar springt allein deshalb um Größenordnungen, weil einmal 38 Börsen und einmal nur Binance summiert wurden.
5. **Bestehendes bleibt:** Preise und Wände bleiben exakt auf der Preisachse. Das gilt auch für die log-Achse und die Naht zwischen log-Streifen. Das Zeichnen 1:1 auf Gerätepixel, der Flächenfilter beim Verkleinern, Hover-Lupe, Zellwerte und Orderbuch-Profil bleiben korrekt. Zellwerte und Lupe zeigen die gefaltete Zelle, die man sieht.
6. **Bestehende Charts:** Gespeicherte Heatmap-Einstellungen mit den alten Standardfarben (Spot „Fire“, Perp „Ice“, kombiniert „Ember“) wechseln einmalig auf Abyss. Eine bewusst gewählte andere Farbskala bleibt erhalten.

## Abnahme

Lokale Vorschau, nie der Pi. BTCUSDT Binance Perp, Standardeinstellungen, dunkles Thema, DPR 2. Die Vergleichsbilder liegen in `.claude/sdd/tradermania-compare/`.

- **Farbe:** Luma über die Heatmap-Fläche messen wie im Bericht (Canvas-Komposit in Geräteauflösung, Luma-Profil). Bei normalem Zoom (etwa 500 USD): Median 8–25, p90 ≥ 55, Max ≥ 240. Bei weitem Zoom (etwa 7.500 USD): p90 ≥ 30. Neben `tm-1m-z3-480usd.png` und `tm-1m-z1-9200usd.png` liest sich das Bild ähnlich: ein Blau-Cyan-Verlauf mit weißen Wänden, kein Rot-Teal-Mischton.
- **Zeilen:** Bei den Spannen 9.000, 5.500, 2.000, 500 und 190 USD ist die Lauflängen-Median-Höhe einer Zelle ≥ 2 Gerätepixel. Bei 500 und 190 USD bleiben 5-USD-Zeilen sichtbar. Eine benannte Wand, etwa ein runder Preis, liegt bei jeder Spanne auf ihrem Preis. Beim langsamen Zoomen über eine Stufengrenze gibt es kein Hin-und-her-Springen. Beim Verschieben bleiben die Zellgrenzen fest. Den Test auch mit log-Achse wiederholen.
- **Spalten:** Am 1m- und 5m-Chart hat jede Kerze genau eine Heatmap-Spalte. Wände sind waagerechte Balken ohne senkrechte Sprenkel, vergleichbar mit `tm-z3-crop-x4.png`. Die laufende Kerze zeigt das aktuelle Buch.
- **Aggregation:** Standard zeigt bei BTC Perp die Ebenen Binance Perp und Binance Spot, mit Historie vom Server und ohne Sprünge nach Reload oder verstecktem Tab. Mit manuell gewählten weiteren Börsen zeigt die aggregierte Spur nach Reload eine Lücke statt Binance-Blöcken. Es gibt kein Bild wie `tradoor-1m-30min-anomaly.png`.
- **TradeMania-Vergleich (Thorben):** derselbe Markt bei 1m und 5m, Spannen weit, normal und tief. Thorben beurteilt, ob der Eindruck jetzt dem von TradeMania entspricht. Für 5m braucht es 3–6 h Vorschau-Historie.
- Größenbudgets (`web/package.json` `size-limit`) bleiben eingehalten. Die Bildrate beim Verschieben ist bei weitem Zoom nicht schlechter als vorher.

## Nicht Teil davon

Dunkle Fugen zwischen Zeilen bei tiefem Zoom (wie TradeMania), die weite Spot-Spur (±10.240 USD) bei weitem Zoom und Spalten breiter als 1 h für 4h- und 1D-Kerzen sind mögliche Folgeschritte.
