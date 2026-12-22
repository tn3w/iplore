import lzma
import sys
from ipaddress import IPv4Address
from pathlib import Path

DATA = Path(__file__).parents[1] / "data"


def load(name: str) -> tuple[list[str], bytes]:
    labels, _, table = lzma.decompress((DATA / name).read_bytes()).partition(b"\n")
    return labels.decode().split(","), table


KINDS = load("kinds_24.xz")
COUNTRIES = load("countries_24.xz")


def find(source: tuple[list[str], bytes], address: str) -> str | None:
    labels, table = source
    block = int(IPv4Address(address)) >> 8
    return labels[table[block]] or None if block < len(table) else None


def kind(address: str) -> str | None:
    return find(KINDS, address)


def country(address: str) -> str | None:
    return find(COUNTRIES, address)


if __name__ == "__main__":
    print(kind(sys.argv[1]), country(sys.argv[1]))
