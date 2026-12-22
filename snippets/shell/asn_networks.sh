#!/bin/bash
set -euo pipefail

url=https://stat.ripe.net/data/announced-prefixes/data.json
for asn in "$@"; do
    curl -fsSL "$url?resource=AS${asn#AS}&sourceapp=asn-networks" |
        jq -r '.data.prefixes[].prefix'
done | sort -u
