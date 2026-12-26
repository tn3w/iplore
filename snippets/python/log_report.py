# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import re
import sys
from collections import Counter

import block_list
import ip2asn
import offline

ADDRESS = re.compile(r"^[0-9a-fA-F.:]+(?= )", re.MULTILINE)


def report(log: str, most: int = 20) -> list[tuple]:
    requests = Counter(ADDRESS.findall(log)).most_common(most)
    return [
        (
            count,
            address,
            block_list.decide(address),
            offline.kind(address) or "-",
            offline.country(address) or "-",
            (ip2asn.network(address) or {}).get("operator", "-"),
        )
        for address, count in requests
    ]


if __name__ == "__main__":
    for row in report(sys.stdin.read()):
        print(*row, sep="\t")
