# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import sys
import zlib
from collections import Counter

import maxminddb
from tables import DATA, table, write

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
FEWEST_ADDRESSES = 16_384


def networks(folder, name):
    with maxminddb.open_database(f"{folder}/iplore-{name}.mmdb") as database:
        for network, answer in database:
            is_mapped = network.version == 6 and network.network_address.ipv4_mapped
            if not is_mapped:
                yield network, answer


def rows(found, label_of):
    for network, answer in found:
        if label := label_of(answer):
            yield network.version, network[0], network[-1], label


def kind(answer):
    return KINDS.get((answer.get("abuse") or {}).get("user_type"))


def service(answer):
    return SERVICES.get((answer.get("abuse") or {}).get("anonymizer"))


def country(answer):
    return ((answer.get("place") or {}).get("country") or {}).get("code")


def write_hosting(found):
    seen, servers, blocks = Counter(), Counter(), Counter()
    for network, answer in found:
        if network.version == 6:
            continue
        asn, size = (answer.get("network") or {}).get("asn"), network.num_addresses
        seen[asn] += size
        if kind(answer) == "hosting":
            servers[asn] += size
            first = int(network[0]) >> 16
            for block in range(first, (int(network[-1]) >> 16) + 1):
                blocks[block] += min(size, 65536)

    listed = [asn for asn in servers if asn and servers[asn] >= FEWEST_ADDRESSES]
    listed = sorted(asn for asn in listed if servers[asn] / seen[asn] > 0.8)
    (DATA / "hosting_asns.txt").write_text("\n".join(map(str, listed)) + "\n")

    bitmap = bytearray(65536 // 8)
    for block, addresses in blocks.items():
        if addresses > 32768:
            bitmap[block >> 3] |= 1 << (block & 7)
    (DATA / "hosting_16.zlib").write_bytes(zlib.compress(bitmap, 9))


if __name__ == "__main__":
    folder = sys.argv[1]
    traffic = list(networks(folder, "traffic"))
    write_hosting(traffic)
    services = rows(networks(folder, "anonymizer"), service)
    write("iplore_kinds", [table(rows(traffic, kind)), table(services)])
    write("iplore_countries", [table(rows(networks(folder, "country"), country))])
