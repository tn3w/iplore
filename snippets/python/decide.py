import sys
from concurrent.futures import ThreadPoolExecutor, TimeoutError
from functools import lru_cache
from ipaddress import ip_address

import block_dns
import block_list
import offline

DNS_SECONDS = 0.5
UNCLEAR = {"hosting", "vpn", "proxy", "tor", None}
pool = ThreadPoolExecutor(32)


@lru_cache(100_000)
def decide(address: str, may_ask_dns: bool = True) -> str:
    parsed = ip_address(address)
    if not parsed.is_global:
        return "allow"
    if parsed.version == 4 and block_list.is_blocked(address):
        return "block"

    kind = offline.kind(address) if parsed.version == 4 else None
    if kind in {"tor", "proxy"}:
        return "challenge"
    if kind not in UNCLEAR or not may_ask_dns:
        return "allow"
    try:
        return pool.submit(block_dns.decide, address).result(DNS_SECONDS)
    except TimeoutError:
        return "allow"


if __name__ == "__main__":
    print(decide(sys.argv[1]))
