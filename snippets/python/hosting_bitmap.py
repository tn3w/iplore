# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import sys
import zlib
from ipaddress import IPv4Address
from pathlib import Path

DATA = Path(__file__).parents[1] / "data" / "hosting_16.zlib"
BITMAP = zlib.decompress(DATA.read_bytes())


def is_hosting(address: str) -> bool:
    block = int(IPv4Address(address)) >> 16
    return bool(BITMAP[block >> 3] >> (block & 7) & 1)


if __name__ == "__main__":
    print(is_hosting(sys.argv[1]))
