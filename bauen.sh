#!/bin/bash
# Baut oder prüft Fundus im Container: ./bauen.sh [cargo-Argumente], ohne Argumente „build --release“
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"
# je Fedora-Version ein eigenes Image, damit die Bibliotheken nach einem Systemsprung wieder passen
version=$(. /etc/os-release && echo "$VERSION_ID")
podman image exists "fundus-bau:$version" || podman build --build-arg VERSION="$version" -t "fundus-bau:$version" .
exec podman run --rm --security-opt label=disable -v "$PWD:/bau" -v fundus-cargo:/root/.cargo/registry -w /bau \
    "fundus-bau:$version" cargo ${@:-build --release}
