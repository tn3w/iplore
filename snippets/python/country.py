import json
import sys
from ipaddress import ip_address
from urllib.request import urlopen

RESOLVER = "https://dns.google/resolve?type=TXT&name="


def network(address: str) -> dict[str, str] | None:
    with urlopen(f"{RESOLVER}{ip_address(address)}.ipasn.net", timeout=3) as response:
        answers = json.load(response).get("Answer")
    if not answers:
        return None

    fields = answers[0]["data"].strip('"').split("|")
    if len(fields) < 7 or fields[2] != "ADVERTISED":
        return None
    operator = fields[5].replace("_", " ")
    return {"asn": fields[4], "operator": operator, "country": fields[6]}


if __name__ == "__main__":
    print(network(sys.argv[1]))
