# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import socket
import sys
from concurrent.futures import ThreadPoolExecutor
from ipaddress import ip_address

ZONES = [
    "all.s5h.net",
    "bl.blocklist.de",
    "bl.fmb.la",
    "bl.spamcop.net",
    "dnsbl-1.uceprotect.net",
    "dnsbl.dronebl.org",
    "rbl.interserver.net",
]
pool = ThreadPoolExecutor(64)


def is_listed(name: str) -> bool:
    try:
        answer = socket.gethostbyname(name)
    except OSError:
        return False
    return answer.startswith("127.0.0.")


def decide(address: str) -> str:
    reversed_address = ip_address(address).reverse_pointer.rsplit(".", 2)[0]
    votes = sum(pool.map(is_listed, [f"{reversed_address}.{zone}." for zone in ZONES]))
    return ["allow", "challenge", "block"][min(votes, 2)]


if __name__ == "__main__":
    print(decide(sys.argv[1]))
