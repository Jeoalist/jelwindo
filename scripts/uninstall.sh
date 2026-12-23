#!/usr/bin/env bash
# install.sh'in kurduklarını kaldırır. Ayar dosyası ve günlükler bırakılır.
set -euo pipefail
((EUID)) || { echo "root olarak çalıştırmayın; gerektiğinde sudo ayrıca sorulur" >&2; exit 1; }

data=${XDG_DATA_HOME:-$HOME/.local/share}
rm -fv -- "$HOME/.local/bin/jelwindo" "$HOME/.local/bin/jelwindo-session" \
    "$data/systemd/user/jelwindo-session.target" "$data/xdg-desktop-portal/jelwindo-portals.conf"
systemctl --user daemon-reload || true

dst=/usr/share/wayland-sessions/jelwindo.desktop
if [[ -e $dst ]]; then
    echo "Giriş ekranı kaydı sudo ile silinecek: $dst"
    read -rp "Devam edilsin mi? [e/H] " yn || yn=
    if [[ $yn == [eEyY]* ]]; then sudo rm -v -- "$dst"; else echo "bırakıldı: $dst"; fi
fi
echo "Bırakılanlar (isterseniz elle silin):"
echo "  ${XDG_CONFIG_HOME:-$HOME/.config}/jelwindo"
echo "  ${XDG_STATE_HOME:-$HOME/.local/state}/jelwindo"
