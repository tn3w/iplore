#!/bin/bash
set -euo pipefail

list=https://raw.githubusercontent.com/X4BNet/lists_vpn/main/output/datacenter/ipv4.txt
networks=$(curl -fsSL "$list" | sed 's/$/ 1;/')

printf 'geo $is_hosting {\n    default 0;\n%s\n}\n' "$networks" > "${1:-hosting.conf}"
