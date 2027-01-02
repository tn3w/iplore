# All downloads

`https://github.com/tn3w/iplore/releases/latest/download/<file>` is always the newest, the same files
are at [ip.tn3w.dev/downloads](https://ip.tn3w.dev/downloads/).

| file | for | `.ipl` | `.mmdb` |
| --- | --- | ---: | ---: |
| `iplore-full` | everything below | 22 MB | 309 MB |
| `iplore-place` | geolocation, analytics | 9.7 MB | 87 MB |
| `iplore-country` | country rules, localization | 0.7 MB | 8.7 MB |
| `iplore-network` | ASN, company, abuse contact | 5.8 MB | 42 MB |
| `iplore-traffic` | home, mobile or hosting: bot and fraud checks | 1.5 MB | 13 MB |
| `iplore-anonymizer` | VPN, proxy, Tor, private relay | 2.3 MB | 83 MB |
| `iplore-abuse` | risk, threats, services, providers | 4.7 MB | 147 MB |
| `blocklist.netset` | 460,000 blocks with a risk of 0.40 or more, Tor exits among them. VPNs and proxies only if they reach it, the lists below hold all. Without shared services such as mail senders and monitoring | 8 MB | |
| `networks.csv` | every AS number: company, category, country, abuse contact, risk | about 11 MB | |
| `company-addresses.csv` | registered address of companies with an AS number, from public registers | about 3 MB | |
| `relations.csv.gz` | customers and peers of every network | 0.7 MB | |
| `routes.csv.gz` | every announced block with RPKI state, one row for every AS number that announces it | about 5 MB | |
| `clouds.csv` | ranges of clouds and CDNs with provider and region, or the city if the provider publishes only that. Empty for CDNs and those that publish neither, such as OVHcloud | about 3 MB | |
| `anonymizers.csv.gz` | ranges of VPNs, proxies, Tor and private relays with the provider: the brand, or the hosting network where no brand is known. Empty if the source lists only addresses | about 11 MB | |
| `crawlers.csv`, `services.csv` | ranges with the name of the crawler, or of the online service such as mail senders, webhooks and ChatGPT fetching a page for a user | about 0.2 and 0.6 MB | |
| `tor.netset`, `vpn.netset`, `proxies.netset`, `relays.netset` | one list each: Tor exits, VPNs, proxies, private relays | about 0.03, 2.2, 52 and 1.2 MB | |
| `hosting.netset`, `crawlers.netset`, `scanners.netset` | one list each: servers, verified crawlers, scanners. CDNs, crawlers and mail services in clouds are no servers here | about 7.7, 0.1 and 3.6 MB | |
| [`disposable-domains.csv.gz`](https://ip.tn3w.dev/downloads/disposable-domains.csv.gz) | 312,000 disposable email domains with evidence, status and service, new every day. Also as [`.txt`](https://ip.tn3w.dev/downloads/disposable-domains.txt), and [`-strict.txt`](https://ip.tn3w.dev/downloads/disposable-domains-strict.txt) with the 65,000 to block at a signup | about 3 MB | |
| [`disposable-mail-servers.csv`](https://ip.tn3w.dev/downloads/disposable-mail-servers.csv), [`mail-providers.csv`](https://ip.tn3w.dev/downloads/mail-providers.csv) | mail servers of throwaway services, and domains of mailboxes, forwarding services and internet providers | about 0.1 and 0.2 MB | |
| `countries.tar.gz` | one list of blocks for every country, such as `de.netset` | about 4 MB | |
| `rdns-v4.rdns` | reverse DNS of all IPv4 addresses, new on Sundays | 236 MB | |
| [`rdns-v4.tsv.xz`](https://ip.tn3w.dev/downloads/rdns-v4.tsv.xz) | the same as text, one `address<TAB>name` per line, sorted: 1.2 billion names, about 60 GB unpacked | about 1.6 GB | |
| [`rdns-v6.tsv.xz`](https://ip.tn3w.dev/downloads/rdns-v6.tsv.xz) | reverse DNS of IPv6 as found so far, the same format. Also as [`.tsv.zst`](https://ip.tn3w.dev/downloads/rdns-v6.tsv.zst), only on ip.tn3w.dev | about 19 MB | |

`.ipl` is small and read by iplore. `.mmdb` has the same answers for generic MMDB readers
such as `maxminddb`, also for private and other reserved addresses (`special`). The `geoip2` packages of
MaxMind refuse it, they only read MaxMind's own databases. Only fields that are null are left out.
Check a download with `sha256sum -c SHA256SUMS --ignore-missing` or `gh attestation verify <file> -R tn3w/iplore`. Take
`SHA256SUMS` from where the file came from. The mail files have no attestation.

The site compresses text files for those who ask, `curl --compressed` loads `proxies.netset` with
a fifth of the traffic. Netsets hold comments, IPv4 and IPv6: `grep -v '[#:]' tor.netset` keeps
the IPv4 blocks. `ipset` needs `maxelem` above its default of 65,536 for the larger lists.

Need only a part? `builder abuse.anonymizer=tor_exit_node` makes a file with nothing but Tor exits, see
[selections](CONTRIBUTING.md#selections).
