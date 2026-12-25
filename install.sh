#!/bin/bash
# Installiert oder aktualisiert Fundus für den aktuellen Benutzer (ohne root).
#   ./install.sh              bauen und installieren, auch für Updates
#   ./install.sh --standard   dasselbe, und Fundus ersetzt GNOME Dateien, unter KDE Dolphin
#   ./install.sh --zurueck    der alte Dateiexplorer ist wieder Standard, Fundus bleibt installiert
#   ./install.sh --entfernen  zurückstellen und Fundus entfernen
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"

id=de.aislop.Fundus
case ${XDG_CURRENT_DESKTOP:-} in
    *KDE*) umgebung=kde alt=org.kde.dolphin.desktop alt_name=Dolphin ;;
    *) umgebung=gnome alt=org.gnome.Nautilus.desktop alt_name='GNOME Dateien' ;;
esac
share=${XDG_DATA_HOME:-$HOME/.local/share}
start=$HOME/.local/bin/fundus
desktop=$share/applications/$id.desktop
icon=icons/hicolor/scalable/apps/$id.svg
# geht dem Dienst von GNOME Dateien oder Dolphin in /usr/share vor
dienst=$share/dbus-1/services/org.freedesktop.FileManager1.service
# Fenster zum Öffnen und Speichern in anderen Apps
auswahl=$share/dbus-1/services/org.freedesktop.impl.portal.desktop.fundus.service
portal=$share/xdg-desktop-portal/portals/fundus.portal
portalwahl=${XDG_CONFIG_HOME:-$HOME/.config}/xdg-desktop-portal/$umgebung-portals.conf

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

portal_an() {
    install -Dm644 data/fundus.portal "$portal"
    printf '[D-BUS Service]\nName=org.freedesktop.impl.portal.desktop.fundus\nExec="%s" --auswahl\n' "$start" > "$auswahl"
    if [[ -e $portalwahl ]] && ! grep -q '^# von Fundus' "$portalwahl"; then
        echo "$portalwahl gibt es schon, die Fenster zum Öffnen und Speichern bleiben deshalb, wie sie sind."
        return
    fi
    mkdir -p "$(dirname "$portalwahl")"
    # die eigene Datei ersetzt die des Systems ganz, deshalb deren Inhalt mitnehmen
    { echo '# von Fundus, siehe install.sh'; cat "/usr/share/xdg-desktop-portal/$umgebung-portals.conf"
      echo "org.freedesktop.impl.portal.FileChooser=fundus;$umgebung;gtk;"; } > "$portalwahl"
}

portal_aus() {
    if grep -qs '^# von Fundus' "$portalwahl"; then rm "$portalwahl"; fi
    rm -f "$auswahl" "$portal"
}

zurueck() {
    typen_umstellen "$id.desktop" "$alt"
    dock "$id.desktop" "$alt"
    rm -f "$dienst"
    portal_aus
    dienste_neu_lesen
    systemctl --user try-restart xdg-desktop-portal
}

case ${1:-} in ''|--standard|--zurueck|--entfernen) ;; *) sed -n '2,6s/^# *//p' "$0"; exit 1 ;; esac

if [[ ${1:-} == --zurueck ]]; then
    zurueck
    echo "$alt_name ist wieder für alles zuständig."
    exit
fi

if [[ ${1:-} == --entfernen ]]; then
    zurueck
    rm -f "$start" "$desktop" "$share/$icon"
    update-desktop-database -q "$share/applications" 2>/dev/null || true
    echo "Fundus ist entfernt. Einstellungen liegen noch in ~/.config/fundus."
    exit
fi

# vor der ersten Änderung prüfen, sonst bliebe das System halb umgestellt
if [[ ${1:-} == --standard && ! -e /usr/share/xdg-desktop-portal/$umgebung-portals.conf ]]; then
    echo "--standard geht nur unter GNOME und KDE Plasma. Ohne --standard lässt sich Fundus trotzdem installieren."
    exit 1
fi

./bauen.sh
if ldd target/release/fundus | grep 'not found'; then echo "Diese Bibliotheken fehlen."; exit 1; fi
install -D target/release/fundus "$start"
install -Dm644 "data/$icon" "$share/$icon"
# neuer als ein vorhandener icon-theme.cache, sonst gilt der weiter und kennt das Logo nicht
touch "$share/icons/hicolor"
mkdir -p "$(dirname "$desktop")"
# ohne Anführungszeichen um den Pfad: xdg-mime übergeht den Eintrag sonst
sed "s|@START@|$start|" "data/$id.desktop" > "$desktop"
update-desktop-database -q "$share/applications" 2>/dev/null || true
echo "Fertig. „Fundus“ steht jetzt in der App-Übersicht."
if [[ ${1:-} == --standard ]]; then
    mkdir -p "$(dirname "$dienst")"
    printf '[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec="%s" --gapplication-service\n' "$start" > "$dienst"
    portal_an
    dienste_neu_lesen
    systemctl --user try-restart xdg-desktop-portal
    xdg-mime default "$id.desktop" inode/directory
    typen_umstellen "$alt" "$id.desktop"
    dock "$alt" "$id.desktop"
    echo "Fundus ersetzt jetzt $alt_name, auch beim Öffnen und Speichern in anderen Apps."
    echo "Zurück: ./install.sh --zurueck"
elif [[ ! -e $dienst ]]; then
    echo "$alt_name damit ersetzen: ./install.sh --standard"
fi
if busctl --user status "$id" &> /dev/null; then
    offen=$(busctl --user --list tree "$id" | grep -c '/window/') || true
    echo "Fundus läuft noch in der alten Fassung, Fenster offen: $offen (auch auf anderen Arbeitsflächen)."
    echo "Die neue kommt erst, wenn alle geschlossen sind und Fundus neu startet."
fi
