#!/bin/bash
# Tries out the finished archive on a bare system, in a container:
#   podman run --rm -v "$PWD:/fundus:ro" debian:13 /fundus/.github/archiv-pruefen.sh
# Installs the packages README.md names for this system, then goes the whole way: install, update with a broken download,
# update, go back, remove. The start is alt.tar.gz, the last published version. Without it, the archive updates itself.
set -euo pipefail
quelle=$(dirname "$(readlink -f "$0")")/..

if [[ ${1:-} != innen ]]; then
    . /etc/os-release
    echo "### $PRETTY_NAME"
    # the code under the heading of this system
    befehl=$(sed -n "/^#### ${NAME%% *}/,/^\`\`\`\$/p" "$quelle/README.md" | sed '1,/^```sh/d; /^```/d')
    case $ID in
        fedora) mehr='dbus-daemon weston python3' schalter='-y --setopt=install_weak_deps=False' ;;
        arch) mehr='dbus weston python' schalter=--noconfirm; pacman -Syu --noconfirm ;;
        ubuntu | debian) mehr='dbus weston python3' schalter='-y --no-install-recommends'; apt-get update -q ;;
        opensuse*) mehr='dbus-1-daemon weston python3' schalter='-y --no-recommends' ;;
    esac
    befehl=$(sed "1s/^sudo \([a-z]* [^ ]*\)/\1 $schalter/" <<< "$befehl")
    DEBIAN_FRONTEND=noninteractive bash -c "$befehl $mehr"

    export HOME=/tmp/heim XDG_RUNTIME_DIR=/tmp/lauf LANG=C.UTF-8
    export WAYLAND_DISPLAY=fundus-0 GDK_BACKEND=wayland GSK_RENDERER=cairo LIBGL_ALWAYS_SOFTWARE=1
    mkdir "$HOME"; mkdir -m 700 "$XDG_RUNTIME_DIR"
    weston --backend=headless --socket="$WAYLAND_DISPLAY" --idle-time=0 &> /tmp/weston.log &
    exec dbus-run-session -- "$0" innen
fi

cd "$HOME"
programm=$HOME/.local/bin/fundus vorher=$HOME/.local/bin/.fundus-vorher
netz=127.0.0.1:47813
export FUNDUS_UPDATE_URL=http://$netz/neu.json
set -E
trap 'echo "FAIL in line $LINENO: $BASH_COMMAND"' ERR
trap '[[ $? == 0 ]] || tail -n 30 fundus.log netz.log' EXIT

warte() { local i; for i in {1..200}; do ! "$@" &> /dev/null || return 0; sleep 0.1; done; echo "Waited in vain: $*"; exit 1; }
gleich() { [[ $(sha256sum < "$1") == "$(sha256sum < "$2")" ]]; }
fenster() { gdbus call --session -d de.aislop.Fundus -o /de/aislop/Fundus/window/1 -m org.gtk.Actions."$1" "${@:2}"; }
klick() { fenster Activate "$1" '[]' '{}' > /dev/null; }
starte() { "$programm" "$HOME" &>> fundus.log & pid=$!; warte fenster List; }

warte test -S "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY"
mkdir netz; python3 -m http.server -b "${netz%:*}" -d netz "${netz#*:}" &> netz.log &
mkdir neu; tar -xzf "$quelle"/fundus-*.tar.gz -C neu; neu=$HOME/neu/fundus/fundus
if [[ -e $quelle/alt.tar.gz ]]; then tar -xzf "$quelle/alt.tar.gz"; else cp -r neu/fundus .; fi
alt=$HOME/fundus/fundus
if gleich "$alt" "$neu"; then printf x >> "$alt"; fi  # the build is exact: same source code, same program
mkdir -p .config/fundus; echo '{"view": "list"}' > .config/fundus/einstellungen.json
fundus/install.sh --standard
gleich "$alt" "$programm"
echo 'OK   installed'

summe=$(sha256sum < "$quelle"/fundus-*.tar.gz)
printf '{"tag_name": "v99.0.0", "assets": [{"name": "fundus-%s.tar.gz", "size": 1, "digest": "sha256:%s",
    "browser_download_url": "http://%s/neu.tar.gz"}]}' "$(uname -m)" "${summe%% *}" "$netz" > netz/neu.json
echo half > netz/neu.tar.gz
starte
warte grep 99.0.0 .local/state/fundus-update.json
echo 'OK   finds a new version by itself'

klick update
warte grep 'GET /neu.tar.gz' netz.log
sleep 2
kill -0 "$pid"
gleich "$alt" "$programm" && [[ ! -e $vorher ]]
echo 'OK   a broken download changes nothing'
kill "$pid"; wait "$pid" || true

cat "$quelle"/fundus-*.tar.gz > netz/neu.tar.gz
starte
klick update
warte gleich "$neu" "/proc/$pid/exe"
gleich "$neu" "$programm" && gleich "$alt" "$vorher"
warte fenster List
echo 'OK   one click and the new version runs'

klick previous-version
warte gleich "$alt" "/proc/$pid/exe"
gleich "$alt" "$programm" && gleich "$neu" "$vorher"
warte fenster List
echo 'OK   goes back to the old version'

grep '"view": "list"' .config/fundus/einstellungen.json > /dev/null
[[ $(xdg-mime query default inode/directory) == de.aislop.Fundus.desktop ]]
echo 'OK   settings and choice of the file manager are kept'

neu/fundus/install.sh --entfernen
[[ ! -e $programm && ! -e $vorher ]]
kill "$pid"
echo "OK   removed. Everything works on this system."
