# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import re
import sys
from collections import Counter, defaultdict
from ipaddress import ip_network

LINE = re.compile(r'^(\S+) .*?" (\d{3}) ')
REFUSED = {"400", "401", "403", "404", "405", "429"}
FEWEST_REQUESTS = 20
HIGHEST_SHARE = 0.5


def network_of(address: str) -> str:
    return str(ip_network(f"{address}/{48 if ':' in address else 24}", strict=False))


def suspicious_networks(lines) -> list[tuple[str, int, int]]:
    statuses = defaultdict(Counter)
    for line in lines:
        if match := LINE.match(line):
            address, status = match.groups()
            statuses[network_of(address)][status in REFUSED] += 1

    rows = [(it, count[True], count.total()) for it, count in statuses.items()]
    busy = [row for row in rows if row[2] >= FEWEST_REQUESTS]
    return sorted(row for row in busy if row[1] / row[2] > HIGHEST_SHARE)


if __name__ == "__main__":
    for network, refused, total in suspicious_networks(sys.stdin):
        print(network, f"{refused}/{total}")
