#!/bin/bash
# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

address=${1:-$(curl -4fsS https://ip.tn3w.dev/ip)}
IFS=. read -r a b c d <<< "$address"
for zone in all.s5h.net bl.blocklist.de bl.fmb.la bl.spamcop.net dnsbl.dronebl.org \
    dnsbl-1.uceprotect.net psbl.surriel.com rbl.interserver.net; do
    dig +short +time=2 +tries=1 "$d.$c.$b.$a.$zone" | grep -q '^127\.0\.0\.' &&
        echo "$address is on $zone"
done
exit 0
