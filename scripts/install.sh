#!/usr/bin/env bash
# jelwindo'yu kullanıcı için kurar. Root olarak çalıştırmayın.
#   scripts/install.sh [--no-session] [--no-build]
set -euo pipefail

usage() {
    cat <<'EOF'
kullanım: scripts/install.sh [--no-session] [--no-build]
  --no-session  giriş ekranı kaydını (/usr/share/wayland-sessions, sudo ister) atla
  --no-build    derleme yapma, var olan target/release/jelwindo'yu kur
EOF
}
session=1 build=1
for a in "$@"; do
    case $a in
        --no-session) session=0 ;;
        --no-build) build=0 ;;
        -h | --help) usage; exit 0 ;;
        *) usage >&2; exit 2 ;;
    esac
done
((EUID)) || { echo "root olarak çalıştırmayın; gerektiğinde sudo ayrıca sorulur" >&2; exit 1; }

cd -- "$(dirname -- "$(readlink -f -- "$0")")/.."
bindir=$HOME/.local/bin
data=${XDG_DATA_HOME:-$HOME/.local/share}
config=${XDG_CONFIG_HOME:-$HOME/.config}/jelwindo/config.toml

((!build)) || cargo build --release -p jelwindo
[[ -x target/release/jelwindo ]] || { echo "target/release/jelwindo yok; önce derleyin" >&2; exit 1; }

install -Dm755 target/release/jelwindo "$bindir/jelwindo"
install -Dm755 session/jelwindo-session "$bindir/jelwindo-session"
install -Dm644 session/jelwindo-session.target "$data/systemd/user/jelwindo-session.target"
install -Dm644 session/jelwindo-portals.conf "$data/xdg-desktop-portal/jelwindo-portals.conf"
systemctl --user daemon-reload || echo "uyarı: systemctl --user daemon-reload başarısız" >&2
echo "kuruldu: $bindir/jelwindo, $bindir/jelwindo-session"

if [[ -e $config || -L $config ]]; then
    echo "ayar dosyası zaten var, dokunulmadı: $config"
else
    install -Dm644 config.example.toml "$config"
    echo "örnek ayar yazıldı: $config"
fi

if ((session)); then
    dst=/usr/share/wayland-sessions/jelwindo.desktop
    echo
    echo "Giriş ekranında (SDDM) 'jelwindo' seçeneği için tek bir dosya sudo ile yazılacak:"
    echo "  $dst"
    read -rp "Devam edilsin mi? [e/H] " yn || yn=
    if [[ $yn == [eEyY]* ]]; then
        tmp=$(mktemp)
        trap 'rm -f -- "$tmp"' EXIT
        # Exec tam yol olmalı: giriş yöneticisinin PATH'inde ~/.local/bin bulunmaz.
        content=$(<session/jelwindo.desktop)
        printf '%s\n' "${content//@BINDIR@/"$bindir"}" >"$tmp"
        sudo install -Dm644 "$tmp" "$dst"
        echo "yazıldı: $dst"
    else
        echo "atlandı; TTY'den 'jelwindo-session' ile de başlatabilirsiniz"
    fi
fi
case :$PATH: in
    *":$bindir:"*) ;;
    *) echo "uyarı: $bindir PATH içinde değil" >&2 ;;
esac
