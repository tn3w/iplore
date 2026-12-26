# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import re
import socket
import sys

HOSTING = re.compile(
    r"amazonaws|googleusercontent|cloudfront|akamai|secureserver|linode|hwclouds"
    r"|contabo|hetzner|your-server|ovh\.|vultr|scaleway|hstgr|dreamhost|leaseweb"
    r"|cloud|hosting|\bhosted|\bvps|\bvm\d|\bsrv|\bserver|dedicated|colo(?!m)"
)
HOME = re.compile(
    r"dyn|dsl|dial|cable|cust|pool|broadband|ftth|fiber|fibra|mobile|wireless|\bcpe"
    r"|\bppp|\bres\b|\bhsd|\bcatv|myvzw|proxad|t-ipconnect|bbtec|ocn\.ne|hinet"
    r"|rima-tde|comcast|spectrum|sbcglobal|verizon|vodafone|telecom|\buser\b"
)


def kind(address: str) -> str | None:
    try:
        name = socket.gethostbyaddr(address)[0].lower()
    except OSError:
        return None
    if HOME.search(name):
        return "home"
    return "hosting" if HOSTING.search(name) else None


if __name__ == "__main__":
    print(kind(sys.argv[1]))
