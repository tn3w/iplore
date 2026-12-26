# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import sys

from lists import Networks

LISTS = "https://raw.githubusercontent.com/X4BNet/lists_vpn/main/output/datacenter"
hosting = Networks([f"{LISTS}/ipv4.txt", f"{LISTS}/ipv6.txt"])


def is_hosting(address: str) -> bool:
    return address in hosting


if __name__ == "__main__":
    print(is_hosting(sys.argv[1]))
