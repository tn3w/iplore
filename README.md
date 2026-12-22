<p align="center">
  <img src=".github/header.svg" width="100%" alt="iplore: offline IP lookup from one file">
</p>

<p align="center">
  <a href="https://github.com/tn3w/iplore/releases/latest"><img src="https://img.shields.io/github/v/release/tn3w/iplore?filter=db-*&label=database" alt="database"></a>
  <a href="https://github.com/tn3w/iplore/actions/workflows/ci.yml"><img src="https://github.com/tn3w/iplore/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/tn3w/iplore" alt="license"></a>
  <a href="https://mcptry.com/servers/dev.tn3w/ip"><img src="https://mcptry.com/badge/dev.tn3w/ip" alt="mcptry"></a>
</p>

```sh
cargo install --git https://github.com/tn3w/iplore reader
curl -LO https://github.com/tn3w/iplore/releases/latest/download/iplore-full.ipl

iplore iplore-full.ipl 1.1.1.1
```

```json
{
  "place": {"lat": -33.8679, "lon": 151.2073, "accuracy": 100, "confidence": 60,
    "city": {"name": "Sydney", "timezone": "Australia/Sydney"},
    "country": {"code": "AU", "name": "Australia", "currency": "AUD"}},
  "network": {"asn": 13335, "handle": "CLOUDFLARENET", "prefix": 24, "rpki": "valid",
    "operator": {"company": "Cloudflare, Inc.", "category": "cdn",
      "abuse_email": "abuse@cloudflare.com"}},
  "abuse": {"risk": null, "service": null, "flags": ["anycast"]}
}
```

Quick check and free API without installing anything: [ip.tn3w.dev](https://ip.tn3w.dev/). The files
below are also at `https://ip.tn3w.dev/downloads/<file>`.

[![Run in Postman](https://run.pstmn.io/button.svg)](https://god.gw.postman.com/run-collection/60993900-3bff541e-f669-4221-a410-90ee3b35fee1?action=collection%2Ffork&source=rip_markdown&collection-url=entityId%3D60993900-3bff541e-f669-4221-a410-90ee3b35fee1%26entityType%3Dcollection%26workspaceId%3D61ef819d-90b0-44c4-b83b-412733065f77)

Every request of the API, also as [postman.json](postman.json) to import.

Agents can use the free MCP server `https://ip.tn3w.dev/mcp`, no login:

[![Add to Cursor](https://cursor.com/deeplink/mcp-install-dark.svg)](https://cursor.com/en/install-mcp?name=ip&config=eyJ1cmwiOiJodHRwczovL2lwLnRuM3cuZGV2L21jcCJ9)
[![Add to VS Code](https://img.shields.io/badge/VS_Code-Add_MCP_server-0098FF)](https://vscode.dev/redirect/mcp/install?name=ip&config=%7B%22type%22%3A%22http%22%2C%22url%22%3A%22https%3A%2F%2Fip.tn3w.dev%2Fmcp%22%7D)

```sh
claude mcp add --transport http ip https://ip.tn3w.dev/mcp
```

Missing values are `null`. Reserved addresses (private, loopback, …) answer nothing.
IPv4, IPv6, v4-mapped, `[addr]:port` and `%zone` are accepted (no surrounding whitespace);
anything else is an invalid address (CLI exit 2).

## CLI

| command | does |
| --- | --- |
| `iplore <file> <address>` | JSON answer |
| `iplore <file> --about` | fields, vocabularies, sources, licenses |
| `iplore <file> --bench` | open time, cold and warm lookups, peak memory |
| `iplore <file>.rdns <ipv4>` | `{"ip": …, "ptr": [...]}` from `rdns-v4.rdns` |

## Python, JavaScript, edge

```sh
release=https://github.com/tn3w/iplore/releases
pip install iplore --no-index -f $release/expanded_assets/bindings   # Python 3.9+
curl -LO $release/download/bindings/iplore.tgz && npm install ./iplore.tgz   # Node, Bun, Deno, Workers
```

```python
iplore.open("iplore-full.ipl").lookup("1.1.1.1")["network"]["asn"]  # 13335
```

```ts
(await open(await fetch(url))).lookup("1.1.1.1").network?.asn;  // 13335
```

Workers setup and a full example: [CONTRIBUTING](.github/CONTRIBUTING.md#edge-workers).

## Downloads

Built every day, newest 3 releases kept. `rdns-v4.rdns` is new every Sunday.
`releases/latest/download/<file>` always points at the current build. Verify with
`sha256sum -c SHA256SUMS --ignore-missing` or `gh attestation verify <file> -R tn3w/iplore`.

| file | use case | `.ipl` | `.mmdb` |
| --- | --- | ---: | ---: |
| `iplore-full` | IP intelligence, everything | 19.8 MB | 304 MB |
| `iplore-place` | geolocation, geo-routing, analytics | 6.8 MB | 67 MB |
| `iplore-country` | country blocking, compliance, localization | 0.5 MB | 5.6 MB |
| `iplore-network` | ASN and operator lookup, abuse contacts | 6.1 MB | 42 MB |
| `iplore-traffic` | bot and fraud triage: ASN, hosting / residential / mobile | 1.8 MB | 28 MB |
| `iplore-anonymizer` | detect VPN, proxy, Tor, private relay | 2.2 MB | 78 MB |
| `iplore-abuse` | risk scoring: services, providers, threat risk | 5.2 MB | 165 MB |
| `blocklist.netset` | web server protection: 420k CIDRs for nginx, ipset, nftables | 7.3 MB | |
| `rdns-v4.rdns` | reverse DNS: every IPv4 PTR record, [newer ones](https://ip.tn3w.dev/downloads/rdns/v4/) on ip.tn3w.dev | 254 MB | |
| [`rdns-v6.tsv.zst`](https://ip.tn3w.dev/downloads/rdns-v6.tsv.zst) | reverse DNS of IPv6: address, tab, name. Only on ip.tn3w.dev, grows daily while our scan walks `ip6.arpa` | | |

Every `.ipl` also ships as a MaxMind DB (`.mmdb`, same answer, IPv4 also under
`::ffff:0:0/96`) for any MaxMind reader: `mmdblookup`, `maxminddb` in Python, Go, Java,
Rust, nginx `geoip2`, Caddy, Traefik. It is uncompressed for fast random access, hence
larger.

```python
maxminddb.open_database("iplore-full.mmdb").get("1.1.1.1")["network"]["asn"]  # 13335
```

Need another cut? `builder abuse.service=tor_exit_node` builds an 11 KB Tor-only file,
see [CONTRIBUTING](.github/CONTRIBUTING.md).

Only need a quick yes or no, without a database? [Snippets](snippets/README.md) decide
hosting, mobile, country, crawler or block offline, from your own logs or a small list.

## Fields

| group | fields |
| --- | --- |
| `place` | `lat` `lon` `accuracy` (km) `confidence` (0–100), `city`, `region`, `country` |
| `network` | `asn` `handle` `prefix` `rir` `year` `rpki` `users` `mobile_code` `risk`, `operator` |
| `abuse` | `risk` `threat` `reports` `last_seen_days` `service` `evidence` `provider` `user_type` `flags` |

49 fields in total, `iplore <file> --about` lists them.

## Web servers

Caddy, Traefik and nginx add `X-Iplore-Country`, `-Asn`, `-Category`, `-Risk`, `-Service`
and `-Provider` upstream and answer `403` on a match. Bad rules or an unreadable client
address fail closed. Rules: `block_risk`, `block_service`, `block_country`,
`allow_country`, `block_category`, `allow_provider` (lists comma-separated in the query
string, space-separated in Caddy).

Caddy runs a module:

```sh
xcaddy build --with github.com/tn3w/iplore/integrations/caddy
```

```caddyfile
example.com {
	iplore * iplore-full.ipl {
		block_risk 0.5
		block_service tor_exit_node
	}
	reverse_proxy localhost:3000
}
```

nginx and Traefik ask the `iplore-server` sidecar, rules go in the query string:

```sh
go install github.com/tn3w/iplore/integrations/iplore-server@latest
iplore-server -file iplore-full.ipl   # listens on 127.0.0.1:8080
```

```nginx
location = /_iplore {
    internal;
    proxy_pass http://127.0.0.1:8080/?block_risk=0.5&block_service=tor_exit_node;
    proxy_pass_request_body off;
    proxy_set_header Content-Length "";
    proxy_set_header X-Forwarded-For $remote_addr;
}

location / {
    auth_request /_iplore;
    auth_request_set $iplore_country $upstream_http_x_iplore_country;
    proxy_set_header X-Iplore-Country $iplore_country;
    proxy_pass http://localhost:3000;
}
```

```yaml
# Traefik dynamic config, add the middleware to your routers
http:
  middlewares:
    iplore:
      forwardAuth:
        address: http://127.0.0.1:8080/?block_risk=0.5&block_service=tor_exit_node
        trustForwardHeader: true
        authResponseHeaders: [X-Iplore-Country, X-Iplore-Asn, X-Iplore-Risk]
```

Behind a load balancer or CDN, trust it so the real client is judged: Caddy
`trusted_proxies <cidr>` in the `iplore` block, nginx `set_real_ip_from <cidr>` +
`real_ip_header X-Forwarded-For`, Traefik entrypoint `forwardedHeaders.trustedIPs`.
The sidecar trusts loopback (`-trusted`, default `127.0.0.0/8,::1/128`); if it runs
elsewhere, list the proxy's address there.

Rules, setup and tests: [CONTRIBUTING](.github/CONTRIBUTING.md#integrations).

## Performance

Single thread.

| build | warm lookups/s |
| --- | ---: |
| full | 256k |
| place | 700k |
| country | 3.3M |
| Tor exits (custom) | 7.8M |

Open 0.4–3.5 ms, cold lookup 0.2 µs–0.58 ms, peak memory 16–215 MB.

## Accuracy

- Against held-out operator geofeeds: city 77.1% (v4), 74.1% (v6); country 96.5%, 96.4%,
  tested on 122,000 ranges of thousands of operators
- Each answer carries `confidence` and `accuracy`, filter on them
- `risk` is a signal from 427 feeds weighted by threat, age and quality, not a verdict

## Data and license

**Free for commercial and non-commercial use.** One database for everybody: no paid edition, no
key, no account, no "contact sales". Put it into a product, a firewall, a shop or a school project,
offline and without a limit on lookups. We know of no term that forbids commercial use in any of its 461 sources;
those that did were replaced by open ones or left out.

What you owe in return is small:

- Name the sources that ask for it: [LICENSES](data/LICENSES) lists the credits, the header of every
  file does too.
- Share an adapted database under the same license where a source asks for it (CC BY-SA, GPL).
- Replace old copies: MaxMind wants outdated data deleted within 30 days. A new build comes daily.

273 sources allow commercial use in their license. The other 188 state none, mostly operators that
publish their own addresses for others to use. The list marks them, ask them if your lawyers want it
in writing. Code is [MIT](LICENSE).

## Contributing

Build from source, data files, scoring and file format:
[CONTRIBUTING.md](.github/CONTRIBUTING.md). New feed ideas: open an issue with URL and
license.

## Website

`site/` is the website and API of ip.tn3w.dev: addresses, networks, companies, domains and places,
and how they are connected. `src/lib.rs` exposes its routes as an `axum::Router` that reloads the
files when they change, `src/main.rs` runs it on its own. `atlas.db` is built by
[atlas](.github/CONTRIBUTING.md#atlas):

```sh
cd site
cargo run --release -- ../iplore-full.ipl ../atlas.db rdns   # http://127.0.0.1:8000
curl http://127.0.0.1:8000/lookup/1.1.1.1
```
