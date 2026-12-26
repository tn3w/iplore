# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import csv
import json
import sys
from bisect import bisect_right
from ipaddress import ip_address

from lists import read

TABLES = "https://iptoasn.com/data/ip2asn-{}.tsv.gz"
DROP = "https://www.spamhaus.org/drop/asndrop.json"

starts, rows = {}, {}
for family, version in (("v4", 4), ("v6", 6)):
    lines = read(TABLES.format(family)).splitlines()
    rows[version] = list(csv.reader(lines, delimiter="\t", quoting=csv.QUOTE_NONE))
    starts[version] = [int(ip_address(row[0])) for row in rows[version]]
criminal_asns = {json.loads(line).get("asn") for line in read(DROP).splitlines()}


def network(address: str) -> dict | None:
    parsed = ip_address(address)
    position = bisect_right(starts[parsed.version], int(parsed)) - 1
    _, _, asn, country, operator = rows[parsed.version][position]
    if asn == "0":
        return None
    is_criminal = int(asn) in criminal_asns
    return {
        "asn": int(asn),
        "operator": operator,
        "registered_in": country,
        "is_criminal": is_criminal,
    }


if __name__ == "__main__":
    print(network(sys.argv[1]))
