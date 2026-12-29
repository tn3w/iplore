<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/header-dark.svg">
    <img src=".github/header.svg" width="100%" alt="iplore: who is behind an IP address? One offline file answers. Free for commercial use.">
  </picture>
</p>

<p align="center">
  <a href="#free-for-commercial-use"><img src="https://img.shields.io/badge/commercial_use-yes-00875a" alt="commercial use: yes"></a>
  <a href="https://github.com/tn3w/iplore/releases/latest"><img src="https://img.shields.io/github/v/release/tn3w/iplore?filter=db-*&label=database&color=2448e8" alt="database"></a>
  <a href="https://github.com/tn3w/iplore/actions/workflows/ci.yml"><img src="https://github.com/tn3w/iplore/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://www.bestpractices.dev/projects/18746"><img src="https://www.bestpractices.dev/projects/18746/badge" alt="OpenSSF Best Practices"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/tn3w/iplore?label=code" alt="code license"></a>
  <a href="https://mcptry.com/servers/dev.tn3w/ip"><img src="https://mcptry.com/badge/dev.tn3w/ip" alt="mcptry"></a>
  <a href="https://m8ven.ai/mcp/tn3w/iplore?s=readme"><img src="https://m8ven.ai/badge/mcp/tn3w/iplore" alt="M8ven Score"></a>
</p>

<p align="center">
  <a href="https://ip.tn3w.dev/"><b>Try it</b></a> ·
  <a href="#download">Download</a> ·
  <a href="#use-it">Use it</a> ·
  <a href="https://ip.tn3w.dev/docs">API</a> ·
  <a href="#accuracy">Accuracy</a> ·
  <a href=".github/CHANGELOG.md">Changes</a> ·
  <a href=".github/CONTRIBUTING.md">Contributing</a> ·
  <a href=".github/SECURITY.md">Security</a>
</p>

iplore tells you where an IP address is, who runs it, whether it is a VPN, proxy or Tor exit, and
whether it attacked somebody. All of it is in one 22 MB file on your own machine: no request leaves
it, and there is no limit. A new file comes several times a day.

```sh
cargo install --git https://github.com/tn3w/iplore iplore
curl -LO https://github.com/tn3w/iplore/releases/latest/download/iplore-full.ipl

iplore iplore-full.ipl 185.220.101.34
```

```jsonc
{ // shortened
  "place": {"city": {"name": "Brandenburg an der Havel"}, "country": {"code": "DE"},
    "confidence": 65},
  "network": {"asn": 60729, "handle": "TORSERVERS-NET", "prefix": 24, "rpki": "valid",
    "operator": {"company": "Stiftung Erneuerbare Freiheit", "category": "hosting",
      "abuse_email": "abuse@renewablefreedom.org"}},
  "abuse": {"anonymizer": "tor_exit_node", "risk": 0.93,
    "threat": "bruteforce", "last_seen_days": 3}
}
```

## Free for commercial use

Companies and everybody else get the same database: no paid edition, no key, no account. Put it into
your product, your firewall or your shop.

In return:

- **Name the sources that ask for it.** [LICENSES](data/LICENSES) lists the credits, so does the
  header of every file.
- **Share alike.** If you publish a changed database, some sources (CC BY-SA, GPL) want it under the
  same license. Running it behind your own service is not publishing it.
- **Stay up to date.** MaxMind wants outdated data deleted within 30 days.

Of 1,102 sources, 320 allow commercial use in their license. The other 782 state no license, mostly
operators that publish their own addresses for others to use. We know of none that forbids it: those
that did were replaced or left out. The list marks every source, ask those without a license if you
need it in writing. The code is [MIT](LICENSE).

One extra file, `iplore-noncommercial`, is **not** for commercial use. See
[below](#extra-file-for-non-commercial-use).

## Download

`https://github.com/tn3w/iplore/releases/latest/download/<file>` is always the newest, the same files
are at [ip.tn3w.dev/downloads](https://ip.tn3w.dev/downloads/).

| file | for | `.ipl` | `.mmdb` |
| --- | --- | ---: | ---: |
| `iplore-full` | everything below | 22 MB | 292 MB |
| `iplore-place` | geolocation, analytics | 9.9 MB | 90 MB |
| `iplore-country` | country rules, localization | 0.5 MB | 5.6 MB |
| `iplore-network` | ASN, company, abuse contact | 5.7 MB | 40 MB |
| `iplore-traffic` | home, mobile or hosting: bot and fraud checks | 1.5 MB | 13 MB |
| `iplore-anonymizer` | VPN, proxy, Tor, private relay | 2.3 MB | 83 MB |
| `iplore-abuse` | risk, threats, services, providers | 4.7 MB | 146 MB |
| `iplore-noncommercial` | [extra file](#extra-file-for-non-commercial-use), only for non-commercial use | 0.04 MB | 1 MB |
| `blocklist.netset` | 450,000 attacking networks for nftables, ipset, nginx, without shared services such as mail senders and monitoring | 8 MB | |
| `networks.csv` | every AS number: company, category, country, abuse contact, risk | about 11 MB | |
| `company-addresses.csv` | registered address of companies with an AS number, from 24 public registers | about 3 MB | |
| `relations.csv.gz` | customers and peers of every network | 0.7 MB | |
| `routes.csv.gz` | every announced block with RPKI state, one row for every AS number that announces it | about 5 MB | |
| `clouds.csv` | ranges of clouds and CDNs with provider and region, or the city if the provider publishes only that. Empty for CDNs and those that publish neither, such as OVHcloud | about 4 MB | |
| `anonymizers.csv.gz` | ranges of VPNs, proxies, Tor and private relays with the name of the provider. Empty if the source lists only addresses | about 11 MB | |
| `crawlers.csv`, `services.csv` | ranges with the name of the crawler, or of the online service such as mail senders, webhooks and ChatGPT fetching a page for a user | about 0.2 and 0.3 MB | |
| `tor.netset`, `vpn.netset`, `proxies.netset`, `relays.netset` | one list each: Tor exits, VPNs, proxies, private relays | about 0.03, 2.3, 52 and 1.1 MB | |
| `hosting.netset`, `crawlers.netset`, `scanners.netset` | one list each: servers, verified crawlers, scanners. CDNs, crawlers and mail services in clouds are no servers here | about 5.6, 0.1 and 3.5 MB | |
| [`disposable-domains.csv.gz`](https://ip.tn3w.dev/downloads/disposable-domains.csv.gz) | 310,000 disposable email domains with evidence, status and service, new every day. Also as [`.txt`](https://ip.tn3w.dev/downloads/disposable-domains.txt), and [`-strict.txt`](https://ip.tn3w.dev/downloads/disposable-domains-strict.txt) with the 70,000 to block at a signup | about 3 MB | |
| [`disposable-mail-servers.csv`](https://ip.tn3w.dev/downloads/disposable-mail-servers.csv), [`mail-providers.csv`](https://ip.tn3w.dev/downloads/mail-providers.csv) | mail servers of throwaway services, and domains of mailboxes, forwarding services and internet providers | about 0.1 and 0.2 MB | |
| `countries.tar.gz` | one list of blocks for every country, such as `de.netset` | about 4 MB | |
| `rdns-v4.rdns` | reverse DNS of all IPv4 addresses, new on Sundays | 253 MB | |
| [`rdns-v6.tsv.zst`](https://ip.tn3w.dev/downloads/rdns-v6.tsv.zst) | reverse DNS of IPv6 as found so far, only on ip.tn3w.dev | | |

`.ipl` is small and read by iplore. `.mmdb` has the same answers for every MaxMind reader, also
for private and other reserved addresses (`special`), so it replaces a GeoIP file without new code. Only
fields that are null are left out. Check a download with
`sha256sum -c SHA256SUMS --ignore-missing` or `gh attestation verify <file> -R tn3w/iplore`.

Need only a part? `builder abuse.service=tor_exit_node` makes a file with nothing but Tor exits, see
[selections](.github/CONTRIBUTING.md#selections).

### Extra file for non-commercial use

`iplore-noncommercial` holds data that no other file has, from sources that forbid commercial use: more
attackers (DShield, Turris), botnet servers (C2IntelFeeds) and measured anycast networks (LACeS). It
knows only `risk`, `threat`, `reports`, `last_seen_days` and the flag `anycast`. Ask both files, and
take the higher risk:

```python
import iplore

files = [iplore.open(f"iplore-{name}.ipl") for name in ("full", "noncommercial")]
risk = max(file.lookup("1.14.181.139")["address_risk"] or 0 for file in files)
```

An address is anycast if one of the files says so. All other fields come from the normal file. The
license is [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/): pass the file on and
show its answers in a free service, but not for money, and name the [sources](data/LICENSES). You may
combine both files for yourself. Do not publish them merged into one, their licenses do not allow it.

## Use it

Every package reads the file offline and also asks the free API online, without a key:

| Language | Install | Guide |
| --- | --- | --- |
| Python | `pip install iplore` | [bindings/python](crates/bindings/python) |
| JavaScript in browsers, Node, Bun, Deno, Workers | `npm install iplore-js` | [bindings/js](crates/bindings/js) |
| Rust, command line | `cargo add iplore`, `cargo install iplore` | [reader](crates/reader) |
| Go | `go get github.com/tn3w/iplore/go` | [go](go) |

```python
import iplore

iplore.open("iplore-full.ipl").lookup("1.1.1.1")["network"]["asn"]  # 13335, offline
iplore.lookup("1.1.1.1")["ptr"]  # ["one.one.one.one"], online
```

**Any MaxMind reader**: Python, Go, Java, PHP, Rust, nginx `geoip2`

```python
maxminddb.open_database("iplore-full.mmdb").get("1.1.1.1")["network"]["asn"]  # 13335
```

**AI agents** through the free MCP server `https://ip.tn3w.dev/mcp`, no login

[![Add to Cursor](https://cursor.com/deeplink/mcp-install-dark.svg)](https://cursor.com/en/install-mcp?name=ip&config=eyJ1cmwiOiJodHRwczovL2lwLnRuM3cuZGV2L21jcCJ9)
[![Add to VS Code](https://img.shields.io/badge/VS_Code-Add_MCP_server-0098FF)](https://vscode.dev/redirect/mcp/install?name=ip&config=%7B%22type%22%3A%22http%22%2C%22url%22%3A%22https%3A%2F%2Fip.tn3w.dev%2Fmcp%22%7D)

```sh
claude mcp add --transport http ip https://ip.tn3w.dev/mcp
```

**HTTP**, without installing anything: 1,000 requests in 10 seconds

```sh
curl https://ip.tn3w.dev/lookup/1.1.1.1
curl https://ip.tn3w.dev/api/domain/paypal.com/similar
curl https://ip.tn3w.dev/api/email/yopmail.com
curl --data-binary @access.log https://ip.tn3w.dev/api/summary
```

The API and the MCP server also find websites by the services, DNS or mail they use and networks by
category and country, recognize [disposable email domains](https://ip.tn3w.dev/email), check the DNS and mail settings of a domain, read DNS records, estimate the way
between two networks, find names that imitate a domain and sum up who is in a log. The text of a log is
not stored. Lists also come as CSV with `?format=csv`.

[![Run in Postman](https://run.pstmn.io/button.svg)](https://god.gw.postman.com/run-collection/60993900-3bff541e-f669-4221-a410-90ee3b35fee1?action=collection%2Ffork&source=rip_markdown&collection-url=entityId%3D60993900-3bff541e-f669-4221-a410-90ee3b35fee1%26entityType%3Dcollection%26workspaceId%3D61ef819d-90b0-44c4-b83b-412733065f77)

**On your website**: a few lines of [JavaScript](https://ip.tn3w.dev/snippets) show the country, city or
provider of a visitor. [Badges](https://ip.tn3w.dev/badges) put facts about an address, network, website or
company into a README:

[![github.com](https://ip.tn3w.dev/badge/domain/github.com.svg?size=banner)](https://ip.tn3w.dev/domain/github.com)

**A quick yes or no** without a database: [snippets](snippets/README.md) recognize hosting, mobile
networks, countries and crawlers from a small list or your own logs.

### In front of your website

Caddy, nginx and Traefik can block visitors by risk, service, country or category, and pass
`X-Iplore-Country`, `-Asn`, `-Category`, `-Risk`, `-Service` and `-Provider` on to your application.
They read the database on your server and ask nobody else about your visitors.

**Caddy**: build it with the plugin, then add `iplore` to your site

```sh
xcaddy build --with github.com/tn3w/iplore/integrations/caddy
```

```caddyfile
example.com {
	iplore * /var/lib/caddy/iplore-full.ipl {
		update
		block_risk 0.5
		block_service tor_exit_node
	}
	reverse_proxy localhost:3000
}
```

**nginx and Traefik** ask `iplore-server`, a small service on the same machine:

```sh
go install github.com/tn3w/iplore/integrations/iplore-server@latest
sudo install "$(go env GOPATH)/bin/iplore-server" /usr/local/bin/
sudo curl -fLo /etc/systemd/system/iplore-server.service \
  https://raw.githubusercontent.com/tn3w/iplore/master/integrations/iplore-server/iplore-server.service
sudo systemctl enable --now iplore-server
```

`update` downloads a missing database and looks for a newer one every 6 hours. Nothing has to be
restarted. Without `update`, replace the file yourself, it is read again within 5 seconds.

<details>
<summary>nginx</summary>

```sh
sudo curl -fL --remote-name-all --output-dir /etc/nginx \
  https://raw.githubusercontent.com/tn3w/iplore/master/integrations/nginx/iplore_{check,headers}.conf
```

```nginx
upstream iplore {
    server 127.0.0.1:8080;
    keepalive 16;
}

server {
    listen 80;

    location = /_iplore {
        internal;
        proxy_pass http://iplore/?block_risk=0.5&block_service=tor_exit_node;
        proxy_set_header X-Forwarded-For $remote_addr;
        include iplore_check.conf;
    }

    location / {
        auth_request /_iplore;
        include iplore_headers.conf;
        proxy_set_header Host $host;
        proxy_pass http://localhost:3000;
    }
}
```

`iplore_headers.conf` sets headers, so nginx ignores each `proxy_set_header` outside of this
`location`: repeat those you need.

</details>

<details>
<summary>Traefik</summary>

```yaml
# dynamic config, add the middleware to your routers
http:
  middlewares:
    iplore:
      forwardAuth:
        address: http://127.0.0.1:8080/?block_risk=0.5&block_service=tor_exit_node
        trustForwardHeader: true
        authRequestHeaders: [X-Forwarded-For]
        authResponseHeaders:
          - X-Iplore-Country
          - X-Iplore-Asn
          - X-Iplore-Category
          - X-Iplore-Risk
          - X-Iplore-Service
          - X-Iplore-Provider
```

List all six headers, a visitor can forge those that are missing. Set
`http.underscoreHeadersStrategy: delete` at the entrypoint, because many applications read
`X_Iplore_Country` as the same header.

If Traefik runs in a container, start `iplore-server` with `-listen` at an address the container
reaches and with the network of Traefik in `-trusted`, such as `-trusted 172.16.0.0/12`.

</details>

<details>
<summary>Behind a CDN or load balancer</summary>

Name its networks, or every visitor is judged by the address of the CDN:

- Caddy: `trusted_proxies` together with `trusted_proxies_strict` in the global `servers` options, or
  `trusted_proxies <cidr>` in the `iplore` block
- nginx: `set_real_ip_from <cidr>`, `real_ip_header X-Forwarded-For` and `real_ip_recursive on`
- Traefik: `forwardedHeaders.trustedIPs` at the entrypoint, and the same networks in
  `iplore-server -trusted 127.0.0.0/8,::1/128,<cidr>`

</details>

| rule | blocks |
| --- | --- |
| `block_risk` | addresses with this risk or more, above 0 and up to 1 |
| `block_service` | `tor_exit_node` `private_relay` `anonymous_vpn` `residential_proxy` `public_proxy` |
| `block_country`, `allow_country` | these countries, or all others: two-letter codes like `DE` |
| `block_category` | `residential` `cellular` `business` `hosting` `cdn` `content` `transit` `exchange` `infrastructure` `education` `government` `military` `non-profit` `search_engine_spider` `user_triggered_fetcher` |
| `allow_provider` | nothing: lets a provider like `Googlebot` through all other rules |
| `dry_run` | nothing: only logs who would be blocked, to try the rules first |

Several values are separated by spaces in Caddy and by commas in the query string, where `dry_run` is
written `dry_run=true`. Rules need `iplore-full.ipl`: a rule on a value that a smaller file lacks is
an error.

A wrong rule, an unreadable address or a stopped `iplore-server` blocks instead of letting through.
Caddy does not start with a wrong rule, `iplore-server` logs what is wrong. Private and local
addresses always pass, and `allow_country` lets addresses without a known country pass. This shows
what is known about an address and whether it is blocked (403) or not (204):

```sh
curl -i -H "X-Forwarded-For: 185.220.101.1" "http://127.0.0.1:8080/?block_risk=0.5"
```

More in [CONTRIBUTING](.github/CONTRIBUTING.md#integrations).

## What it knows

| group | fields |
| --- | --- |
| `place` | `lat` `lon` `accuracy` (km) `confidence` (% chance to be within 50 km) `city` `region` `country` |
| `network` | `asn` `handle` `prefix` `rir` `year` `rpki` `users` `mobile_code` `risk` `operator` |
| `abuse` | `risk` `threat` `reports` `last_seen_days` `anonymizer` `evidence` `provider` `cloud_region` `user_type` `flags` |

50 fields, `iplore <file> --about` lists them and every source. What is not known is `null`. For
private, loopback and all other reserved addresses `special` says what they are for.
The `.mmdb` files and packages up to 0.6.1 call `anonymizer` still `service`.

## Accuracy

- **Places** are tested in every build against 194,000 ranges that operators located themselves and that
  the build did not see, next to the free databases of others. Every answer has its own `confidence`.

  | IPv4 / IPv6 | iplore | MaxMind GeoLite | DB-IP Lite | IPinfo Lite |
  | --- | --- | --- | --- | --- |
  | right country | 98.5% / **98.8%** | **98.8%** / 98.0% | 90.7% / 78.2% | 98.7% / 89.3% |
  | within 50 km | **90.6% / 92.0%** | **90.6%** / 91.1% | 43.5% / 31.9% | – |
  | right city | 85.2% / 77.6% | **85.3% / 79.6%** | 29.2% / 26.3% | – |

  Tested on December 29, 2026. iplore builds on the other three and adds what networks publish; the
  others may have known the hidden ranges already.
- **Risk** comes from 1,020 lists, weighted by threat, age and quality. It is a hint, not a verdict: of
  the addresses reported for forum spam or as malware servers elsewhere, it knows about a third.
- **Homes and offices** are harder than the ranges above: of 24,700 RIPE Atlas probes, whose
  owners told where they are, 73% are within 50 km (December 24, 2026). Many providers hand out the same
  addresses across a whole country. Never rely on a place for anything precise.
- **Speed** with the full file on one core, lookups per second: Rust 360,000, Go 230,000,
  Python 110,000 to 160,000, JavaScript 110,000. Keeping every answer in memory is slower.

[ip.tn3w.dev/sources](https://ip.tn3w.dev/sources) shows the age of every source and today's test.

## Build it yourself

In `crates/`, `builder` makes the databases, `atlas` the connections between networks, companies and
domains, `site` is the website and API of [ip.tn3w.dev](https://ip.tn3w.dev/), `reader` and `bindings`
read the files. [CONTRIBUTING](.github/CONTRIBUTING.md) explains sources, scoring and the file format.

Know a good source? [Open an issue](https://github.com/tn3w/iplore/issues/new) with its address and
license.
