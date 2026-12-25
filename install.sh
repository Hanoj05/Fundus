#!/bin/bash
# Installiert oder aktualisiert Fundus für den aktuellen Benutzer (ohne root).
#   ./install.sh              bauen und installieren, auch für Updates
#   ./install.sh --standard   dasselbe, und Fundus ersetzt GNOME Dateien
#   ./install.sh --zurueck    GNOME Dateien ist wieder Standard, Fundus bleibt installiert
#   ./install.sh --entfernen  zurückstellen und Fundus entfernen
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"

id=de.aislop.Fundus
share=${XDG_DATA_HOME:-$HOME/.local/share}
start=$HOME/.local/bin/fundus
desktop=$share/applications/$id.desktop
icon=icons/hicolor/scalable/apps/$id.svg
# geht dem gleichnamigen Dienst von GNOME Dateien in /usr/share vor
dienst=$share/dbus-1/services/org.freedesktop.FileManager1.service

dienste_neu_lesen() {
    busctl --user --quiet call org.freedesktop.DBus /org/freedesktop/DBus org.freedesktop.DBus ReloadConfig
}

# Tauscht im Dock $1 gegen $2, an derselben Stelle
dock() {
    local apps; apps=$(gsettings get org.gnome.shell favorite-apps 2>/dev/null) || return 0
    [[ $apps == *"'$2'"* ]] || gsettings set org.gnome.shell favorite-apps "${apps/"'$1'"/"'$2'"}"
}

# Gibt alle Dateitypen von Fundus, die bisher $1 öffnet, an $2; was mit anderen Apps aufgeht, bleibt
typen_umstellen() {
    local typ typen=()
    for typ in $(sed -n 's/^MimeType=//p' "data/$id.desktop" | tr ';' ' '); do
        [[ $(xdg-mime query default "$typ") != "$1" ]] || typen+=("$typ")
    done
    [[ ${#typen[@]} -eq 0 ]] || xdg-mime default "$2" "${typen[@]}"
}

zurueck() {
    typen_umstellen "$id.desktop" org.gnome.Nautilus.desktop
    dock "$id.desktop" org.gnome.Nautilus.desktop
    rm -f "$dienst"
    dienste_neu_lesen
}

case ${1:-} in ''|--standard|--zurueck|--entfernen) ;; *) sed -n '2,6s/^# *//p' "$0"; exit 1 ;; esac

if [[ ${1:-} == --zurueck ]]; then
    zurueck
    echo "Ordner und Archive öffnen sich wieder in GNOME Dateien."
    exit
fi

if [[ ${1:-} == --entfernen ]]; then
    zurueck
    rm -f "$start" "$desktop" "$share/$icon"
    update-desktop-database -q "$share/applications" 2>/dev/null || true
    echo "Fundus ist entfernt. Einstellungen liegen noch in ~/.config/fundus."
    exit
fi

./bauen.sh
if ldd target/release/fundus | grep 'not found'; then echo "Diese Bibliotheken fehlen."; exit 1; fi
install -D target/release/fundus "$start"
install -Dm644 "data/$icon" "$share/$icon"
mkdir -p "$(dirname "$desktop")"
# ohne Anführungszeichen um den Pfad: xdg-mime übergeht den Eintrag sonst
sed "s|@START@|$start|" "data/$id.desktop" > "$desktop"
update-desktop-database -q "$share/applications" 2>/dev/null || true
echo "Fertig. „Fundus“ steht jetzt in der App-Übersicht."
if [[ ${1:-} == --standard ]]; then
    mkdir -p "$(dirname "$dienst")"
    printf '[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec="%s" --gapplication-service\n' "$start" > "$dienst"
    dienste_neu_lesen
    xdg-mime default "$id.desktop" inode/directory
    typen_umstellen org.gnome.Nautilus.desktop "$id.desktop"
    dock org.gnome.Nautilus.desktop "$id.desktop"
    echo "Ordner, Archive und „Im Ordner anzeigen“ öffnen sich jetzt in Fundus. Zurück: ./install.sh --zurueck"
elif [[ ! -e $dienst ]]; then
    echo "GNOME Dateien damit ersetzen: ./install.sh --standard"
fi
if pgrep -u "$UID" -x fundus > /dev/null; then
    echo "Fundus läuft noch in der alten Fassung: alle Fundus-Fenster schließen und neu öffnen."
fi
