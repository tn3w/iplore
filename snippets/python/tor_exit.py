# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import socket
import sys
from ipaddress import IPv4Address


def is_tor_exit(address: str) -> bool:
    reversed_address = IPv4Address(address).reverse_pointer.removesuffix(".in-addr.arpa")
    try:
        answer = socket.gethostbyname(f"{reversed_address}.dnsel.torproject.org.")
    except OSError:
        return False
    return answer == "127.0.0.2"


if __name__ == "__main__":
    print(is_tor_exit(sys.argv[1]))
