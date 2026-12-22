import sys
from ipaddress import ip_address

from lists import Networks

GITHUB = "https://raw.githubusercontent.com"
ATTACKERS = [
    "https://www.spamhaus.org/drop/drop.txt",
    "https://www.spamhaus.org/drop/dropv6.txt",
    "https://lists.blocklist.de/lists/all.txt",
    "https://cinsscore.com/list/ci-badguys.txt",
    "https://blocklist.greensnow.co/greensnow.txt",
    f"{GITHUB}/stamparm/ipsum/master/levels/3.txt",
]
SUSPECTS = [
    f"{GITHUB}/borestad/blocklist-abuseipdb/main/abuseipdb-s100-60d.ipv4",
    f"{GITHUB}/borestad/blocklist-abuseipdb/main/stats/hallofshame/subnets/"
    "abuseipdb-s99-hallofshame-all-25percent.ipv4",
    f"{GITHUB}/elliotwutingfeng/ThreatFox-IOC-IPs/main/ips.txt",
    f"{GITHUB}/firehol/blocklist-ipsets/master/blocklist_net_ua.ipset",
    f"{GITHUB}/proxifly/free-proxy-list/main/proxies/all/data.txt",
    f"{GITHUB}/stamparm/ipsum/master/ipsum.txt",
    f"{GITHUB}/stamparm/maltrail/master/data/mass_scanner_cidr.txt",
    f"{GITHUB}/X4BNet/lists_vpn/main/output/vpn/ipv4.txt",
    f"{GITHUB}/X4BNet/lists_vpn/main/output/vpn/ipv6.txt",
    f"{GITHUB}/O-X-L/risk-db-lists/refs/heads/main/ip/kind_vpn.txt",
    "https://az0-vpnip-public.oooninja.com/ip.txt",
    "https://check.torproject.org/torbulkexitlist",
    "https://dataplane.org/telnetlogin.txt",
    "https://feodotracker.abuse.ch/downloads/ipblocklist_aggressive.txt",
    "https://iplists.firehol.org/files/nixspam.ipset",
    "https://onionoo.torproject.org/details?flag=Exit&running=true"
    "&fields=or_addresses,exit_addresses",
    "https://www.stopforumspam.com/downloads/listed_ip_365.zip",
    "https://www.stopforumspam.com/downloads/listed_ip_365_ipv6.zip",
]
FEWEST_NEIGHBOURS = 4

attackers, suspects = Networks(ATTACKERS), Networks(SUSPECTS)


def decide(address: str) -> str:
    if not ip_address(address).is_global:
        return "allow"
    if address in attackers:
        return "block"
    has_bad_neighbours = suspects.listed_neighbours(address) >= FEWEST_NEIGHBOURS
    return "challenge" if address in suspects or has_bad_neighbours else "allow"


if __name__ == "__main__":
    print(decide(sys.argv[1]))
