# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import random
import sys
from collections import defaultdict
from concurrent.futures import ThreadPoolExecutor
from ipaddress import IPv6Address, ip_network
from pathlib import Path

import block_dns
import block_list
import claimed_crawler
import hosting_asn
import hosting_bitmap
import hosting_ranges
import ip2asn
import iplore
import named_ranges
import offline
import real_crawler
import reverse_name
import signup
import tor_exit
from lists import read

DATABASE = Path(__file__).parents[2] / "bindings" / "data" / "iplore-full.ipl"
BLOCKLIST = "https://ip.tn3w.dev/downloads/blocklist.netset"
KINDS = {
    "residential": "home",
    "cellular": "mobile",
    "hosting": "hosting",
    "cdn": "hosting",
    "content": "hosting",
}
SERVICES = {"tor_exit_node": "tor", "anonymous_vpn": "vpn"}
GROUPS = ["home", "mobile", "hosting", "vpn", "risky", "tor"]
GROUPS_6 = ["home", "mobile", "hosting", "vpn", "risky"]
PER_GROUP = 1000
PER_GROUP_LIVE = 100


def random_ipv4():
    while True:
        yield ".".join(str(random.randint(1, 223)) for _ in range(4))


def random_ipv6():
    starts, labels = offline.load("iplore_kinds")[6]
    known = [start for start, label in zip(starts, labels) if label]
    while True:
        yield str(IPv6Address(random.choice(known) + random.getrandbits(80)))


def sample(database, addresses, listed, names):
    def abuse(address):
        return database.lookup(address).get("abuse") or {}

    groups = defaultdict(list)
    while any(len(groups[name]) < PER_GROUP for name in ("home", "mobile", "hosting")):
        address = next(addresses)
        groups[KINDS.get(abuse(address).get("user_type"))].append(address)
    for address in random.sample(listed, min(len(listed), 60_000)):
        groups[SERVICES.get(abuse(address).get("anonymizer"), "risky")].append(address)
    return {name: groups[name][:PER_GROUP] for name in names}


def share(decide, addresses, workers):
    def attempt(address):
        try:
            return bool(decide(address))
        except OSError:
            return None

    with ThreadPoolExecutor(workers) as pool:
        answers = [it for it in pool.map(attempt, addresses) if it is not None]
    return f"{sum(answers) / max(len(answers), 1):8.1%}"


def show(title, groups, checks, workers=1):
    print(f"\n{title:28}", *(f"{name:>8}" for name in groups))

    def row(check):
        name, decide = check
        cells = [share(decide, addresses, workers) for addresses in groups.values()]
        return " ".join([f"{name:28}", *cells])

    with ThreadPoolExecutor(min(workers, len(checks))) as pool:
        print(*pool.map(row, checks.items()), sep="\n", flush=True)


def main():
    database = iplore.open(sys.argv[1] if len(sys.argv) > 1 else str(DATABASE))
    networks = [it for it in read(BLOCKLIST).splitlines() if it and it[0] != "#"]
    listed = [it.removesuffix("/32") for it in networks if it.endswith("/32")]
    listed_6 = [str(ip_network(it)[0]) for it in networks if ":" in it]

    def same_country(made_from):
        def check(address):
            place = database.lookup(address)["place"] or {}
            expected = (place.get("country") or {}).get("code")
            return offline.country(address, made_from) == expected

        return check

    def says(kind, made_from):
        return lambda address: offline.kind(address, made_from) == kind

    in_memory = {
        "block_list blocks": lambda it: block_list.decide(it) == "block",
        "block_list flags": lambda it: block_list.decide(it) != "allow",
        "signup": lambda it: signup.suspicions(it, ""),
        "ip2asn criminal": lambda it: (ip2asn.network(it) or {}).get("is_criminal"),
        "named_ranges": named_ranges.owners,
        "hosting_ranges": hosting_ranges.is_hosting,
    }
    for made_from in ("sources", "iplore"):
        for kind in ("home", "mobile", "hosting", "vpn"):
            in_memory[f"offline {made_from} {kind}"] = says(kind, made_from)
        in_memory[f"offline {made_from} country"] = same_country(made_from)

    groups = sample(database, random_ipv4(), listed, GROUPS)
    show("IPv4", groups, in_memory | {"hosting_bitmap": hosting_bitmap.is_hosting})
    show("IPv6", sample(database, random_ipv6(), listed_6, GROUPS_6), in_memory)

    live = {
        "block_dns flags": lambda it: block_dns.decide(it) != "allow",
        "block_dns blocks": lambda it: block_dns.decide(it) == "block",
        "hosting_asn": hosting_asn.is_hosting,
        "reverse_name hosting": lambda it: reverse_name.kind(it) == "hosting",
        "reverse_name home": lambda it: reverse_name.kind(it) == "home",
        "tor_exit": tor_exit.is_tor_exit,
    }
    few = {name: addresses[:PER_GROUP_LIVE] for name, addresses in groups.items()}
    show("IPv4, live", few, live, 50)

    for name in ("Googlebot", "bingbot"):
        crawlers = [it for it in claimed_crawler.networks(name) if it.version == 4]
        crawlers = [str(it[1]) for it in random.sample(crawlers, min(len(crawlers), 60))]
        print(f"{name} by reverse name", share(real_crawler.crawler, crawlers, 30))


if __name__ == "__main__":
    main()
