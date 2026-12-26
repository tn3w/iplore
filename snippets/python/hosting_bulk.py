# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import socket
import sys
from pathlib import Path

DATA = Path(__file__).parents[1] / "data" / "hosting_asns.txt"
HOSTING_ASNS = set(DATA.read_text().split())


def hosting_addresses(addresses: list[str]) -> set[str]:
    question = "\n".join(["begin", *addresses, "end", ""])
    with socket.create_connection(("whois.cymru.com", 43), timeout=30) as connection:
        connection.sendall(question.encode())
        lines = connection.makefile(encoding="utf-8", errors="replace").readlines()

    rows = [[field.strip() for field in line.split("|")] for line in lines[1:]]
    return {row[1] for row in rows if row[0].split(" ")[0] in HOSTING_ASNS}


if __name__ == "__main__":
    print(*sorted(hosting_addresses(sys.stdin.read().split())), sep="\n")
