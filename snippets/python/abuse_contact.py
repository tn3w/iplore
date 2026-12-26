# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import json
import sys
from functools import lru_cache
from ipaddress import ip_address
from urllib.request import urlopen


def contacts(entities: list[dict]) -> list[str]:
    found = []
    for entity in entities:
        found += contacts(entity.get("entities", []))
        if "abuse" in entity.get("roles", []):
            fields = entity.get("vcardArray", ["vcard", []])[1]
            found += [field[3] for field in fields if field[0] == "email"]
    return found


@lru_cache(10_000)
def abuse_contact(address: str) -> str | None:
    url = f"https://rdap.arin.net/registry/ip/{ip_address(address)}"
    with urlopen(url, timeout=10) as response:
        found = contacts(json.load(response).get("entities", []))
    return found[0] if found else None


if __name__ == "__main__":
    print(abuse_contact(sys.argv[1]))
