# Snippets

Quick decisions about an IP address without an IP info API: copy one file, no dependencies.
Python 3.12+, JavaScript for Workers, Deno and Node, shell. For complete answers use the
[iplore database](../README.md).

| question | snippet | asks | cost |
| --- | --- | --- | --- |
| Hosting? | [hosting_bitmap.py](python/hosting_bitmap.py) | nobody | 2 KB file, IPv4 |
| Hosting? | [hosting_asn.py](python/hosting_asn.py), [is_hosting.sh](shell/is_hosting.sh) | Team Cymru | 1 question, 6 KB file |
| Hosting, a whole log? | [hosting_bulk.py](python/hosting_bulk.py) | Team Cymru | 1 connection for thousands |
| Hosting? | [hosting_ranges.py](python/hosting_ranges.py), [nginx_hosting.sh](shell/nginx_hosting.sh) | X4BNet list | 700 KB a day, IPv4 |
| Hosting or home? | [reverse_name.py](python/reverse_name.py) | your resolver | 1 PTR question |
| Allow, challenge or block? | [block_dns.py](python/block_dns.py), [is_listed.sh](shell/is_listed.sh) | 7 (shell: 4) DNS blocklists | 1 question each |
| Block? | [block_list.py](python/block_list.py), [nftables.sh](shell/nftables.sh) | small lists | 1 MB a day, IPv4 |
| Tor exit? | [tor_exit.py](python/tor_exit.py) | Tor Project | 1 DNS question, IPv4 |
| Real Googlebot? | [real_crawler.py](python/real_crawler.py) | your resolver | 2 DNS questions |
| Country and operator? | [country.py](python/country.py) | ipasn.net | 1 DNS question |
| All of it at the edge | [decide.js](javascript/decide.js), [worker.js](javascript/worker.js) | the DNS services above | IPv4 |

```sh
python python/block_dns.py 185.220.101.1   # block
shell/is_hosting.sh 3.5.140.2 && echo hosting
```

## Agreement with iplore

Share of 150 random IPv4 addresses per group that get a yes, 2026-12-22. `home` and
`hosting` have no risk in iplore, `risky` and `tor` come from its blocklist. Repeat with
`python python/check.py iplore-full.ipl`.

| snippet | home | hosting | risky | tor |
| --- | ---: | ---: | ---: | ---: |
| `hosting_bitmap` | 0% | 81% | 32% | 34% |
| `hosting_asn` | 0% | 86% | 47% | 43% |
| `hosting_ranges` | 0% | 74% | 43% | 55% |
| `reverse_name` says hosting | 1% | 21% | 15% | 19% |
| `reverse_name` says home | 29% | 0% | 7% | 1% |
| `block_dns` challenges or blocks | 0% | 1% | 47% | 100% |
| `block_dns` blocks | 0% | 0% | 24% | 77% |
| `block_list` | 0% | 0% | 3% | 98% |
| `tor_exit` | 0% | 0% | 0% | 98% |
| `country` is the same | 94% | 87% | 99% | 95% |

iplore reads many of the same lists and `data/` is made from it, so this is agreement, not
accuracy. `block_list` knows only recent attackers, iplore remembers them for months.
Hosting alone is no reason to block: VPN users, companies and good bots are there too.

## Traps

- A DNS blocklist answer counts only as `127.0.0.x`. `127.255.255.x` means refused, any other
  address a parked domain.
- Spamhaus refuses public resolvers: Cloudflare answers `127.255.255.254`, Google "not
  listed" for every address. Use your own resolver or the free DROP list.
- A failed lookup counts as "not listed" in the snippets: they fail open.
- `ipasn.net` takes the address as written, all others want it reversed.
- FireHOL level 1 contains private networks and locks out your LAN.
- Many AS number lists include home providers. Look before blocking.

## Tested and left out

Share of 120 clean home addresses and 120 recent attackers from blocklist.de listed:

| zone | home | attackers | |
| --- | ---: | ---: | --- |
| `rbl.rbldns.ru` | 98% | 85% | lists nearly everything, slow |
| `dnsbl.spfbl.net` | 93% | 51% | lists dynamic addresses, for mail only |
| `b.barracudacentral.org` | 13% | 10% | wants registration |
| `dnsbl-2.uceprotect.net` | 10% | 40% | lists whole networks |
| `bl.mailspike.net` | 0% | 11% | one second per answer |
| `ip.v4bl.org` | | | most questions fail |
| `psbl.surriel.com`, `bl.spameatingmonkey.net` | 0% | 0% | mail senders only |

`countries.nerd.dk`, `cbl.abuseat.org` and `bl.emailbasura.org` are gone or answer yes to
everything.

`data/` is rebuilt with `python generate.py iplore-traffic.ipl`.
