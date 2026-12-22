import random
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.request import urlopen

import asn_drop
import block_dns
import block_list
import claimed_crawler
import country
import decide
import hosting_asn
import hosting_bitmap
import hosting_bulk
import hosting_ranges
import iplore
import named_ranges
import offline
import real_crawler
import reverse_name
import signup
import tor_exit

ROOT = Path(__file__).parents[2]
DATABASE = ROOT / "bindings" / "data" / "iplore-full.ipl"
GROUPS = {
    "residential": "home",
    "cellular": "mobile",
    "hosting": "hosting",
    "cdn": "hosting",
    "content": "hosting",
}
PER_GROUP = 120
BLOCKLIST = "https://ip.tn3w.dev/downloads/blocklist.netset"


def group_of(abuse):
    if abuse.get("service") == "anonymous_vpn":
        return "vpn"
    if abuse.get("risk"):
        return None
    return GROUPS.get(abuse.get("user_type"))


def sample(database):
    groups = {"home": [], "mobile": [], "hosting": [], "vpn": [], "risky": [], "tor": []}
    while any(len(groups[it]) < PER_GROUP for it in ("home", "mobile", "hosting", "vpn")):
        address = ".".join(str(random.randint(1, 223)) for _ in range(4))
        if group := group_of(database.lookup(address).get("abuse") or {}):
            groups[group].append(address)

    with urlopen(BLOCKLIST, timeout=60) as response:
        listed = response.read().decode().split()
    singles = [it.removesuffix("/32") for it in listed if it.endswith("/32")]
    singles = [it for it in singles if ":" not in it]
    for address in random.sample(singles, len(singles)):
        abuse = database.lookup(address).get("abuse") or {}
        is_tor = abuse.get("service") == "tor_exit_node"
        groups["tor" if is_tor else "risky"].append(address)
    return {name: addresses[:PER_GROUP] for name, addresses in groups.items()}


def share(decide, addresses):
    def attempt(address):
        try:
            return bool(decide(address))
        except OSError:
            return None

    with ThreadPoolExecutor(12) as pool:
        answers = [it for it in pool.map(attempt, addresses) if it is not None]
    return f"{sum(answers) / max(len(answers), 1):8.1%}"


def main():
    database = iplore.open(sys.argv[1] if len(sys.argv) > 1 else str(DATABASE))
    groups = sample(database)
    everything = [address for addresses in groups.values() for address in addresses]
    in_bulk = hosting_bulk.hosting_addresses(everything)

    def same_country(address):
        found = country.network(address)
        place = database.lookup(address)["place"] or {}
        return found and found["country"] == (place.get("country") or {}).get("code")

    def asn(address):
        return (database.lookup(address)["network"] or {}).get("asn")

    print(f"{'share answering yes':26}", *(f"{name:>8}" for name in groups))
    checks = {
        "offline hosting": lambda it: offline.kind(it) == "hosting",
        "offline mobile": lambda it: offline.kind(it) == "mobile",
        "offline vpn": lambda it: offline.kind(it) == "vpn",
        "named_ranges": named_ranges.owners,
        "named_ranges vpn": lambda it: "vpn" in named_ranges.owners(it),
        "asn_drop": lambda it: asn_drop.is_criminal(asn(it)),
        "signup": signup.is_spammer,
        "decide offline": lambda it: decide.decide(it, False) != "allow",
        "decide": lambda it: decide.decide(it) != "allow",
        "hosting_bitmap": hosting_bitmap.is_hosting,
        "hosting_asn": hosting_asn.is_hosting,
        "hosting_bulk": in_bulk.__contains__,
        "hosting_ranges": hosting_ranges.is_hosting,
        "reverse_name hosting": lambda it: reverse_name.kind(it) == "hosting",
        "reverse_name home": lambda it: reverse_name.kind(it) == "home",
        "block_dns challenge": lambda it: block_dns.decide(it) != "allow",
        "block_dns block": lambda it: block_dns.decide(it) == "block",
        "block_list": block_list.is_blocked,
        "tor_exit": tor_exit.is_tor_exit,
        "country same as iplore": same_country,
    }
    with ThreadPoolExecutor() as pool:
        rows = {
            name: [pool.submit(share, decide, it) for it in groups.values()]
            for name, decide in checks.items()
        }
        for name, cells in rows.items():
            print(f"{name:26}", *(cell.result() for cell in cells), flush=True)

    crawlers = {name: claimed_crawler.networks(name) for name in ("Googlebot", "bingbot")}
    for name, networks in crawlers.items():
        addresses = [str(it[1]) for it in networks if it.version == 4]
        addresses = random.sample(addresses, min(len(addresses), 60))
        print(f"{name} by reverse name", share(real_crawler.crawler, addresses))


if __name__ == "__main__":
    main()
