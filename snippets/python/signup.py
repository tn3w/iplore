import sys
from io import BytesIO
from urllib.request import Request, urlopen
from zipfile import ZipFile

LISTS = ["listed_ip_7", "listed_ip_7_ipv6"]


def download(name: str) -> set[str]:
    url = f"https://www.stopforumspam.com/downloads/{name}.zip"
    with urlopen(Request(url, headers={"User-Agent": "signup"}), timeout=30) as response:
        archive = ZipFile(BytesIO(response.read()))
    return set(archive.read(f"{name}.txt").decode().split())


spammers = set().union(*map(download, LISTS))


def is_spammer(address: str) -> bool:
    return address in spammers


if __name__ == "__main__":
    print(is_spammer(sys.argv[1]))
