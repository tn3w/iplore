#!/bin/bash
# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

set -euo pipefail

source=https://ip.tn3w.dev/downloads/rdns/v4
# 223 first bytes without 10 and 127, each with every second byte
networks_listed=221
files_listed=256
files_per_pause=450
output=$(realpath "$1")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

download() {
    local url_end=$1 file_end=$2
    sed "s|.*|url = \"$source/&$url_end\"\noutput = \"&$file_end\"|" |
        curl -fsS --retry 5 --create-dirs --parallel --parallel-max 32 --fail-early -K -
}

list_files_with_names() {
    local file='<a href="([0-9]+\.tsv\.zst)"' more_than_nine_bytes='[0-9]{2,}'
    sed -nE "s|^$file.* $more_than_nine_bytes\r?$|$1/\1|p" "$1.html" | sort -t / -k 2n
}

cd "$work"
curl -fsS --retry 5 "$source/" |
    grep -oE 'href="[0-9]+' | cut -d '"' -f 2 | sort -n > networks
download / .html < networks
# an empty or changed listing would publish a part of the names as all of them
[ "$(wc -l < networks)" -eq "$networks_listed" ]
while read -r network; do
    [ "$(grep -cE 'href="[0-9]+\.tsv\.zst"' "$network.html")" -eq "$files_listed" ]
    list_files_with_names "$network"
done < networks > files

split -l "$files_per_pause" files batch.
for batch in batch.*; do
    download "" "" < "$batch"
    sleep 10
done
xargs cat < files > "$output"
