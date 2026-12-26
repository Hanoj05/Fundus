#!/bin/bash
# Interface test: ./pruefen.sh [flow ...], without arguments all of them, a few at a time.
# Each flow gets its own invisible GNOME session with its own settings, trash and sample files; your files and
# settings stay untouched. It runs without the graphics card, otherwise the tests fail while a game uses it.
# Screenshots end up in target/bilder. Besides mutter, it needs python3 and strip.
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"
./bauen.sh build --features pruefung
bilder=$PWD/target/bilder; mkdir -p "$bilder"

pruefe() {
    local basis lauf
    basis=$(mktemp -d "$HOME/.cache/fundus-pruefung-XXXXXX"); lauf=$(mktemp -d)
    mkdir -p "$basis"/{config/gtk-3.0,data,cache}
    cp -a beispiele "$basis/w"; mkdir -p "$basis"/w/{Musik,Rechnungen}  # empty, git does not keep them
    # the open and save dialogs run as a separate process behind the portal
    local art=(); [[ $1 != auswahl ]] || art=(--auswahl)
    mkdir -p "$basis"/{config,data}/xdg-desktop-portal/portals
    cp data/fundus.portal "$basis/data/xdg-desktop-portal/portals/"
    printf '[preferred]\ndefault=gtk\norg.freedesktop.impl.portal.FileChooser=fundus\n' \
        > "$basis/config/xdg-desktop-portal/portals.conf"
    printf "file://$basis/w/%s\n" Urlaub Projekte Rechnungen Musik > "$basis/config/gtk-3.0/bookmarks"
    # only an installed Fundus updates itself, so this one gets its own home and its own server instead of GitHub
    local heim=$HOME programm=$PWD/target/debug/fundus server=
    local netz=127.0.0.1:47811; [[ $1 == update ]] || netz=127.0.0.1:47812
    if [[ $1 == update || $1 == neustart ]]; then
        heim=$basis/heim; mkdir -p "$heim"/{.local/bin,netz}
        strip -o "$heim/.local/bin/fundus" "$programm"; programm=$heim/.local/bin/fundus
        python3 -m http.server -b "${netz%:*}" -d "$heim/netz" "${netz#*:}" &> /dev/null & server=$!
    fi
    env -u DISPLAY -u WAYLAND_DISPLAY HOME="$heim" XDG_CONFIG_HOME="$basis/config" XDG_DATA_HOME="$basis/data" \
        XDG_CACHE_HOME="$basis/cache" XDG_STATE_HOME="$basis/state" XDG_RUNTIME_DIR="$lauf" GTK_A11Y=none \
        GVFS_DISABLE_FUSE=1 FUNDUS_UPDATE_URL="http://$netz/neu.json" \
        LIBGL_ALWAYS_SOFTWARE=1 __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json \
        GSK_RENDERER=cairo FUNDUS_PRUEFUNG="$1" FUNDUS_BILDER="$bilder" G_DEBUG="${G_DEBUG:-}" \
        timeout 70 dbus-run-session -- mutter --headless --no-x11 --wayland-display fundus-0 \
        --virtual-monitor 1400x900 -- bash -c \
        'WAYLAND_DISPLAY=fundus-0 GDK_BACKEND=wayland "$0" "$@"; kill $PPID' \
        "$programm" "${art[@]}" "$basis/w" > "$bilder/$1.log" 2>&1 || true
    [[ -z $server ]] || kill "$server"
    # gvfs still writes for a moment while it quits
    rm -rf "$basis" "$lauf" 2>/dev/null || { sleep 1; rm -rf "$basis" "$lauf"; }
    echo "== $1"; grep -E '^(OK|FAIL|FERTIG|     )|panicked|CRITICAL|Gtk-WARNING|Adwaita-WARNING' "$bilder/$1.log"
}

[[ $# -gt 0 ]] || set -- maus tasten dialoge besonderes modell rest schmal zeit reiter dienst apps auswahl schiene \
    update neustart
for ablauf; do
    [[ $(jobs -rp | wc -l) -le $(($(nproc) / 4)) ]] || wait -n || true  # more of them overload the computer
    pruefe "$ablauf" &
done
wait
cd "$bilder"
fertig=$(grep -lE '^FERTIG' "${@/%/.log}" | wc -l) || true
if [[ $fertig -lt $# ]] || grep -H '^FAIL' "${@/%/.log}"; then echo "Not everything passed."; exit 1; fi
echo "All $(cat "${@/%/.log}" | grep -c '^OK') checks passed."
