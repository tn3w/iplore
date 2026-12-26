# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

from ipaddress import ip_address

from lists import Networks

proxies = Networks(
    ["https://www.cloudflare.com/ips-v4", "https://www.cloudflare.com/ips-v6"]
)
proxies.add("127.0.0.0/8 10.0.0.0/8 172.16.0.0/12 192.168.0.0/16 fc00::/7")


def client_address(peer: str, forwarded_for: str = "") -> str:
    hops = [it.strip() for it in forwarded_for.split(",") if it.strip()]
    address = peer
    while hops and address in proxies:
        try:
            address = str(ip_address(hops.pop()))
        except ValueError:
            return address
    return address
