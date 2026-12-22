import random
import sys
import zlib
from collections import Counter
from pathlib import Path

import iplore

SERVERS = {"hosting", "cdn", "content"}
DATA = Path(__file__).with_name("data")
SAMPLES = 1_000_000
FEWEST_SAMPLES = 5


def lookup(database, address):
    answer = database.lookup(address)
    network, abuse = answer.get("network") or {}, answer.get("abuse") or {}
    return network.get("asn"), abuse.get("user_type") in SERVERS


def hosting_asns(database):
    seen, servers = Counter(), Counter()
    for _ in range(SAMPLES):
        address = ".".join(str(random.randint(1, 223)) for _ in range(4))
        asn, is_server = lookup(database, address)
        seen[asn] += 1
        servers[asn] += is_server

    common = [asn for asn in servers if asn and servers[asn] >= FEWEST_SAMPLES]
    return sorted(asn for asn in common if servers[asn] / seen[asn] > 0.8)


def hosting_bitmap(database):
    bitmap = bytearray(65536 // 8)
    for block in range(1 << 8, 224 << 8):
        first, second = divmod(block, 256)
        addresses = [f"{first}.{second}.{third}.77" for third in range(5, 256, 16)]
        votes = sum(lookup(database, address)[1] for address in addresses)
        if votes > len(addresses) / 2:
            bitmap[block >> 3] |= 1 << (block & 7)
    return bytes(bitmap)


if __name__ == "__main__":
    database = iplore.open(sys.argv[1])
    asns = "\n".join(map(str, hosting_asns(database)))
    (DATA / "hosting_asns.txt").write_text(asns + "\n")
    (DATA / "hosting_16.zlib").write_bytes(zlib.compress(hosting_bitmap(database), 9))
