# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import csv
import json
import re
import sys
from collections import Counter, defaultdict
from ipaddress import ip_address, ip_network

from lists import read
from tables import table, write

GITHUB = "https://raw.githubusercontent.com"
TAGS = "https://bgp.tools/tags/{}.txt"
HOSTING = [
    f"{GITHUB}/brianhama/bad-asn-list/master/bad-asn-list.csv",
    f"{GITHUB}/O-X-L/risk-db-lists/main/asn/kind_hosting.txt",
    f"{GITHUB}/X4BNet/lists_vpn/main/input/datacenter/ASN.txt",
    TAGS.format("vpsh"),
]
PEERINGDB = "https://www.peeringdb.com/api/net?fields=asn,info_type"
ROUTES = "https://iptoasn.com/data/ip2asn-{}.tsv.gz"
COUNTRIES = "https://download.db-ip.com/free/dbip-country-lite-{}.csv.gz"
RANGES = {
    "hosting": f"{GITHUB}/X4BNet/lists_vpn/main/output/datacenter/ip{{}}.txt",
    "vpn": f"{GITHUB}/X4BNet/lists_vpn/main/output/vpn/ip{{}}.txt",
}


def asns(url):
    return {int(it) for it in re.findall(r"^(?:AS)?(\d+)", read(url), re.MULTILINE)}


def operator_kinds():
    votes = Counter(asn for url in HOSTING for asn in asns(url))
    peering = defaultdict(set)
    for row in json.loads(read(PEERINGDB))["data"]:
        peering[row["info_type"]].add(row["asn"])

    home, mobile = asns(TAGS.format("dsl")), asns(TAGS.format("mobile"))
    groups = {
        "business": asns(TAGS.format("corp")) | peering["Enterprise"],
        "home": home | peering["Cable/DSL/ISP"],
        "public": asns(TAGS.format("uni"))
        | asns(TAGS.format("gov"))
        | peering["Educational/Research"]
        | peering["Government"],
        "hosting": {asn for asn, count in votes.items() if count > 1}
        | asns(TAGS.format("cdn"))
        | (peering["Content"] - home - mobile),
        "mobile": mobile - home,
    }
    return {asn: kind for kind, group in groups.items() for asn in group}


def routes():
    kinds = operator_kinds()
    for family, version in (("v4", 4), ("v6", 6)):
        for line in read(ROUTES.format(family)).splitlines():
            start, end, asn, *_ = line.split("\t")
            if kind := kinds.get(int(asn)):
                yield version, ip_address(start), ip_address(end), kind


def ranges(kind):
    for version in (4, 6):
        for text in read(RANGES[kind].format(f"v{version}")).split():
            network = ip_network(text)
            yield version, network[0], network[-1], kind


def countries(month):
    for start, end, country in csv.reader(read(COUNTRIES.format(month)).splitlines()):
        first = ip_address(start)
        yield first.version, first, ip_address(end), country.replace("ZZ", "")


if __name__ == "__main__":
    write("sources_countries", [table(countries(sys.argv[1]))])
    write(
        "sources_kinds",
        [table(it) for it in (routes(), ranges("hosting"), ranges("vpn"))],
    )
