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
apt-get install -y -q --no-install-recommends git curl ca-certificates jq unzip perl cmake g++ make pkg-config

echo "== Build-Benutzer $BUILD_USER"
if ! id "$BUILD_USER" >/dev/null 2>&1; then
  useradd --system --user-group --home-dir "$BUILD_HOME" --create-home --shell /usr/sbin/nologin "$BUILD_USER"
fi
chmod 750 "$BUILD_HOME"

echo "== rustup für $BUILD_USER (geprüfter Download von static.rust-lang.org)"
if [ ! -x "$BUILD_HOME/.cargo/bin/rustup" ]; then
  tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
  base=https://static.rust-lang.org/rustup/dist/aarch64-unknown-linux-gnu
  curl -fsSL -o "$tmp/rustup-init" "$base/rustup-init"
  echo "$(curl -fsSL "$base/rustup-init.sha256" | awk '{print $1}')  $tmp/rustup-init" | sha256sum -c --quiet -
  install -m 0755 -o "$BUILD_USER" "$tmp/rustup-init" "$BUILD_HOME/rustup-init"
  runuser -u "$BUILD_USER" -- env -i HOME="$BUILD_HOME" PATH=/usr/bin:/bin \
    "$BUILD_HOME/rustup-init" -y -q --no-modify-path --profile minimal --default-toolchain none
  rm -f "$BUILD_HOME/rustup-init"
fi

echo "== Skript, Konfiguration, Units"
install -m 0755 tradoor-update /usr/local/sbin/tradoor-update
if [ ! -e /etc/tradoor-update.conf ]; then
  install -m 0600 tradoor-update.conf /etc/tradoor-update.conf
else
  echo "   /etc/tradoor-update.conf existiert – nicht überschrieben"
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
  4. Erst-Build (füllt Caches, ~1 h):   sudo tradoor-update build v0.11.0
  5. Timer scharf schalten:             sudo systemctl enable --now tradoor-update.timer
Logs:  journalctl -u tradoor-update -f
EOF
