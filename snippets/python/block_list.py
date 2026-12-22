import re
import sys
from bisect import bisect_right
from concurrent.futures import ThreadPoolExecutor
from ipaddress import collapse_addresses, ip_address, ip_network
from urllib.request import Request, urlopen

LISTS = [
    "https://www.spamhaus.org/drop/drop.txt",
    "https://lists.blocklist.de/lists/all.txt",
    "https://cinsscore.com/list/ci-badguys.txt",
    "https://blocklist.greensnow.co/greensnow.txt",
    "https://raw.githubusercontent.com/stamparm/ipsum/master/levels/3.txt",
    "https://check.torproject.org/torbulkexitlist",
]
NETWORK = re.compile(r"^\d+\.\d+\.\d+\.\d+(?:/\d+)?", re.MULTILINE)


def download(url: str) -> list[str]:
    request = Request(url, headers={"User-Agent": "block-list"})
    with urlopen(request, timeout=30) as response:
        return NETWORK.findall(response.read().decode())


with ThreadPoolExecutor() as pool:
    found = [ip_network(text) for texts in pool.map(download, LISTS) for text in texts]
networks = list(collapse_addresses(network for network in found if network.is_global))
starts = [int(network[0]) for network in networks]


def is_blocked(address: str) -> bool:
    parsed = ip_address(address)
    position = bisect_right(starts, int(parsed)) - 1
    return position >= 0 and parsed in networks[position]


if __name__ == "__main__":
    print(is_blocked(sys.argv[1]))
