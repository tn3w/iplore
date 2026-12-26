# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import lzma
from collections import defaultdict
from ipaddress import IPv4Address, IPv6Address
from pathlib import Path

DATA = Path(__file__).parents[1] / "data"
ADDRESS = {4: IPv4Address, 6: IPv6Address}
BITS = {4: 32, 6: 128}
SMALLEST = {4: 24, 6: 48}


def table(rows):
    changes = {4: {}, 6: {}}
    for version, start, end, label in rows:
        block = BITS[version] - SMALLEST[version]
        first, last = -(-int(start) >> block), int(end) + 1 >> block
        if first < last:
            changes[version][first] = (last, label)
    return changes


def flatten(layers, version):
    events = defaultdict(list)
    for level, layer in enumerate(layers):
        for first, (last, label) in layer[version].items():
            events[first].append((level, label))
            events[last].append((level, None))

    current, previous = [[] for _ in layers], None
    for position in sorted(events):
        for level, label in sorted(events[position], key=lambda it: it[1] is not None):
            current[level] = [label] if label is not None else []
        top = next((it[0] for it in reversed(current) if it), "")
        if top != previous:
            yield position << BITS[version] - SMALLEST[version], top
            previous = top


def write(name, layers):
    lines = ["0.0.0.0\t", "::\t"]
    for version in (4, 6):
        rows = flatten(layers, version)
        rows = [row for row in rows if 0 < row[0] < 1 << BITS[version]]
        lines += [f"{ADDRESS[version](start)}\t{label}" for start, label in rows]
    content = "\n".join(lines).encode()
    (DATA / f"{name}.tsv.xz").write_bytes(lzma.compress(content, preset=9))
