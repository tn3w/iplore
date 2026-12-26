# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import socket
import sys

CRAWLERS = {
    ".googlebot.com": "Google",
    ".google.com": "Google",
    ".search.msn.com": "Bing",
    ".applebot.apple.com": "Apple",
    ".crawl.yahoo.net": "Yahoo",
    ".yandex.com": "Yandex",
    ".yandex.net": "Yandex",
    ".yandex.ru": "Yandex",
    ".petalsearch.com": "Petal",
}


def crawler(address: str) -> str | None:
    try:
        name = socket.gethostbyaddr(address)[0]
        owner = next(CRAWLERS[end] for end in CRAWLERS if name.endswith(end))
        found = {entry[4][0] for entry in socket.getaddrinfo(name, None)}
    except (OSError, StopIteration):
        return None
    return owner if address in found else None


if __name__ == "__main__":
    print(crawler(sys.argv[1]))
