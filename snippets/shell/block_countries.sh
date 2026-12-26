#!/bin/bash
# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

set -euo pipefail

networks() {
    for country in "${@:2}"; do
        curl -fsSL "https://www.ipdeny.com/$1/$country-aggregated.zone" ||
            echo "no $1 for $country" >&2
    done | paste -sd ,
}

ipv4=$(networks ipblocks/data/aggregated "$@")
ipv6=$(networks ipv6/ipaddresses/aggregated "$@")

nft -f - <<EOF
table inet countries
delete table inet countries
table inet countries {
    set ipv4 {
        type ipv4_addr
        flags interval
        auto-merge
        elements = { $ipv4 }
    }
    set ipv6 {
        type ipv6_addr
        flags interval
        auto-merge
        elements = { $ipv6 }
    }
    chain input {
        type filter hook input priority -10
        ct state established,related accept
        ip saddr @ipv4 drop
        ip6 saddr @ipv6 drop
    }
}
EOF
