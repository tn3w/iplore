# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import json
import sys
from urllib.parse import urlencode
from urllib.request import urlopen

API = "https://api.stopforumspam.org/api?json&"
MOST_AT_ONCE = 15


def confidences(addresses: list[str]) -> dict[str, float]:
    found = {}
    for start in range(0, len(addresses), MOST_AT_ONCE):
        some = addresses[start : start + MOST_AT_ONCE]
        with urlopen(API + urlencode({"ip[]": some}, doseq=True), timeout=10) as response:
            answers = json.load(response)["ip"]
        found |= {it["value"]: it.get("confidence", 0) for it in answers}
    return found


if __name__ == "__main__":
    print(confidences(sys.argv[1:]))
