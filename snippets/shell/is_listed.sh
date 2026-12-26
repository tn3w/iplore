#!/bin/bash
# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

IFS=. read -r a b c d <<< "$1"
for zone in all.s5h.net bl.blocklist.de bl.fmb.la dnsbl.dronebl.org; do
    echo "$d.$c.$b.$a.$zone A"
done | xargs -P 4 -L 1 dig +short +time=2 +tries=1 | grep -q '^127\.0\.0\.'
