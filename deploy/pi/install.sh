#!/bin/bash
# Einmalige Einrichtung von tradoor-update auf dem Pi:  sudo ./install.sh
set -Eeuo pipefail
cd "$(dirname "$0")"
[ "$(id -u)" -eq 0 ] || { echo "bitte mit sudo ausführen"; exit 1; }
[ "$(uname -m)" = aarch64 ] || { echo "erwartet aarch64"; exit 1; }

BUILD_USER=tradoor-build
BUILD_HOME=/var/lib/tradoor-build

echo "== Pakete"
apt-get update -q
apt-get install -y -q --no-install-recommends curl ca-certificates jq

echo "== Benutzer $BUILD_USER (holt und entpackt Releases in einer Sandbox)"
if ! id "$BUILD_USER" >/dev/null 2>&1; then
  useradd --system --user-group --home-dir "$BUILD_HOME" --create-home --shell /usr/sbin/nologin "$BUILD_USER"
fi
chmod 750 "$BUILD_HOME"

echo "== Skript, Konfiguration, Units"
install -m 0755 tradoor-update /usr/local/sbin/tradoor-update
if [ ! -e /etc/tradoor-update.conf ]; then
  install -m 0600 tradoor-update.conf /etc/tradoor-update.conf
else
  echo "   /etc/tradoor-update.conf existiert – nicht überschrieben. Prüfen: REPO= (Standard ThorbenD/tradoor) und MODE= (stage holt nur, auto installiert)."
  if grep -E '^REPO=' /etc/tradoor-update.conf | grep -vq 'ThorbenD/tradoor'; then
    echo "   ACHTUNG: in der Conf steht ein anderes REPO= als ThorbenD/tradoor."
  fi
fi
install -m 0644 tradoor-update.service tradoor-update.timer /etc/systemd/system/
install -d -m 0700 /var/lib/tradoor-update
install -d -m 0755 /var/www/tradoor/releases
systemctl daemon-reload

cat <<'EOF'

Fertig. Nächste Schritte:
  1. Telegram-Daten eintragen:          sudo nano /etc/tradoor-update.conf
  2. Laufende Installation übernehmen:  sudo tradoor-update adopt <commit-sha-des-laufenden-builds>
  3. Trockenlauf:                       sudo tradoor-update check
  4. Einen Release holen, ohne ihn zu installieren:  sudo tradoor-update build <vX.Y.Z>
  5. Timer scharf schalten:             sudo systemctl enable --now tradoor-update.timer
     (MODE=stage holt nur und meldet; MODE=auto in /etc/tradoor-update.conf installiert auch)
Logs:  journalctl -u tradoor-update -f
EOF
