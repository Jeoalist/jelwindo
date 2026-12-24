#!/usr/bin/env bash
# Bütün denetimler tek komutta; canlı oturuma ve gerçek ev dizinine dokunmaz (her şey test-env.sh içinde çalışır).
#
#   scripts/test.sh [-n KEZ] [-j İŞ]
#
#   -n KEZ   testleri art arda KEZ kez çalıştır (kararsız test aramak için; varsayılan 1)
#   -j İŞ    aynı anda en çok bu kadar derleme işi ya da test iş parçacığı (varsayılan ve en çok 6)
#
# Sırayla: betik sözdizimi, dış bağımlılık yokluğu, uyarısız derleme, örnek ayarın denetimi; sonra koşut olarak birim
# testleri ile CPU ve GPU çizimiyle uçtan uca testler. Yalnızca düşenlerin çıktısı basılır; hepsinin tam çıktısı
# target/test/ altındadır. Çıkış kodu: 0 hepsi geçti, 1 düşen var, 2 yanlış kullanım.
set -euo pipefail
cd "$(dirname "$(realpath "$0")")/.."

usage() { sed -n '2,/^set -euo/{/^set -euo/!s/^# \{0,1\}//p}' scripts/test.sh; }
times=1 jobs=6
while getopts n:j:h o; do
    case $o in
        n) times=$OPTARG ;; j) jobs=$OPTARG ;; h) usage; exit 0 ;; *) usage >&2; exit 2 ;;
    esac
done
shift $((OPTIND - 1))
[[ $# == 0 && $times =~ ^[1-9][0-9]*$ && $jobs =~ ^[1-6]$ ]] || { usage >&2; exit 2; }

log=target/test
rm -rf "$log"
mkdir -p "$log"
start=$SECONDS bad=()
fail() { bad+=("$1"); echo "DÜŞTÜ  $1"; }
show() { sed -n "1,${1:-60}s/^/    /p"; }

# --- denetimler
for f in scripts/*.sh; do
    bash -n "$f" 2>"$log/betik" || { fail "$f"; show <"$log/betik"; }
done
if grep -q '^source' Cargo.lock; then
    fail "Cargo.lock: dış bağımlılık"
fi
if ! cargo build -j "$jobs" --offline --locked --workspace --all-targets >"$log/derleme" 2>&1 ||
    ! cargo test -j "$jobs" --offline --locked --workspace --no-run >>"$log/derleme" 2>&1; then
    fail derleme
    grep -A15 '^error' "$log/derleme" | show 80
    exit 1
fi
if grep -q '^warning' "$log/derleme"; then
    fail "derleme uyarıları"
    grep -A8 '^warning' "$log/derleme" | awk '!seen[$0]++' | show 30
fi
if ! target/debug/jelwindo --check-config --config config.example.toml >"$log/ayar" 2>&1; then
    fail "config.example.toml"
    show <"$log/ayar"
fi
built=$((SECONDS - start))

# --- testler: ad, iş parçacığı payı, ortam, cargo test seçenekleri
parts=(
    "birim|1||--workspace --exclude jelwindo --exclude jeshot"
    "sunucu-cpu|2|JW_TEST_RENDERER=cpu|-p jelwindo"
    "jeshot-cpu|1|JW_TEST_RENDERER=cpu|-p jeshot"
)
skipped=
if compgen -G '/dev/dri/renderD*' >/dev/null; then
    parts+=(
        "sunucu-gpu|2|JW_TEST_RENDERER=gpu|-p jelwindo --tests"
        "jeshot-gpu|1|JW_TEST_RENDERER=gpu|-p jeshot --test uctan_uca"
    )
else
    skipped=" ATLANDI: GPU testleri (/dev/dri/renderD* yok)."
fi

run_part() { # ad pay ortam seçenekler günlük
    local t0=${EPOCHREALTIME/[.,]/} rc=0
    local env=(--set "RUST_TEST_THREADS=$2" --set "JW_TEST_SERVER=$PWD/target/debug/jelwindo")
    [[ -z $3 ]] || env+=(--set "$3")
    # shellcheck disable=SC2086
    scripts/test-env.sh "${env[@]}" -- cargo test --offline --locked --no-fail-fast $4 >"$5" 2>&1 || rc=$?
    echo "$rc $(((${EPOCHREALTIME/[.,]/} - t0) / 1000))" >"$5.sonuc"
}

cleanup() {
    trap - EXIT
    local p
    # test-env.sh TERM alınca içindeki her süreci de öldürür.
    for p in $(jobs -p); do pkill -TERM -P "$p" 2>/dev/null || true; done
    wait
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP

passed=0 failed=0 ignored=0
for ((i = 1; i <= times; i++)); do
    # İş parçacığı bütçesi: sığan parça hemen başlar, gerisi yer açılınca.
    declare -A cost=()
    queue=("${parts[@]}") used=0
    while ((${#queue[@]} || ${#cost[@]})); do
        rest=()
        for p in "${queue[@]}"; do
            IFS='|' read -r name n vars args <<<"$p"
            if ((used == 0 || used + n <= jobs)); then
                run_part "$name" "$n" "$vars" "$args" "$log/$name.$i" &
                cost[$!]=$n
                used=$((used + n))
            else
                rest+=("$p")
            fi
        done
        queue=("${rest[@]}")
        wait -n -p pid "${!cost[@]}" || true
        used=$((used - cost[$pid]))
        unset "cost[$pid]"
    done
    for p in "${parts[@]}"; do
        name=${p%%|*} f=$log/${p%%|*}.$i
        read -r rc ms <"$f.sonuc"
        rm "$f.sonuc"
        read -r a b c < <(awk '/^test result:/ {a += $4; b += $6; c += $8} END {print a + 0, b + 0, c + 0}' "$f")
        passed=$((passed + a)) failed=$((failed + b)) ignored=$((ignored + c))
        ((times > 1)) && tag="$name (${i}. tur)" || tag=$name
        if ((rc)); then
            fail "$tag"
            # Düşen testlerin adları ve çıktıları; hiçbiri yoksa (çökme, zaman aşımı) günlüğün sonu.
            if grep -q '^---- .* stdout ----' "$f"; then
                awk '/^---- .* stdout ----/ {on = 1} /^failures:$/ {on = 0} on' "$f" | show 120
            else
                tail -n 40 "$f" | show
            fi
        elif ((a == 0)); then
            fail "$tag: hiç test çalışmadı"
        elif ((times == 1)); then
            printf 'geçti  %-11s %3d test, %2d.%d sn\n' "$tag" "$a" $((ms / 1000)) $((ms % 1000 / 100))
        fi
    done
done

# Testlerin kendi atladıkları (eksik program).
while IFS= read -r l; do
    skipped+=" $l."
done < <(cat "$log"/*.[0-9]* | grep -ao 'ATLANDI: .*' | sort -u)
echo "$passed geçti, $failed düştü, $ignored yok sayıldı; $((SECONDS - start)) sn (derleme $built sn).$skipped"
if ((${#bad[@]})); then
    printf 'DÜŞENLER: %s\n' "$(IFS=,; echo "${bad[*]}")"
    echo "Tam çıktı: $log/"
    exit 1
fi
