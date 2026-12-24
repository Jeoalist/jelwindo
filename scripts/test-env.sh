#!/usr/bin/env bash
# Komutu canlı oturumdan tamamen yalıtılmış bir ortamda çalıştırır.
#
#   scripts/test-env.sh [seçenekler] [--] komut [bağımsız değişkenler...]
#
#   --set AD=DEĞER   ortama değişken ekle (yinelenebilir)
#   --services       özel D-Bus'ta servis etkinleştirmeye izin ver (portal vb.; onlar da yalıtılmıştır)
#   --system-bus     sistem D-Bus'ını görünür bırak (varsayılan: gizli, logind'e erişilemez)
#   --real-home      gerçek HOME'u ver ve yazılabilir bırak (yalnızca gerçekten gerekiyorsa)
#   --keep           geçici dizini silme, yolunu stderr'e yaz
#
# Nasıl yalıtır:
#  * Ortam sıfırdan kurulur (izin listesi): WAYLAND_DISPLAY, DISPLAY, HYPRLAND_INSTANCE_SIGNATURE,
#    DBUS_SESSION_BUS_ADDRESS, XDG_SESSION_ID... hiç aktarılmaz.
#  * XDG_* dizinleri ve HOME geçici ve özeldir. Gerçek ev dizini ayrıca salt okunurdur; yolu parola dosyasından
#    öğrenen program da oraya yazamaz. Yazılabilen yerleri: bu depo, çalışma dizini, CARGO_HOME, RUSTUP_HOME ve
#    CARGO_TARGET_DIR (cargo eskisi gibi çalışır).
#  * Ayrı mount ad alanında /run/user/<uid>, /tmp/.X11-unix ve /run/dbus boş görünür. Yolu tahmin eden bir
#    program bile canlı Wayland/Hyprland/systemd soketlerini bulamaz.
#  * X11 ekran kilitleri (/tmp/.X*-lock) geçici dizine yazılır (JW_X11_LOCK_DIR); numara seçimi soyut soketlere de
#    baktığından canlı oturumun ekranı seçilmez.
#  * Özel oturum bus'ında servis dizini yoktur; systemd etkinleştirmesi hiçbir zaman yoktur.
#  * Ayrı PID ad alanı: komut bitince ondan kalan her süreci çekirdek öldürür. Dışarıdaki süreçler
#    görünmez; pkill/killall bile onlara ulaşamaz.
set -euo pipefail

usage() { sed -n '2,/^set -euo/{/^set -euo/!s/^# \{0,1\}//p}' "$0"; }

keep=0 services=0 system_bus=0 real_home=0
extra=()
while (($#)); do
    case $1 in
        --set)
            [[ ${2-} == [A-Za-z_]*=* ]] || { echo "test-env: --set AD=DEĞER bekler" >&2; exit 2; }
            extra+=("$2"); shift 2 ;;
        --services) services=1; shift ;;
        --system-bus) system_bus=1; shift ;;
        --real-home) real_home=1; shift ;;
        --keep) keep=1; shift ;;
        -h | --help) usage; exit 0 ;;
        --) shift; break ;;
        -*) echo "test-env: bilinmeyen seçenek: $1" >&2; exit 2 ;;
        *) break ;;
    esac
done
(($#)) || { usage >&2; exit 2; }

for t in unshare setpriv dbus-run-session dbus-daemon mount pkill; do
    command -v "$t" >/dev/null || { echo "test-env: '$t' bulunamadı" >&2; exit 1; }
done

# Kısa yol şart: Unix soket yolları 108 baytla sınırlı.
root=$(mktemp -d /tmp/jw.XXXXXX)
child=
cleanup() {
    trap - EXIT
    if [[ -n $child ]]; then
        # unshare SIGTERM'i yok sayar. Çocuğu ad alanının 1 numaralı sürecidir; o ölünce çekirdek
        # içerideki her şeyi öldürür, unshare de kendiliğinden çıkar.
        pkill -KILL -P "$child" 2>/dev/null || kill -KILL "$child" 2>/dev/null || true
        wait "$child" 2>/dev/null || true
    fi
    if ((keep)); then
        echo "test-env: dizin bırakıldı: $root" >&2
    else
        rm -rf -- "$root"
    fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP

mkdir -m 700 "$root"/{run,config,state,cache,data,tmp,home}

servicedirs=
((services)) && servicedirs='<standard_session_servicedirs/>'
cat >"$root/bus.conf" <<EOF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:path=$root/run/bus</listen>
  $servicedirs
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
EOF

vars=(
    XDG_RUNTIME_DIR="$root/run" XDG_CONFIG_HOME="$root/config" XDG_STATE_HOME="$root/state"
    XDG_CACHE_HOME="$root/cache" XDG_DATA_HOME="$root/data" TMPDIR="$root/tmp" JW_TEST_ENV="$root"
    JW_X11_LOCK_DIR="$root/tmp"
)
while IFS= read -r v; do
    case $v in
        PATH | USER | LOGNAME | SHELL | TERM | COLORTERM | LANG | LANGUAGE | LC_* | TZ | \
            RUST_* | CARGO_* | RUSTUP_* | JW_*) [[ $v == JW_TEST_ENV || $v == JW_X11_LOCK_DIR ]] || vars+=("$v=${!v}") ;;
    esac
done < <(compgen -e)
# Ev dizini değişse de cargo/rustup kendi dizinlerini bulmalı.
export CARGO_HOME=${CARGO_HOME:-$HOME/.cargo} RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup}
for v in CARGO_HOME RUSTUP_HOME; do
    [[ ! -d ${!v} ]] || vars+=("$v=${!v}")
done
real=$(realpath -- "$HOME") rw=()
if ((real_home)); then
    vars+=(HOME="$HOME")
    real=
else
    vars+=(HOME="$root/home")
    for d in "$(dirname "$0")/.." "$PWD" "$CARGO_HOME" "$RUSTUP_HOME" "${CARGO_TARGET_DIR-}"; do
        [[ -d $d ]] || continue
        d=$(realpath -- "$d")
        # Ev dizininin kendisi ya da üstü hiçbir zaman yazılabilir olmaz.
        [[ $d != "$real"/* ]] || rw+=("$d")
    done
fi
vars+=("${extra[@]}")

hide=("/run/user/$(id -u)" /tmp/.X11-unix)
((system_bus)) || hide+=(/run/dbus)

# İç kabuk: ev dizinini salt okunur yapar (yazılabilir alt dizinler önce kendi üstlerine bağlanır), gizlenecek
# dizinlerin üstüne boş tmpfs bağlar, yetkileri bırakır, komutu başlatır.
# shellcheck disable=SC2016
inner='
home=$1 n=$2; shift 2
[ -z "$home" ] || mount --bind "$home" "$home" || exit 125
while [ "$n" -gt 0 ]; do
    mount --bind "$1" "$1" || exit 125
    shift; n=$((n - 1))
done
[ -z "$home" ] || mount -o remount,bind,ro "$home" || exit 125
# Bağlamalardan önce açılmış çalışma dizini eski, yazılabilir bağlamayı gösterir.
cd "$PWD" || exit 125
n=$1; shift
while [ "$n" -gt 0 ]; do
    [ ! -d "$1" ] || mount -t tmpfs -o mode=700 jw-hidden "$1" || exit 125
    shift; n=$((n - 1))
done
exec setpriv --ambient-caps=-all --inh-caps=-all -- "$@"
'
env -i "${vars[@]}" \
    unshare --map-current-user --keep-caps --mount --pid --fork --kill-child=KILL --mount-proc \
    /bin/sh -c "$inner" sh "$real" "${#rw[@]}" "${rw[@]}" "${#hide[@]}" "${hide[@]}" \
    dbus-run-session --config-file="$root/bus.conf" -- "$@" <&0 &
child=$!
rc=0
wait "$child" || rc=$?
child=
exit "$rc"
