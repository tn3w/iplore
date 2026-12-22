import lzma
import sys
import zlib
from collections import Counter
from multiprocessing import Pool
from pathlib import Path

import iplore

DATA = Path(__file__).with_name("data")
KINDS = {
    "residential": "home",
    "cellular": "mobile",
    "hosting": "hosting",
    "cdn": "hosting",
    "content": "hosting",
    "business": "business",
    "education": "public",
    "government": "public",
    "military": "public",
}
SERVICES = {"anonymous_vpn": "vpn", "public_proxy": "proxy", "tor_exit_node": "tor"}
FEWEST_BLOCKS = 64


def describe(answer):
    network, abuse = answer.get("network") or {}, answer.get("abuse") or {}
    country = ((answer.get("place") or {}).get("country") or {}).get("code")
    kind = SERVICES.get(abuse.get("service")) or KINDS.get(abuse.get("user_type"))
    is_hosting = KINDS.get(abuse.get("user_type")) == "hosting"
    return network.get("asn"), is_hosting, kind or "", country or ""


def open_database(path):
    global database
    database = iplore.open(path)


def slash_24s(first):
    blocks = (divmod(block, 256) for block in range(65536))
    names = (f"{first}.{second}.{third}.77" for second, third in blocks)
    return [describe(database.lookup(name)) for name in names]


def write_table(name, values):
    labels = sorted(set(values))
    codes = {label: code for code, label in enumerate(labels)}
    table = ",".join(labels).encode() + b"\n" + bytes(codes[value] for value in values)
    (DATA / name).write_bytes(lzma.compress(table, preset=9))


def write_hosting(asns, hosting):
    seen = Counter(asns)
    servers = Counter(asn for asn, is_server in zip(asns, hosting) if is_server)
    common = [asn for asn in servers if asn and servers[asn] >= FEWEST_BLOCKS]
    listed = sorted(asn for asn in common if servers[asn] / seen[asn] > 0.8)
    (DATA / "hosting_asns.txt").write_text("\n".join(map(str, listed)) + "\n")

    bitmap = bytearray(65536 // 8)
    for block in range(len(hosting) // 256):
        if sum(hosting[block * 256 : block * 256 + 256]) > 128:
            bitmap[block >> 3] |= 1 << (block & 7)
    (DATA / "hosting_16.zlib").write_bytes(zlib.compress(bitmap, 9))


if __name__ == "__main__":
    with Pool(initializer=open_database, initargs=sys.argv[1:]) as pool:
        rows = [row for part in pool.imap(slash_24s, range(224)) for row in part]
    asns, hosting, kinds, countries = zip(*rows)
    write_hosting(asns, hosting)
    write_table("kinds_24.xz", kinds)
    write_table("countries_24.xz", countries)
