import re
import sys
from bisect import bisect_right
from concurrent.futures import ThreadPoolExecutor
from ipaddress import collapse_addresses, ip_address, ip_network
from pathlib import Path
from tempfile import gettempdir
from urllib.error import HTTPError
from urllib.request import Request, urlopen

RANGES = {
    "aws": "https://ip-ranges.amazonaws.com/ip-ranges.json",
    "google cloud": "https://www.gstatic.com/ipranges/cloud.json",
    "oracle cloud": "https://docs.oracle.com/iaas/tools/public_ip_ranges.json",
    "digitalocean": "https://digitalocean.com/geo/google.csv",
    "private relay": "https://mask-api.icloud.com/egress-ip-ranges.csv",
    "warp": "https://api.cloudflare.com/warp-egress-ip-ranges.csv",
    "vpn": "https://raw.githubusercontent.com/X4BNet/lists_vpn/main/output/vpn/ipv4.txt",
}
NETWORK = re.compile(r"(?<![\w.:])[0-9a-fA-F]*[.:][0-9a-fA-F.:]+/\d+")
CACHE = Path(gettempdir()) / "named_ranges"


def download(name: str) -> str:
    CACHE.mkdir(exist_ok=True)
    content, tag = CACHE / f"{name}.txt", CACHE / f"{name}.etag"
    headers = {"User-Agent": "named-ranges"}
    if content.exists() and tag.exists():
        headers["If-None-Match"] = tag.read_text()

    try:
        with urlopen(Request(RANGES[name], headers=headers), timeout=30) as response:
            content.write_bytes(response.read())
            if response.headers["ETag"]:
                tag.write_text(response.headers["ETag"])
    except HTTPError as error:
        if error.code != 304:
            raise
    return content.read_text()


def load(name: str) -> dict[int, tuple[list[int], list[int]]]:
    networks = [ip_network(text, False) for text in NETWORK.findall(download(name))]
    versions = {}
    for version in (4, 6):
        same = collapse_addresses(it for it in networks if it.version == version)
        ends = [(int(it.network_address), int(it.broadcast_address)) for it in same]
        versions[version] = [start for start, _ in ends], [end for _, end in ends]
    return versions


with ThreadPoolExecutor() as pool:
    loaded = dict(zip(RANGES, pool.map(load, RANGES)))


def owners(address: str) -> list[str]:
    parsed = ip_address(address)
    found = []
    for name, versions in loaded.items():
        starts, ends = versions[parsed.version]
        position = bisect_right(starts, int(parsed)) - 1
        if position >= 0 and int(parsed) <= ends[position]:
            found.append(name)
    return found


if __name__ == "__main__":
    print(owners(sys.argv[1]))
