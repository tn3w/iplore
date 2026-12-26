# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import sys

from lists import Networks

VPN = "https://raw.githubusercontent.com/X4BNet/lists_vpn/main/output/vpn"
RANGES = {
    "aws": ["https://ip-ranges.amazonaws.com/ip-ranges.json"],
    "google cloud": ["https://www.gstatic.com/ipranges/cloud.json"],
    "oracle cloud": ["https://docs.oracle.com/iaas/tools/public_ip_ranges.json"],
    "digitalocean": ["https://digitalocean.com/geo/google.csv"],
    "linode": ["https://geoip.linode.com/"],
    "cloudflare": [
        "https://www.cloudflare.com/ips-v4",
        "https://www.cloudflare.com/ips-v6",
    ],
    "github": ["https://api.github.com/meta"],
    "stripe": ["https://stripe.com/files/ips/ips_webhooks.json"],
    "private relay": ["https://mask-api.icloud.com/egress-ip-ranges.csv"],
    "warp": ["https://api.cloudflare.com/warp-egress-ip-ranges.csv"],
    "vpn": [f"{VPN}/ipv4.txt", f"{VPN}/ipv6.txt"],
}
loaded = {name: Networks(urls) for name, urls in RANGES.items()}


def owners(address: str) -> list[str]:
    return [name for name, networks in loaded.items() if address in networks]


if __name__ == "__main__":
    print(owners(sys.argv[1]))
