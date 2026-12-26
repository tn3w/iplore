# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import json
import sys
from functools import lru_cache
from ipaddress import ip_address
from pathlib import Path
from urllib.request import urlopen

DATA = Path(__file__).parents[1] / "data" / "hosting_asns.txt"
HOSTING_ASNS = set(map(int, DATA.read_text().split()))
RESOLVER = "https://dns.google/resolve?type=TXT&name="


@lru_cache(100_000)
def origin_asn(address: str) -> int | None:
    parsed = ip_address(address)
    reversed_address = parsed.reverse_pointer.rsplit(".", 2)[0]
    zone = "origin" if parsed.version == 4 else "origin6"

    url = f"{RESOLVER}{reversed_address}.{zone}.asn.cymru.com"
    with urlopen(url, timeout=3) as response:
        answers = json.load(response).get("Answer", [])
    texts = [answer["data"] for answer in answers if answer["type"] == 16]
    return int(texts[0].strip('"').split()[0]) if texts else None


def is_hosting(address: str) -> bool:
    return origin_asn(address) in HOSTING_ASNS


if __name__ == "__main__":
    print(origin_asn(sys.argv[1]), is_hosting(sys.argv[1]))
