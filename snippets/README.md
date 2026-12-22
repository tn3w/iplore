# Snippets

Quick decisions about an IP address without an IP info API: copy a file and what it reads from
`data/`, no dependencies. Python 3.12+, JavaScript for Workers, Go, shell. For complete answers
use the [iplore database](../README.md), for a ready blocklist its daily
[`blocklist.netset`](https://ip.tn3w.dev/downloads/blocklist.netset) (7 MB).

Start at the top: every step further down costs more time or trust.

## Offline: no request at all

| question | snippet | needs |
| --- | --- | --- |
| Home, mobile, hosting, VPN, business? Which country? | [offline.py](python/offline.py) | 0.6 MB, one answer for each IPv4 /24 |
| Hosting? | [hosting_bitmap.py](python/hosting_bitmap.py) | 2 KB, one bit for each IPv4 /16 |
| Hosting, AS number known? | [hosting_asns.txt](data/hosting_asns.txt) | 6 KB, for Cloudflare, nginx, MaxMind |

## Your own signals: what the server sees anyway

| question | snippet | reads |
| --- | --- | --- |
| Bot at the edge? | [worker.js](javascript/worker.js) | Cloudflare's AS number, country, protocol, headers |
| Browser or a script that claims to be one? | [request_headers.py](python/request_headers.py) | request headers, over HTTPS |
| Which networks only cause errors? | [access_log.py](python/access_log.py) | access log, by /24 and /48 |
| Too many errors from one network? | [guard.go](go/guard.go), [haproxy.cfg](config/haproxy.cfg) | answers, by /24 and /48 |
| Too many requests from one network? | [nginx_limits.conf](config/nginx_limits.conf), [haproxy.cfg](config/haproxy.cfg) | requests, by /24 and /48 |

## Small downloads: a list in memory

| question | snippet | downloads |
| --- | --- | --- |
| Block? | [block_list.py](python/block_list.py), [nftables.sh](shell/nftables.sh) | 1 MB a day, IPv4 |
| Which cloud, VPN, Private Relay, WARP? | [named_ranges.py](python/named_ranges.py) | 19 MB, then only changes (`ETag`) |
| Real Googlebot, GPTBot, ClaudeBot? | [claimed_crawler.py](python/claimed_crawler.py) | official lists, 1 to 32 KB |
| Spammer at the signup form? | [signup.py](python/signup.py) | StopForumSpam, 60 KB, at most twice a day |
| Network run by criminals? | [asn_drop.py](python/asn_drop.py) | Spamhaus ASN-DROP, 45 KB |
| Hosting? | [hosting_ranges.py](python/hosting_ranges.py), [nginx_hosting.sh](shell/nginx_hosting.sh) | X4BNet, 700 KB, IPv4 |

## HTTP and whois: one question, no key

| question | snippet | asks |
| --- | --- | --- |
| Where to report abuse? | [abuse_contact.py](python/abuse_contact.py) | RDAP of the registries, a few a minute |
| All networks of an AS number? | [asn_networks.sh](shell/asn_networks.sh) | RIPEstat, 8 at once, register above 1,000 a day |
| Hosting, a whole log? | [hosting_bulk.py](python/hosting_bulk.py), [is_hosting.sh](shell/is_hosting.sh) | Team Cymru, thousands in one connection |

## DNS: fresh, but a question for every visitor

| question | snippet | asks |
| --- | --- | --- |
| Allow, challenge or block? | [block_dns.py](python/block_dns.py), [is_listed.sh](shell/is_listed.sh) | 7 (shell: 4) blocklists |
| Tor exit? | [tor_exit.py](python/tor_exit.py) | Tor Project, IPv4 |
| Real Googlebot? | [real_crawler.py](python/real_crawler.py) | your resolver, twice |
| Hosting or home? | [reverse_name.py](python/reverse_name.py) | your resolver |
| Hosting? | [hosting_asn.py](python/hosting_asn.py) | Team Cymru |
| Country and operator? | [country.py](python/country.py) | ipasn.net |
| Hosting, Tor, blocklists in JavaScript | [decide.js](javascript/decide.js) | the same over HTTPS, IPv4 |

## All together

[decide.py](python/decide.py) asks the memory lists, then the offline table, and DNS only for
servers and unknown networks, for at most half a second. `decide(address, False)` never asks.

```sh
python python/decide.py 185.220.101.1   # block
python python/offline.py 91.64.0.10     # home DE
```

## Agreement with iplore

Share of 120 random IPv4 addresses per group that get a yes, 2026-12-22. `home`, `mobile` and
`hosting` have no risk in iplore, `risky` and `tor` come from its blocklist. Repeat with
`python python/check.py iplore-full.ipl`, it takes a minute.

| snippet | home | mobile | hosting | vpn | risky | tor |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `offline` says hosting | 0% | 0% | 100% | 1% | 48% | 80% |
| `offline` says mobile | 0% | 100% | 0% | 0% | 0% | 0% |
| `offline` says VPN | 0% | 0% | 0% | 98% | 6% | 1% |
| `hosting_bitmap` | 0% | 0% | 88% | 38% | 43% | 27% |
| `block_list` | 0% | 0% | 0% | 1% | 5% | 99% |
| `named_ranges`, any | 0% | 0% | 28% | 78% | 23% | 2% |
| `asn_drop` | 0% | 0% | 0% | 4% | 3% | 0% |
| `signup` | 0% | 0% | 0% | 0% | 3% | 29% |
| `hosting_ranges` | 0% | 0% | 78% | 93% | 47% | 58% |
| `hosting_bulk` | 0% | 0% | 88% | 92% | 48% | 44% |
| `hosting_asn` | 0% | 0% | 89% | 92% | 49% | 45% |
| `reverse_name` says hosting | 0% | 0% | 24% | 0% | 13% | 21% |
| `reverse_name` says home | 24% | 13% | 1% | 3% | 15% | 2% |
| `block_dns` challenges or blocks | 3% | 1% | 0% | 6% | 50% | 100% |
| `block_dns` blocks | 0% | 0% | 0% | 0% | 22% | 83% |
| `tor_exit` | 0% | 0% | 0% | 0% | 0% | 99% |
| `decide` without DNS | 0% | 0% | 0% | 2% | 5% | 99% |
| `decide` | 0% | 0% | 0% | 8% | 21% | 100% |
| `country` is the same | 95% | 92% | 85% | 75% | 97% | 92% |

This is agreement, not accuracy. `offline`, `hosting_bitmap` and `hosting_asns.txt` are made from
iplore, so their rows only show what the small file loses. iplore also reads many of the lists.
`block_list` knows recent attackers, iplore remembers them for months. `decide` trusts home
networks and so misses attackers there, in return it challenged no clean one.

97% of Googlebot's and 93% of Bingbot's official ranges also pass `real_crawler`. Headless
Chromium shows up in `request_headers` by its name, Chromium and Firefox pass, `curl` posing as
Chrome raises four suspicions. The nginx, HAProxy and nftables files ran for real, the Worker
only in Node with made-up Cloudflare fields, `access_log` only on a made-up log.

Hosting alone is no reason to block: VPN users, companies and good bots are there too.

## Traps

- A DNS blocklist answer counts only as `127.0.0.x`. `127.255.255.x` means refused, any other
  address a parked domain.
- Spamhaus refuses public resolvers: Cloudflare answers `127.255.255.254`, Google "not
  listed" for every address. Use your own resolver or the free DROP list.
- A failed lookup counts as "not listed" in the snippets: they fail open.
- `ipasn.net` takes the address as written, all others want it reversed.
- FireHOL level 1 contains private networks and locks out your LAN.
- Rate limits by address are easy to dodge, by /24 and /48 less so. Behind a proxy use the real
  client address, or one limit hits everyone.
- Headers are only a hint: they are easy to fake and some privacy tools remove them.
- X4BNet counts Private Relay as VPN, those are iPhone users at home.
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

`countries.nerd.dk`, `cbl.abuseat.org`, `bl.emailbasura.org`, `dnsbl.ahbl.org` and
`sip.invaluement.com` are gone or answer yes to everything. `sorbs.net` no longer answers.

IP info APIs with tight limits, scanning visitors, and `bgp.tools` tags as hosting list (38% home
networks) are left out on purpose.

`data/` is rebuilt with `python generate.py iplore-full.ipl` in under a minute.
