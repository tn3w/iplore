# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import re
from collections import Counter, defaultdict
from concurrent.futures import ThreadPoolExecutor
from gzip import decompress
from hashlib import sha256
from io import BytesIO
from ipaddress import ip_address
from pathlib import Path
from time import time
from urllib.request import Request, urlopen
from zipfile import ZipFile

CACHE = Path.home() / ".cache" / "ip-lists"
DAY = 86400
NETWORK = re.compile(
    r"(?<![\w.:])(\d+(?:\.\d+){3}|[0-9a-fA-F]{1,4}:[0-9a-fA-F:]*:[0-9a-fA-F:]*)"
    r"(?:/(\d+))?(?![\w.])"
)
WIDEST = {4: 8, 6: 19}
NEIGHBOURHOOD = {4: 24, 6: 48}


def download(url: str) -> bytes:
    file = CACHE / sha256(url.encode()).hexdigest()
    if not file.exists() or time() - file.stat().st_mtime > DAY:
        request = Request(url, headers={"User-Agent": "ip-lists"})
        with urlopen(request, timeout=60) as response:
            content = response.read()
        CACHE.mkdir(parents=True, exist_ok=True)
        file.write_bytes(content)
    return file.read_bytes()


def read(url: str) -> str:
    content = download(url)
    if content.startswith(b"PK"):
        archive = ZipFile(BytesIO(content))
        content = archive.read(archive.namelist()[0])
    if content.startswith(b"\x1f\x8b"):
        content = decompress(content)
    return content.decode(errors="replace")


class Networks:
    def __init__(self, urls: list[str]):
        self.known = defaultdict(set)
        self.neighbours = Counter()
        with ThreadPoolExecutor(8) as pool:
            for text in pool.map(read, urls):
                self.add(text)

        for (version, length), networks in self.known.items():
            shift = length - NEIGHBOURHOOD[version]
            if shift > 0:
                self.neighbours.update((version, it >> shift) for it in networks)

    def add(self, text: str) -> None:
        for address, length in NETWORK.findall(text):
            try:
                parsed = ip_address(address)
            except ValueError:
                continue
            single = 32 if parsed.version == 4 else 64
            length = min(int(length or single), single)
            if length >= WIDEST[parsed.version]:
                shift = parsed.max_prefixlen - length
                self.known[parsed.version, length].add(int(parsed) >> shift)

    def __contains__(self, address: str) -> bool:
        parsed = ip_address(address)
        return any(
            int(parsed) >> parsed.max_prefixlen - length in networks
            for (version, length), networks in self.known.items()
            if version == parsed.version
        )

    def listed_neighbours(self, address: str) -> int:
        parsed = ip_address(address)
        shift = parsed.max_prefixlen - NEIGHBOURHOOD[parsed.version]
        return self.neighbours[parsed.version, int(parsed) >> shift]
