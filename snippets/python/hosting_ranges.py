import sys
from bisect import bisect_right
from ipaddress import ip_address, ip_network
from urllib.request import urlopen

LIST = (
    "https://raw.githubusercontent.com/X4BNet/lists_vpn/main/output/datacenter/ipv4.txt"
)

with urlopen(LIST, timeout=30) as response:
    networks = sorted(map(ip_network, response.read().decode().split()))
starts = [int(network[0]) for network in networks]


def is_hosting(address: str) -> bool:
    parsed = ip_address(address)
    position = bisect_right(starts, int(parsed)) - 1
    return position >= 0 and parsed in networks[position]


if __name__ == "__main__":
    print(is_hosting(sys.argv[1]))
