# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import lzma
import sys
from bisect import bisect_right
from functools import cache
from ipaddress import ip_address
from pathlib import Path

DATA = Path(__file__).parents[1] / "data"


@cache
def load(name: str) -> dict[int, tuple[list[int], list[str]]]:
    versions = {4: ([], []), 6: ([], [])}
    with lzma.open(DATA / f"{name}.tsv.xz", "rt") as lines:
        for line in lines:
            address, label = line.rstrip("\n").split("\t")
            parsed = ip_address(address)
            starts, labels = versions[parsed.version]
            starts.append(int(parsed))
            labels.append(label)
    return versions


def find(name: str, address: str) -> str | None:
    parsed = ip_address(address)
    starts, labels = load(name)[parsed.version]
    return labels[bisect_right(starts, int(parsed)) - 1] or None


def kind(address: str, made_from: str = "sources") -> str | None:
    return find(f"{made_from}_kinds", address)


def country(address: str, made_from: str = "sources") -> str | None:
    return find(f"{made_from}_countries", address)


if __name__ == "__main__":
    for made_from in ("sources", "iplore"):
        print(made_from, kind(sys.argv[1], made_from), country(sys.argv[1], made_from))
