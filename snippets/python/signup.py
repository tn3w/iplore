# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import sys

from lists import Networks, read

SPAMMERS = "https://www.stopforumspam.com/downloads"
DISPOSABLE = (
    "https://raw.githubusercontent.com/disposable-email-domains/"
    "disposable-email-domains/main/disposable_email_blocklist.conf"
)

spammers = Networks(
    [
        f"{SPAMMERS}/listed_ip_365.zip",
        f"{SPAMMERS}/listed_ip_365_ipv6.zip",
        f"{SPAMMERS}/toxic_ip_cidr.txt",
    ]
)
disposable = set(read(DISPOSABLE).split())


def suspicions(address: str, email: str) -> list[str]:
    checks = {
        "spammer": address in spammers,
        "spammers next door": spammers.listed_neighbours(address) >= 4,
        "disposable email": email.rpartition("@")[2].lower() in disposable,
    }
    return [name for name, is_found in checks.items() if is_found]


if __name__ == "__main__":
    print(suspicions(*sys.argv[1:]))
