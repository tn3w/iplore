import json
import sys
from urllib.request import urlopen

with urlopen("https://www.spamhaus.org/drop/asndrop.json", timeout=30) as response:
    rows = [json.loads(line) for line in response]
criminal_asns = {row["asn"] for row in rows if "asn" in row}


def is_criminal(asn: int) -> bool:
    return asn in criminal_asns


if __name__ == "__main__":
    print(is_criminal(int(sys.argv[1])))
