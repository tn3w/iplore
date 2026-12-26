# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import json
import sys
from urllib.request import urlopen

API = "https://ip.tn3w.dev/lookup/{}?fields=abuse,network.asn,place.country.code"


def lookup(address: str) -> dict:
    with urlopen(API.format(address), timeout=5) as response:
        return json.load(response)


if __name__ == "__main__":
    print(lookup(sys.argv[1]))
