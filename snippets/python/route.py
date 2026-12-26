# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import json
import sys
from urllib.request import urlopen

RIPESTAT = "https://stat.ripe.net/data/{}/data.json?sourceapp=ip-snippets&resource={}"


def ask(question: str, resource: str) -> dict:
    with urlopen(RIPESTAT.format(question, resource), timeout=10) as response:
        return json.load(response)["data"]


def route(address: str) -> dict | None:
    found = ask("network-info", address)
    if not found["asns"]:
        return None
    asn, prefix = found["asns"][0], found["prefix"]
    status = ask("rpki-validation", f"{asn}&prefix={prefix}")["status"]
    return {"asn": int(asn), "prefix": prefix, "rpki": status}


if __name__ == "__main__":
    print(route(sys.argv[1]))
