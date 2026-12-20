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
