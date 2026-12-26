#!/bin/bash
# Publishes a new version: ./veroeffentlichen.sh 2.1.0
# Raises the version number and pushes everything that is committed. GitHub does the rest: it builds the program, tries it
# out on all systems and publishes it, see .github/workflows/release.yml. If something fails there, nobody gets the new
# version: fix it, commit and push again.
set -euo pipefail
cd "$(dirname "$(readlink -f "$0")")"
alt=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
neu=${1:-}
hoechste=$(printf '%s\n' "$alt" "$neu" | sort -V | tail -n 1)
if [[ ! $neu =~ ^[0-9]+\.[0-9]+\.[0-9]+$ || $neu == "$alt" || $hoechste != "$neu" ]]; then
    echo "Name a version above $alt, like this: ./veroeffentlichen.sh 2.1.0"
    exit 1
fi
if [[ $(git branch --show-current) != main || -n $(git status --porcelain) ]]; then
    echo 'First commit everything on the branch main.'
    exit 1
fi
git pull --ff-only
sed -i "s/^version = .*/version = \"$neu\"/" Cargo.toml
sed -i "/^name = \"fundus\"/{n;s/.*/version = \"$neu\"/}" Cargo.lock
git commit -qm "Version $neu" Cargo.toml Cargo.lock
git push origin main
echo "In about 15 minutes, Fundus $neu is out. Watch it here: https://github.com/Hanoj05/Fundus/actions"
