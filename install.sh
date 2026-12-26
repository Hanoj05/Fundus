#!/bin/bash
# Installs or updates Fundus for the current user, without root. Takes the ready-made program next to this script;
# in the source code there is none, so it builds Fundus first.
#   ./install.sh              install, also for updates
#   ./install.sh --standard   the same, and Fundus replaces your file manager
#   ./install.sh --zurueck    your old file manager is the default again, Fundus stays installed
#   ./install.sh --entfernen  the same, and Fundus is removed
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"

id=de.aislop.Fundus
share=${XDG_DATA_HOME:-$HOME/.local/share}
start=$HOME/.local/bin/fundus
vorher=$HOME/.local/bin/.fundus-vorher  # the version before, src/update.rs brings it back
desktop=$share/applications/$id.desktop
icon=icons/hicolor/scalable/apps/$id.svg
typen=$(sed -n 's/^MimeType=//p' "data/$id.desktop" | tr ';' ' ')
# takes precedence over the service of the old file manager in /usr/share
dienst=$share/dbus-1/services/org.freedesktop.FileManager1.service
# open and save dialogs in other apps
auswahl=$share/dbus-1/services/org.freedesktop.impl.portal.desktop.fundus.service
portal=$share/xdg-desktop-portal/portals/fundus.portal
portalwahl=${XDG_CONFIG_HOME:-$HOME/.config}/xdg-desktop-portal

dienste_neu_lesen() {
    { gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus \
        --method org.freedesktop.DBus.ReloadConfig > /dev/null &&
        systemctl --user try-restart xdg-desktop-portal; } 2> /dev/null ||
        echo 'Other apps only notice the change after your next login.'
}

# Replaces $1 with $2 in the GNOME dock, in the same place
dock() {
    local apps; apps=$(gsettings get org.gnome.shell favorite-apps 2>/dev/null) || return 0
    [[ $apps == *"'$2'"* ]] || gsettings set org.gnome.shell favorite-apps "${apps/"'$1'"/"'$2'"}"
}

# Hands the file types that $1 opens now to $2, if $2 can open them; what opens in other apps stays that way
typen_umstellen() {
    local typ liste=()
    for typ in $typen; do
        if [[ $(xdg-mime query default "$typ") == "$1" && $(gio mime "$typ") == *"$2"* ]]; then liste+=("$typ"); fi
    done
    [[ ${#liste[@]} -eq 0 ]] || xdg-mime default "$2" "${liste[@]}"
}

portal_an() {
    local desktops orte ordner name datei
    install -Dm644 data/fundus.portal "$portal"
    printf '[D-BUS Service]\nName=org.freedesktop.impl.portal.desktop.fundus\nExec="%s" --auswahl\n' "$start" > "$auswahl"
    # the first file found decides which app shows the dialogs, same order as in "man portals.conf"
    desktops=${XDG_CURRENT_DESKTOP:-}
    IFS=: read -ra desktops <<< "${desktops,,}"
    orte=${XDG_CONFIG_DIRS:-/etc/xdg}:/etc:$share:${XDG_DATA_DIRS:-/usr/local/share}:/usr/share
    IFS=: read -ra orte <<< "$orte"
    for ordner in "$portalwahl" "${orte[@]/%//xdg-desktop-portal}"; do
        for name in "${desktops[@]/%/-}" ''; do
            datei=$ordner/${name}portals.conf
            [[ ! -e $datei ]] || grep -q '^# von Fundus' "$datei" || break 2
        done
        datei=
    done
    if [[ $datei == "$portalwahl"/* ]]; then
        echo "The open and save dialogs stay as they are, because you have your own $datei."
        echo 'To get them from Fundus, add this line there: org.freedesktop.impl.portal.FileChooser=fundus'
        return
    fi
    mkdir -p "$portalwahl"
    # the new file replaces the old one completely, so it takes over the content
    { echo '# von Fundus, siehe install.sh'; if [[ -n $datei ]]; then cat "$datei"; else echo '[preferred]'; fi
      echo 'org.freedesktop.impl.portal.FileChooser=fundus;gtk;'; } > "$portalwahl/${desktops:+$desktops-}portals.conf"
}

portal_aus() {
    local datei
    for datei in "$portalwahl"/*portals.conf; do
        if grep -qs '^# von Fundus' "$datei"; then rm "$datei"; fi
    done
    rm -f "$auswahl" "$portal"
}

zurueck() {
    typen_umstellen "$id.desktop" "$alt"
    dock "$id.desktop" "$alt"
    rm -f "$dienst"
    portal_aus
    dienste_neu_lesen
}

case ${1:-} in ''|--standard|--zurueck|--entfernen) ;; *) sed -n '2,7s/^# *//p' "$0"; exit 1 ;; esac

if [[ -n ${1:-} ]]; then
    # the replaced file manager is noted in $dienst; Fundus did not do that while it only knew GNOME Files
    alt=$(sed -n 's/^# replaces //p' "$dienst" 2>/dev/null) || true
    [[ -n $alt ]] || alt=$(xdg-mime query default inode/directory)
    [[ -n $alt && $alt != "$id.desktop" ]] || alt=org.gnome.Nautilus.desktop
fi

if [[ ${1:-} == --zurueck ]]; then
    zurueck
    echo 'Your old file manager is the default again.'
    exit
fi

if [[ ${1:-} == --entfernen ]]; then
    zurueck
    rm -f "$start" "$vorher" "$desktop" "$share/$icon"
    update-desktop-database -q "$share/applications" 2>/dev/null || true
    echo 'Fundus is removed. Its settings are still in ~/.config/fundus.'
    exit
fi

programm=./fundus
if [[ ! -f $programm ]]; then ./bauen.sh; programm=target/release/fundus; fi
if ldd -r "$programm" 2>&1 | grep -E 'not found|undefined symbol'; then
    echo 'These libraries are missing or too old, see https://github.com/Hanoj05/Fundus#installing'
    exit 1
fi
# an invisible trial start with empty settings, before anything is replaced
if [[ -n ${WAYLAND_DISPLAY:-}${DISPLAY:-} ]] && ! timeout 30 "$programm" --probe; then
    echo 'This version does not start on your system, so nothing was changed.'
    exit 1
fi

# desktops without fixed defaults would pick Fundus just because it is new, so note who opens what now
declare -A bisher=()
[[ -e $desktop ]] || for typ in $typen; do bisher[$typ]=$(xdg-mime query default "$typ"); done
if [[ ! -e $start || $(sha256sum < "$programm") != "$(sha256sum < "$start")" ]]; then
    install -D "$programm" "$start.neu"
    [[ ! -e $start ]] || ln -f "$start" "$vorher"
    mv -f "$start.neu" "$start"  # in one step, so that there is always a complete program
fi
install -Dm644 "data/$icon" "$share/$icon"
# newer than an existing icon-theme.cache, otherwise that one still counts and does not know the logo
touch "$share/icons/hicolor"
mkdir -p "$(dirname "$desktop")"
# no quotes around the path: xdg-mime would skip the entry
sed "s|@START@|$start|" "data/$id.desktop" > "$desktop"
update-desktop-database -q "$share/applications" 2>/dev/null || true
for typ in "${!bisher[@]}"; do
    app=${bisher[$typ]}
    [[ -z $app || $(xdg-mime query default "$typ") == "$app" ]] || xdg-mime default "$app" "$typ"
done
echo 'Done. You find Fundus among your apps.'
if [[ ${1:-} == --standard ]]; then
    mkdir -p "$(dirname "$dienst")"
    printf '# replaces %s\n[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec="%s" --gapplication-service\n' \
        "$alt" "$start" > "$dienst"
    portal_an
    dienste_neu_lesen
    xdg-mime default "$id.desktop" inode/directory
    typen_umstellen "$alt" "$id.desktop"
    dock "$alt" "$id.desktop"
    echo 'Fundus is your file manager now. To go back: ./install.sh --zurueck'
elif [[ ! -e $dienst ]]; then
    echo 'To make it your file manager: ./install.sh --standard'
fi
if busctl --user status "$id" &> /dev/null; then
    offen=$(busctl --user --list tree "$id" | grep -c '/window/') || true
    echo "Fundus keeps running as before, open windows: $offen (also on other workspaces)."
    echo 'To switch to this version, click the restart notice in its sidebar or close all windows and open it again.'
fi
