#!/bin/bash
# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

set -euo pipefail

lists=$(curl -fsSL --fail-early -w '\n' \
    https://www.spamhaus.org/drop/drop.txt \
    https://www.spamhaus.org/drop/dropv6.txt \
    https://lists.blocklist.de/lists/all.txt \
    https://cinsscore.com/list/ci-badguys.txt \
    https://blocklist.greensnow.co/greensnow.txt \
    https://raw.githubusercontent.com/stamparm/ipsum/master/levels/3.txt)
ipv4=$(grep -oE '^[0-9]+(\.[0-9]+){3}(/[0-9]+)?' <<< "$lists" | sort -u | paste -sd ,)
ipv6=$(grep -oiE '^[0-9a-f]+:[0-9a-f:]+(/[0-9]+)?' <<< "$lists" | sort -u | paste -sd ,)

nft -f - <<EOF
table inet blocklist
delete table inet blocklist
table inet blocklist {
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
