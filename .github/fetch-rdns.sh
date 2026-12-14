#!/bin/bash
set -euo pipefail

source=https://ip.tn3w.dev/downloads/rdns/v4
output=$(realpath "$1")
blocks=$(mktemp -d)
trap 'rm -rf "$blocks"' EXIT

cd "$blocks"
curl -fsS --retry 5 "$source/files.txt" -o files.txt
sed "s|.*|url = \"$source/&\"\noutput = \"&\"|" files.txt |
    curl -fsS --retry 5 --create-dirs --parallel --parallel-max 32 --fail-early --config -
xargs cat < files.txt > "$output"
