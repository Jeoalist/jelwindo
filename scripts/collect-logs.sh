#!/usr/bin/env bash
# Başarısız bir TTY/oturum denemesini incelemek için gerekenleri tek dosyada toplar. sudo gerekmez.
#   scripts/collect-logs.sh [-b -1] [ÇIKTI]     (-b -1: önceki açılışın çekirdek günlüğü)
#
# Bilerek alınmayanlar: ortam değişkenleri, pencere başlıkları, uygulama çıktıları, süreç listesi, ayar dosyası.
# Kullanıcı adı, makine adı, ev dizini, MAC ve ekran seri numarası maskelenir. Yine de paylaşmadan önce okuyun.
set -uo pipefail

boot=0
if [[ ${1-} == -b ]]; then
    boot=${2-}
    [[ $boot =~ ^-?[0-9]+$ ]] || { echo "-b bir sayı bekler" >&2; exit 2; }
    shift 2
fi
[[ ${1-} != -* ]] || { sed -n '2,6p' "$0"; exit 2; }
out=${1:-$PWD/jelwindo-rapor-$(date +%Y%m%d-%H%M%S).txt}
state=${XDG_STATE_HOME:-$HOME/.local/state}/jelwindo

mask() {
    H=$HOME U=$(id -un) N=$(uname -n) perl -pe '
        s/\Q$ENV{H}\E/~/g;
        s/\b\Q$ENV{U}\E\b/<kullanici>/g if length $ENV{U};
        s/\b\Q$ENV{N}\E\b/<makine>/g if length $ENV{N};
        s/\b(?:[0-9a-f]{2}:){5}[0-9a-f]{2}\b/<mac>/gi;
        s/((?:title|başlık|serial|seri)\w*\W{0,3}\s*)("(?:[^"\\]|\\.)*"|\S.*)/$1<gizli>/gi;
        s/\b([A-Z][A-Z0-9_]*(?:TOKEN|SECRET|KEY|PASS|PASSWORD|AUTH)[A-Z0-9_]*)=\S+/$1=<gizli>/g;
    '
}
# session.log açılan uygulamaların çıktısını da içerir: yalnızca jelwindo'nun kendi satırları alınır.
own_lines() { grep -aE "^(\[[0-9]+\.[0-9]{3}\] (HATA|UYARI|bilgi|ayrıntı):|jelwindo|jw-|thread '|note: run with|libEGL|MESA)|panicked at"; }
section() { printf '\n===== %s =====\n' "$*"; }

umask 077
{
    echo "jelwindo raporu, $(date '+%F %T %z')"
    section sistem
    uname -srm
    grep -E '^PRETTY_NAME=' /etc/os-release
    for b in "$HOME/.local/bin/jelwindo" target/release/jelwindo; do
        [[ ! -x $b ]] || stat -c '%n  %s bayt  %y' "$b"
    done
    ! command -v pacman >/dev/null || pacman -Q mesa systemd nvidia-utils linux-firmware 2>/dev/null
    section "oturum (logind)"
    loginctl show-session "${XDG_SESSION_ID:-auto}" -p Type -p Class -p State -p Active -p Remote -p VTNr -p Seat 2>&1
    id -nG

    section "ekran kartları"
    lspci -nnk 2>/dev/null | grep -A3 -E 'VGA|3D controller|Display controller'
    for c in /sys/class/drm/card[0-9]; do
        [[ ! -e $c ]] || echo "$(basename "$c"): $(basename "$(readlink -f "$c/device/driver")") $(cat "$c/device/vendor" "$c/device/device" 2>/dev/null | tr '\n' ' ')"
    done
    for c in /sys/class/drm/card*-*; do
        [[ -e $c/status ]] || continue
        echo "$(basename "$c"): $(<"$c/status") $(cat "$c/enabled" 2>/dev/null) $(head -n1 "$c/modes" 2>/dev/null)"
    done
    ls -l /dev/dri 2>&1

    for f in "$state"/jelwindo.log "$state"/jelwindo.log.old; do
        [[ -f $f ]] || continue
        section "$(basename "$f") (son 3000 satır)"
        tail -n 3000 "$f"
    done
    for f in "$state"/session.log "$state"/session.log.1 "$state"/session.log.2; do
        [[ -f $f ]] || continue
        section "$(basename "$f") (yalnızca jelwindo satırları)"
        own_lines <"$f" | tail -n 1000
    done
    [[ -d $state ]] || { section günlük; echo "günlük dizini yok: $state"; }

    section "çökme kayıtları"
    if command -v coredumpctl >/dev/null; then
        coredumpctl --no-pager --no-legend list COMM=jelwindo 2>&1 | tail -n 5
        # Komut satırı, ortam ve makine kimliği alınmaz; yalnızca sinyal ve yığın.
        coredumpctl --no-pager info COMM=jelwindo -1 2>/dev/null |
            grep -E '^ *(Signal|Timestamp|Message|#[0-9]+|Stack trace|Module)' | head -n 80
    fi

    section "çekirdek günlüğü (açılış $boot; yalnızca ekran, giriş ve hata satırları)"
    k=$(journalctl -k -b "$boot" -o short-monotonic --no-hostname --no-pager 2>/dev/null)
    [[ -n $k ]] || k=$(dmesg 2>/dev/null)
    if [[ -n $k ]]; then
        grep -iE 'drm|i915|\bxe\b|amdgpu|nvidia|nouveau|NVRM|\bgpu\b|backlight|input:|hid-|i2c_hid|touchpad|jelwindo|oom-kill|segfault' <<<"$k" | tail -n 1500
    else
        echo "okunamadı: kullanıcı 'systemd-journal' ya da 'wheel' grubunda değil"
    fi
} 2>&1 | mask >"$out"
echo "yazıldı: $out"
echo "Paylaşmadan önce içine bir göz atın."
