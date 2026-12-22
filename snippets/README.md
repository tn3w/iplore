# Snippets

Quick decisions about an IP address without an IP info API, for IPv4 and IPv6 unless noted.
No dependencies: copy a file with what it reads from `data/`, the ones that download also need
[lists.py](python/lists.py). Python 3.12+, JavaScript for Workers, Go, shell. For complete
answers use the [iplore database](../README.md), for a ready blocklist its daily
[`blocklist.netset`](https://ip.tn3w.dev/downloads/blocklist.netset) (7 MB).

Start at the top: every step further down costs more time or trust.

## Offline: no request at all

| question | snippet | needs |
| --- | --- | --- |
| Home, mobile, hosting, VPN, business, public? Which country? | [offline.py](python/offline.py) | 1 to 1.3 MB for each table |
| Hosting? | [hosting_bitmap.py](python/hosting_bitmap.py) | 2 KB, one bit for each IPv4 /16 |
| Hosting, AS number known? | [hosting_asns.txt](data/hosting_asns.txt) | 6 KB, for Cloudflare, nginx, MaxMind |

`offline.py` reads two sets of tables, by IPv4 /24 and IPv6 /48:

- `sources_*` is made from the original sources: routes of [iptoasn.com](https://iptoasn.com),
  operators of PeeringDB and bgp.tools, four hosting lists, X4BNet, countries of DB-IP.
- `iplore_*` is made from iplore and finer about mobile and home networks.

## Your own signals: what the server sees anyway

| question | snippet | reads |
| --- | --- | --- |
| Bot at the edge? | [worker.js](javascript/worker.js) | Cloudflare's AS number, country, protocol, headers |
| Browser or a script that claims to be one? | [request_headers.py](python/request_headers.py) | request headers, over HTTPS |
| Which networks only cause errors? | [access_log.py](python/access_log.py) | access log, by /24 and /48 |
| Too many errors from one network? | [guard.go](go/guard.go), [haproxy.cfg](config/haproxy.cfg) | answers, by /24 and /48 |
| Too many requests from one network? | [nginx_limits.conf](config/nginx_limits.conf), [haproxy.cfg](config/haproxy.cfg) | requests, by /24 and /48 |

## Small downloads: a list in memory

`lists.py` keeps every download for a day in `~/.cache/ip-lists`.

| question | snippet | downloads |
| --- | --- | --- |
| Allow, challenge or block? | [block_list.py](python/block_list.py) | 24 lists, 30 MB, 5 seconds to load |
| Drop attackers in the firewall | [nftables.sh](shell/nftables.sh) | 6 lists, 1 MB |
| Drop whole countries | [block_countries.sh](shell/block_countries.sh) `kp ru` | ipdeny.com |
| Let only Cloudflare reach the web server | [only_cloudflare.sh](shell/only_cloudflare.sh) | Cloudflare |
| Who is the client behind the proxies? | [client_address.py](python/client_address.py) | Cloudflare |
| AS number, operator, run by criminals? | [ip2asn.py](python/ip2asn.py) | iptoasn.com, Spamhaus ASN-DROP, 11 MB |
| Which cloud, VPN, Private Relay, WARP, GitHub, Stripe? | [named_ranges.py](python/named_ranges.py) | official lists, 20 MB |
| Real Googlebot, GPTBot, ClaudeBot? | [claimed_crawler.py](python/claimed_crawler.py) | official lists, 1 to 32 KB |
| Spammer or disposable email at the signup form? | [signup.py](python/signup.py) | StopForumSpam, 2 MB |
| Who is behind the busiest addresses of a log? | [log_report.py](python/log_report.py) | the lists above |
| Hosting? | [hosting_ranges.py](python/hosting_ranges.py), [nginx_hosting.sh](shell/nginx_hosting.sh) | X4BNet, 1 MB |

## Live over HTTP and whois: no key

| question | snippet | asks | published limit |
| --- | --- | --- | --- |
| Everything about an address | [iplore_live.py](python/iplore_live.py) | ip.tn3w.dev | 1,000 in 10 seconds |
| Spammer, how sure? | [spammer_live.py](python/spammer_live.py) | StopForumSpam, 15 at once | not found |
| Route, prefix, RPKI | [route.py](python/route.py) | RIPEstat | 8 at once, register above 1,000 a day |
| All networks of an AS number | [asn_networks.sh](shell/asn_networks.sh) | RIPEstat | the same |
| Where to report abuse? | [abuse_contact.py](python/abuse_contact.py) | RDAP of the registries | a few a minute |
| Hosting, a whole log? | [hosting_bulk.py](python/hosting_bulk.py), [is_hosting.sh](shell/is_hosting.sh) | Team Cymru | a few thousand a run |

More without a key that answered on 2026-12-22, no snippet:

| service | tells | mind |
| --- | --- | --- |
| `whois -h bgp.tools " -v 8.8.8.8"` | AS number, prefix, operator | many at once with `begin` and `end` |
| `onionoo.torproject.org/details?search=` | Tor relay, flags, exit rules | send `If-Modified-Since` |
| `isc.sans.edu/api/ip/8.8.8.8?json` | attacks seen by DShield, lists | contact in the user agent, non-commercial license, wrong answers for IPv6 |
| `api.asrank.caida.org/v2/restful/asns/3320` | size and rank of an operator | |
| `www.peeringdb.com/api/net?asn=3320` | kind of operator, peering | |
| `api.blocklist.de/api.php?ip=` | attacks and reports | IPv4 |
| `internetdb.shodan.io/8.8.8.8` | open ports, tags | non-commercial use |

## DNS: fresh, but a question for every visitor

| question | snippet | asks |
| --- | --- | --- |
| Allow, challenge or block? | [block_dns.py](python/block_dns.py), [is_listed.sh](shell/is_listed.sh) | 7 (shell: 4) blocklists, hardly any IPv6 |
| Is my own server listed? | [am_i_listed.sh](shell/am_i_listed.sh) | 8 blocklists, IPv4 |
| Tor exit? | [tor_exit.py](python/tor_exit.py) | Tor Project, IPv4 |
| Real Googlebot? | [real_crawler.py](python/real_crawler.py) | your resolver, twice |
| Hosting or home? | [reverse_name.py](python/reverse_name.py) | your resolver |
| Hosting? | [hosting_asn.py](python/hosting_asn.py) | Team Cymru |
| AS number, Tor, blocklists in JavaScript | [lookups.js](javascript/lookups.js) | the same over HTTPS |

```sh
python python/block_list.py 185.220.101.1   # block
python python/offline.py 2a01:4f8::1        # hosting DE, from both sets
```

## Agreement with iplore

Share of up to 1,000 random addresses per group that get a yes (live: 100), 2026-12-22. `risky`,
`vpn` and `tor` come from iplore's blocklist, the rest is random and includes real attackers.
Repeat with `python python/check.py iplore-full.ipl`.

| IPv4 | home | mobile | hosting | vpn | risky | tor |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `block_list` challenges or blocks | 0.9% | 0.3% | 2.2% | 89% | 93% | 100% |
| `block_list` blocks | 0% | 0.2% | 0.3% | 1% | 7% | 12% |
| `signup` | 0.3% | 0.1% | 0.5% | 62% | 15% | 78% |
| `ip2asn` says criminal | 0% | 0% | 0.8% | 6% | 2% | 0% |
| `named_ranges`, any | 0% | 0% | 30% | 54% | 21% | 3% |
| `hosting_ranges` | 0% | 0% | 71% | 89% | 42% | 56% |
| `hosting_bitmap` | 0.3% | 0.2% | 83% | 45% | 36% | 29% |
| `offline` from sources says hosting | 13% | 0.1% | 80% | 52% | 48% | 65% |
| `offline` from sources says home | 75% | 60% | 3% | 0.3% | 36% | 5% |
| `offline` from sources says mobile | 0.2% | 24% | 0% | 0% | 0.6% | 0% |
| `offline` from sources, same country | 99.7% | 99% | 92% | 96% | 97% | 92% |
| `block_dns` challenges or blocks | 1% | 1% | 0% | 32% | 52% | 100% |
| `block_dns` blocks | 0% | 0% | 0% | 9% | 20% | 76% |
| `hosting_asn` | 0% | 0% | 85% | 88% | 35% | 53% |
| `reverse_name` says hosting | 0% | 0% | 25% | 2% | 15% | 17% |
| `reverse_name` says home | 28% | 22% | 1% | 1% | 20% | 2% |
| `tor_exit` | 0% | 0% | 0% | 0% | 0% | 100% |

| IPv6 | home | mobile | hosting | vpn | risky |
| --- | ---: | ---: | ---: | ---: | ---: |
| `block_list` challenges or blocks | 0.1% | 0% | 2% | 32% | 78% |
| `block_list` blocks | 0.1% | 0% | 0.1% | 0.7% | 74% |
| `signup` | 0% | 0% | 0.1% | 13% | 34% |
| `hosting_ranges` | 0.5% | 0% | 28% | 87% | 44% |
| `offline` from sources says hosting | 11% | 0.3% | 54% | 62% | 46% |
| `offline` from sources says mobile | 0% | 40% | 0% | 0% | 0% |
| `offline` from sources, same country | 98% | 99% | 90% | 96% | 93% |

This is agreement, not accuracy: iplore reads most of these lists too. Many mobile networks count
as home in the source tables, because their operators sell both. `ip2asn` finds few addresses on
purpose, it names only networks that Spamhaus calls criminal.

97% or more of Googlebot's and 93% of Bingbot's official ranges also pass `real_crawler`. Headless
Chromium shows up in `request_headers` by its name, Chromium and Firefox pass, `curl` posing as
Chrome raises four suspicions. The nftables, nginx and HAProxy files ran for real, the Worker
only in Node with made-up Cloudflare fields, the log readers only on made-up logs.

Hosting or VPN alone is no reason to block: companies, travellers and good bots are there too.

## Traps

- A DNS blocklist answer counts only as `127.0.0.x`. `127.255.255.x` means refused, any other
  address a parked domain.
- Spamhaus refuses public resolvers: Cloudflare answers `127.255.255.254`, Google "not
  listed" for every address. Use your own resolver or the free DROP list.
- A failed lookup counts as "not listed" in the snippets: they fail open.
- FireHOL level 1 contains private networks and locks out your LAN.
- `bl.fmb.la` allows 100,000 questions a day and no public display of its answers.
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

`dnsbl.justspam.org` asks not to be used for scoring.

`countries.nerd.dk`, `cbl.abuseat.org`, `bl.emailbasura.org`, `dnsbl.ahbl.org` and
`sip.invaluement.com` are gone or answer yes to everything. `sorbs.net` no longer answers.

IP info APIs with tight limits, scanning visitors, and `bgp.tools` tags as hosting list (38% home
networks) are left out on purpose.

## Rebuild `data/`

```sh
python python/build_from_sources.py 2026-12       # month of the DB-IP file
python python/build_from_iplore.py folder         # with iplore-{traffic,anonymizer,country}.mmdb
```

The second one needs `pip install maxminddb`. Countries in `sources_countries` are from
[DB-IP](https://db-ip.com), CC BY 4.0.
