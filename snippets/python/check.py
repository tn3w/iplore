import random
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.request import urlopen

import block_dns
import block_list
import country
import hosting_asn
import hosting_bitmap
import hosting_bulk
import hosting_ranges
import iplore
import reverse_name
import tor_exit

ROOT = Path(__file__).parents[2]
DATABASE = ROOT / "bindings" / "data" / "iplore-full.ipl"
HOME = {"residential", "cellular"}
SERVERS = {"hosting", "cdn", "content"}
PER_GROUP = 150
BLOCKLIST = "https://ip.tn3w.dev/downloads/blocklist.netset"


def sample(database):
    groups = {"home": [], "hosting": [], "risky": [], "tor": []}
    while len(groups["home"]) < PER_GROUP or len(groups["hosting"]) < PER_GROUP:
        address = ".".join(str(random.randint(1, 223)) for _ in range(4))
        abuse = database.lookup(address).get("abuse") or {}
        if abuse.get("risk"):
            continue
        if abuse.get("user_type") in HOME:
            groups["home"].append(address)
        if abuse.get("user_type") in SERVERS:
            groups["hosting"].append(address)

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

    print(f"{'share answering yes':26}", *(f"{name:>8}" for name in groups))
    checks = {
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


if __name__ == "__main__":
    main()
