#!/bin/sh
asn=$(whois -h whois.cymru.com " -f $1" | cut -d ' ' -f 1)
grep -qx "$asn" "$(dirname "$0")/../data/hosting_asns.txt"
