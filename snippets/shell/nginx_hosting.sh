#!/bin/bash
# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

set -euo pipefail

lists=https://raw.githubusercontent.com/X4BNet/lists_vpn/main/output/datacenter
networks=$(curl -fsSL --fail-early -w '\n' "$lists/ipv4.txt" "$lists/ipv6.txt" |
    sed -n "/./s/\$/ 1;/p")

printf 'geo $is_hosting {\n    default 0;\n%s\n}\n' "$networks" > "${1:-hosting.conf}"
