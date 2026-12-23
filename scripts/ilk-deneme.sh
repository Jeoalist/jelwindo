#!/usr/bin/env bash
# İlk TTY denemesi. Hyprland başka bir TTY'de açık kalabilir: kendi D-Bus'ı ve çalışma dizini olduğu için
# ags-rs, ghostty ve nemo oradaki örneklere bağlanmaz. Kurulum yapmaz, ~/.config'e bir şey yazmaz.
#   scripts/ilk-deneme.sh [ek jelwindo seçenekleri]     süre: SURE=120
set -u
if [ -n "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ]; then
    echo "Bunu Hyprland içinde değil, boş bir TTY'de çalıştır (Ctrl+Alt+F3)." >&2; exit 1
fi
kok=$(cd "$(dirname "$0")/.." && pwd)
bin=$kok/yedek/bin/jelwindo
asil=${XDG_RUNTIME_DIR:?XDG_RUNTIME_DIR yok, normal giriş yap}
ozel=$(mktemp -d "$asil/jw.XXXX") || exit 1
trap 'rm -rf -- "$ozel"' EXIT
# Ses çalışsın
for s in pipewire-0 pipewire-0-manager pulse; do [ -e "$asil/$s" ] && ln -s "$asil/$s" "$ozel/$s"; done
# Örnek ayar; açılışta yalnızca duvar kağıdı ve bar (Gemini ve nm-applet ikinci kez başlamasın)
awk '/^commands = \[/ {print "commands = [\"hyprpaper\", \"AGS_RS_RESTARTED=1 ags-rs\"]"; atla=1; next}
     atla && /^\]/ {atla=0; next} !atla' "$kok/config.example.toml" > "$ozel/config.toml"
ayar=$ozel/config.toml
# tema ile oluşturulmuş ayar varsa doğrudan o kullanılır (tema'daki değişiklik canlı uygulanır);
# [startup] atlanır, duvar kağıdı ve bar aşağıda elle açılır
benim=${XDG_CONFIG_HOME:-$HOME/.config}/jelwindo/config.toml
if [ -f "$benim" ]; then ayar=$benim; set -- --no-startup "$@"; fi
"$bin" --check-config --config "$ayar" || [ "$ayar" = "$benim" ] || exit 1
gunluk=$kok/yedek/deneme-$(date +%H%M%S).log
export XDG_RUNTIME_DIR=$ozel
unset DBUS_SESSION_BUS_ADDRESS HYPRLAND_INSTANCE_SIGNATURE
if [ "$ayar" = "$benim" ]; then
    (
        for _ in $(seq 50); do
            imza=$(ls "$ozel/hypr" 2>/dev/null | head -1)
            [ -n "$imza" ] && HYPRLAND_INSTANCE_SIGNATURE=$imza hyprctl dispatch exec hyprpaper 2>/dev/null | grep -q '^ok' && {
                HYPRLAND_INSTANCE_SIGNATURE=$imza hyprctl dispatch exec 'AGS_RS_RESTARTED=1 ags-rs' >/dev/null; break; }
            sleep 0.2
        done
    ) &
fi
dbus-run-session -- "$bin" --config "$ayar" --exit-after "${SURE:-120}" "$@" >"$gunluk" 2>&1
kod=$?
echo "jelwindo kapandı (kod $kod). Günlük: $gunluk"
