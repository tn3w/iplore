#!/bin/bash
# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

set -euo pipefail

ipv4=$(curl -fsSL https://www.cloudflare.com/ips-v4 | paste -sd ,)
ipv6=$(curl -fsSL https://www.cloudflare.com/ips-v6 | paste -sd ,)

nft -f - <<EOF
table inet only_cloudflare
delete table inet only_cloudflare
table inet only_cloudflare {
    chain input {
        type filter hook input priority -5
        iif lo accept
        ip saddr { $ipv4 } accept
        ip6 saddr { $ipv6 } accept
        tcp dport { 80, 443 } drop
        udp dport 443 drop
    }
}
EOF
