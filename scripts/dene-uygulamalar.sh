#!/usr/bin/env bash
# Gerçek uygulamaları yalıtılmış, headless bir jelwindo'da sırayla dener; her biri için ekran görüntüsü ve günlük toplar.
#
#   scripts/dene-uygulamalar.sh [-o DİZİN] [-r gpu|cpu] [-b İKİLİ] [uygulama...]
#
#   uygulamalar: ghostty nemo jestart ags-rs hyprpaper zen grim pano   (varsayılan: hepsi)
#   -o  çıktı dizini (varsayılan: target/deneme/TARİH)
#   -r  çizim yolu (varsayılan: sunucunun kendi seçimi)
#   -b  jelwindo ikilisi (varsayılan: release derlenir)
#
# Canlı oturuma dokunmaz: her şey scripts/test-env.sh içinde çalışır, HOME da geçicidir. Ayarların kopyası kullanılır;
# ags-rs kopyasında açılış komutları ve takvim kapatılır. Ağ açıktır.
set -euo pipefail

self=$(realpath "$0")
here=$(dirname "$self")

if [[ ${1-} != --ic ]]; then
    out= renderer= bin=
    while getopts o:r:b:h o; do
        case $o in
            o) out=$OPTARG ;; r) renderer=$OPTARG ;; b) bin=$(realpath "$OPTARG") ;;
            *) sed -n '2,/^set -euo/{/^set -euo/!s/^# \{0,1\}//p}' "$self"; exit 2 ;;
        esac
    done
    shift $((OPTIND - 1))
    (($#)) || set -- ghostty nemo jestart ags-rs hyprpaper zen grim pano
    if [[ -z $bin ]]; then
        (cd "$here/.." && cargo build --release --offline -p jelwindo)
        bin=$(realpath "$here/../target/release/jelwindo")
    fi
    : "${out:=$here/../target/deneme/$(date +%Y%m%d-%H%M%S)}"
    mkdir -p "$out"
    out=$(realpath "$out")
    rc=0
    # Gerçek ev dizini içeride salt okunurdur; çalışma dizini yazılabilir kalır.
    cd "$out"
    "$here/test-env.sh" -- "$self" --ic "$out" "$bin" "$renderer" "$HOME" "$@" || rc=$?
    echo "Sonuçlar: $out"
    exit "$rc"
fi

# ---------------------------------------------------------------- yalıtılmış ortamın içi
: "${JW_TEST_ENV:?yalnızca test-env.sh içinde çalışır}"
out=$2 bin=$3 renderer=$4 real=$5
shift 5

ln -s "$XDG_CONFIG_HOME" "$HOME/.config"
for d in ags ags-rs ghostty jestart gtk-3.0 gtk-4.0 fontconfig dconf; do
    [[ ! -e $real/.config/$d ]] || cp -a "$real/.config/$d" "$XDG_CONFIG_HOME/"
done
if [[ -f $XDG_CONFIG_HOME/ags-rs/config.toml ]]; then
    sed -i -E 's/^(nm_applet|gemini|agenda|autohide) *=.*/\1 = false/; s/^commands *=.*/commands = []/' "$XDG_CONFIG_HOME/ags-rs/config.toml"
fi
mkdir -p "$XDG_CONFIG_HOME/jelwindo"
cfg=$XDG_CONFIG_HOME/jelwindo/config.toml
awk '/^commands *= *\[/ {print "commands = []"; if ($0 !~ /\]/) atla=1; next} atla {if (/^\]/) atla=0; next} {print}' \
    "$here/../config.example.toml" >"$cfg"
"$bin" --check-config --config "$cfg" >"$out/check-config.log" 2>&1 || echo "UYARI: --check-config başarısız" >&2

sonuc=$out/sonuc.txt
: >"$sonuc"
say() { printf '%-10s %s\n' "$1" "$2" | tee -a "$sonuc"; }

server=
no=0
start_server() {
    no=$((no + 1))
    rm -rf "$XDG_RUNTIME_DIR"/wayland-* "$XDG_RUNTIME_DIR/hypr"
    local a=(--backend headless --size 1920x1200 --config "$cfg" --test-ipc --log debug)
    [[ -z $renderer ]] || a+=(--renderer "$renderer")
    env -u WAYLAND_DISPLAY -u HYPRLAND_INSTANCE_SIGNATURE "$bin" "${a[@]}" >"$out/sunucu-$no.log" 2>&1 &
    server=$!
    local s
    for _ in {1..200}; do
        kill -0 "$server" 2>/dev/null || break
        for s in "$XDG_RUNTIME_DIR"/hypr/*/.socket.sock; do
            if [[ -S $s ]]; then
                HYPRLAND_INSTANCE_SIGNATURE=$(basename "$(dirname "$s")")
                WAYLAND_DISPLAY=$(sed -n 2p "$XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/hyprland.lock" 2>/dev/null || true)
                [[ -n $WAYLAND_DISPLAY ]] || continue
                export HYPRLAND_INSTANCE_SIGNATURE WAYLAND_DISPLAY
                return 0
            fi
        done
        sleep 0.05
    done
    say sunucu "AÇILMADI (sunucu-$no.log)"
    return 1
}
alive() { kill -0 "$server" 2>/dev/null; }
surfaces() { # pencere + katman sayısı
    { hyprctl -j clients | jq length; hyprctl -j layers | jq '[.[].levels[][]] | length'; } 2>/dev/null | awk '{n += $1} END {print n + 0}'
}
input() { hyprctl test "$@" >/dev/null 2>&1 || true; }
press() { local k; for k; do input key "$k" 1; input key "$k" 0; sleep 0.03; done; }
shot() { # ad
    hyprctl screenshot "$out/$1.png" >/dev/null 2>&1 || true
    for _ in {1..160}; do [[ -s $out/$1.png ]] && return; sleep 0.05; done
    say "$1" "ekran görüntüsü alınamadı"
}

# run AD BEKLEME_SN komut... : yeni pencere/katman çıkana kadar bekler, görüntüler, kapatır.
run() {
    local name=$1 settle=$2 before pid t0 t1 ok=
    shift 2
    command -v "$1" >/dev/null || { say "$name" "atlandı: $1 yok"; return; }
    before=$(surfaces)
    t0=$(date +%s%3N)
    setsid "$@" >"$out/$name.log" 2>&1 &
    pid=$!
    for _ in {1..300}; do
        alive || break
        if (($(surfaces) > before)); then ok=1; break; fi
        sleep 0.1
    done
    t1=$(date +%s%3N)
    if [[ -n $ok ]]; then
        sleep "$settle"
        declare -F "after_$name" >/dev/null && "after_$name"
        shot "$name"
        hyprctl clients >"$out/$name.durum" 2>&1 || true
        hyprctl layers >>"$out/$name.durum" 2>&1 || true
    fi
    if ! alive; then
        say "$name" "SUNUCU ÇÖKTÜ (sunucu-$no.log)"
    elif [[ -z $ok ]]; then
        say "$name" "PENCERE YOK, 30 sn beklendi ($name.log)"
    else
        say "$name" "açıldı, $((t1 - t0)) ms"
    fi
    kill -TERM -- "-$pid" 2>/dev/null || true
    for _ in {1..30}; do kill -0 -- "-$pid" 2>/dev/null || break; sleep 0.1; done
    kill -KILL -- "-$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
}

after_ghostty() { press 38 31 28; sleep 0.7; }              # l s Enter
# n e m o. Shader önbelleği boş olduğundan ilk sonuç listesi GPU yolunda birkaç saniye sürebilir.
after_jestart() { press 49 18 50 24; sleep 5; }
after_ags-rs() { input motionabs 640 1; sleep 1; }

for app; do
    if ! { [[ -n $server ]] && alive; }; then start_server || exit 1; fi
    case $app in
        ghostty) run ghostty 1.5 ghostty --gtk-single-instance=false ;;
        nemo) run nemo 1.5 nemo "$HOME" ;;
        jestart) run jestart 0.7 jestart ;;
        ags-rs) run ags-rs 2 ags-rs ;;
        zen)
            # Karşılama penceresi kendini sabit boyuta kilitler; asıl pencereyi görmek için atlanır.
            mkdir -p "$HOME/zen"
            echo 'user_pref("zen.welcome-screen.seen", true);' >"$HOME/zen/user.js"
            run zen 4 zen-browser --no-remote --profile "$HOME/zen" about:support
            ;;
        hyprpaper)
            pic=$(find "$real/wallpapers" -maxdepth 1 -name '*.jpg' 2>/dev/null | sort | head -n1 || true)
            # hyprctl, içinde "hyprpaper" geçen istekleri ona yönlendirir; dosya adı bu yüzden "duvar".
            printf 'wallpaper {\n    monitor =\n    path = %s\n    fit_mode = cover\n}\nsplash = false\n' "$pic" >"$HOME/hyprpaper.conf"
            run duvar 1.5 hyprpaper --config "$HOME/hyprpaper.conf"
            ;;
        grim)
            if grim "$out/grim.png" >"$out/grim.log" 2>&1; then say grim "çalıştı: $(file -b "$out/grim.png")"; else say grim "BAŞARISIZ (grim.log)"; fi
            ;;
        pano)
            head -c 300000 /dev/urandom | base64 >"$HOME/pano"
            timeout 10 wl-copy <"$HOME/pano" >"$out/pano.log" 2>&1 || true
            if timeout 10 wl-paste -n 2>>"$out/pano.log" | cmp - "$HOME/pano" >>"$out/pano.log" 2>&1; then say pano "birebir aynı"; else say pano "BAŞARISIZ (pano.log)"; fi
            pkill -x wl-copy || true
            ;;
        *) say "$app" "bilinmeyen uygulama" ;;
    esac
    alive || say "$app" "sonrasında sunucu ayakta değil"
done
alive && { kill -TERM "$server"; wait "$server" && say sunucu "temiz kapandı" || say sunucu "çıkış kodu $?"; }
! grep -qE 'ÇÖKTÜ|YOK|BAŞARISIZ|AÇILMADI|ayakta değil' "$sonuc"
