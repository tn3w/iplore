#!/bin/bash
set -euo pipefail

networks=$(curl -fsSL --fail-early \
    https://www.spamhaus.org/drop/drop.txt \
    https://cinsscore.com/list/ci-badguys.txt \
    https://blocklist.greensnow.co/greensnow.txt \
    https://raw.githubusercontent.com/stamparm/ipsum/master/levels/5.txt |
    grep -oE '^[0-9]+(\.[0-9]+){3}(/[0-9]+)?' | sort -u | paste -sd ,)

nft -f - <<EOF
table inet blocklist
delete table inet blocklist
table inet blocklist {
    set networks {
        type ipv4_addr
        flags interval
        auto-merge
        elements = { $networks }
    }
    chain input {
        type filter hook input priority -10
        ct state established,related accept
        ip saddr @networks drop
    }
}
EOF
