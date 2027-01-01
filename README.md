<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/header-dark.svg">
    <img src=".github/header.svg" width="100%" alt="iplore: location, network, company and abuse of any IP address">
  </picture>
</p>

<h3 align="center">One small offline file that tells you who is behind an IP address</h3>

<p align="center">
  <a href="#free-for-commercial-use"><img src="https://img.shields.io/badge/commercial_use-yes-00875a?style=flat-square&labelColor=15191c&color=00875a" alt="commercial use: yes"></a>
  <a href="https://github.com/tn3w/iplore/releases/latest"><img src="https://img.shields.io/github/v/release/tn3w/iplore?filter=db-*&label=database&style=flat-square&labelColor=15191c&color=2448e8" alt="database"></a>
  <a href="https://ip.tn3w.dev/ip/1.1.1.1"><img src="https://ip.tn3w.dev/badge/ip/1.1.1.1.svg?style=split&theme=light&show=company&dot=no&corner=0&color=007c89" alt="1.1.1.1 belongs to Cloudflare"></a>
  <a href="https://github.com/tn3w/iplore/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/tn3w/iplore/ci.yml?branch=master&label=CI&style=flat-square&labelColor=15191c&color=7a2fd0" alt="CI"></a>
  <a href="https://www.bestpractices.dev/projects/18746"><img src="https://img.shields.io/cii/level/18746?label=best%20practices&style=flat-square&labelColor=15191c&color=d81f78" alt="OpenSSF best practices"></a>
</p>

## Use it

```sh
pip install iplore
```

```python
import iplore

iplore.download("iplore-full.ipl")  # 22 MB, new several times a day
database = iplore.open("iplore-full.ipl")
database.lookup("185.220.101.34")["abuse"]["anonymizer"]  # "tor_exit_node"
```

| | install | guide |
| --- | --- | --- |
| Python | `pip install iplore` | [Python](crates/bindings/python) |
| JavaScript | `npm install iplore-js` | [JavaScript](crates/bindings/js) |
| Go | `go get github.com/tn3w/iplore/go` | [Go](go) |
| Rust | `cargo add iplore` | [Rust](crates/reader) |
| Command line | `cargo install iplore` | `iplore download iplore-full.ipl` |

## Free for commercial use

Use it in your product, firewall or shop. No paid edition, no account, no key, no limit.

- Name the [sources that ask for it](data/LICENSES)
- Share a changed database under the same license, if you publish it
- Delete outdated files within 30 days

Of 1,228 sources, 339 allow commercial use in their license and 889 state none. The code is
[MIT](LICENSE).

## Put it into your code

### Block VPNs, proxies and Tor

```sh
curl -LO https://ip.tn3w.dev/downloads/iplore-anonymizer.ipl
```

**Python**, Flask

```python
anonymizers = iplore.open("iplore-anonymizer.ipl")

@app.before_request
def block_anonymizers():
    if anonymizers.lookup(request.remote_addr)["abuse"]:
        abort(403)
```

**JavaScript**, Express

```js
const anonymizers = await open(await readFile("iplore-anonymizer.ipl"));

app.use((req, res, next) => {
  if (anonymizers.lookup(req.ip).abuse) return res.sendStatus(403);
  next();
});
```

**Go**, net/http

```go
anonymizers, err := iplore.Open("iplore-anonymizer.ipl")
if err != nil {
	log.Fatal(err)
}

http.HandleFunc("/", func(w http.ResponseWriter, r *http.Request) {
	host, _, _ := net.SplitHostPort(r.RemoteAddr)
	answer, err := anonymizers.Lookup(host)
	if err != nil || answer.Abuse.Anonymizer != "" {
		http.Error(w, "blocked", http.StatusForbidden)
		return
	}
	fmt.Fprintln(w, "Hello")
})
```

**Rust**, axum

```rust
static ANONYMIZERS: LazyLock<Reader> =
    LazyLock::new(|| Reader::open("iplore-anonymizer.ipl").unwrap());

async fn home(ConnectInfo(visitor): ConnectInfo<SocketAddr>) -> (StatusCode, &'static str) {
    match ANONYMIZERS.lookup(&visitor.ip().to_string()) {
        Ok(answer) if answer.abuse.is_none() => (StatusCode::OK, "Hello"),
        _ => (StatusCode::FORBIDDEN, "blocked"),
    }
}
```

Private relays such as iCloud count as anonymizers too. Behind a proxy or CDN, look up the address
of the visitor, not that of the proxy.

### Read country, company and risk

**Python**

```python
answer = database.lookup("185.220.101.34")
answer["place"]["country"]["code"]  # "DE"
answer["network"]["operator"]["company"]  # "Stiftung Erneuerbare Freiheit"
answer["address_risk"]  # 0.98
```

**JavaScript**

```js
const answer = database.lookup("185.220.101.34");
answer.place?.country?.code; // "DE"
answer.network?.operator?.company; // "Stiftung Erneuerbare Freiheit"
answer.address_risk; // 0.98
```

**Go**

```go
answer, err := database.Lookup("185.220.101.34")
answer.Place.Country.Code // "DE"
answer.Network.Operator.Company // "Stiftung Erneuerbare Freiheit"
*answer.AddressRisk // 0.98, nil if unknown
```

**Rust**

```rust
let answer = database.lookup("185.220.101.34")?;
answer.place.unwrap_or_default().country.unwrap_or_default().code; // Some("DE")
answer.network.unwrap_or_default().operator.unwrap_or_default().company; // Some("Stiftung ...")
answer.address_risk; // Some(0.98)
```

### Without code

**Web server**: block risky visitors in Caddy, or in [nginx and Traefik](integrations/README.md)

```caddyfile
iplore * /var/lib/caddy/iplore-full.ipl {
	update
	block_risk 0.5
}
```

**AI agent**: ask about addresses in Claude and other MCP clients

```sh
claude mcp add --transport http ip https://ip.tn3w.dev/mcp
```

## Test it

```sh
iplore iplore-full.ipl 66.249.66.1
curl https://ip.tn3w.dev/lookup/66.249.66.1  # without the file
```

| address | company | `user_type` |
| --- | --- | --- |
| `185.220.101.34` | Stiftung Erneuerbare Freiheit | `hosting` |
| `66.249.66.1` | Google LLC | `search_engine_spider` |
| `80.187.0.1` | Deutsche Telekom AG | `cellular` |
| `93.227.1.1` | Deutsche Telekom AG | `residential` |

## What it knows

| group | fields |
| --- | --- |
| `place` | `lat` `lon` `accuracy` (km) `confidence` (%) `city` `region` `country` |
| `network` | `asn` `handle` `prefix` `rir` `year` `rpki` `users` `mobile_code` `risk` `operator` |
| `abuse` | `risk` `threat` `reports` `last_seen_days` `anonymizer` `evidence` `provider` `cloud_region` `user_type` `flags` |
| `special` | what private and other reserved addresses are for |

Unknown is `null`. Places are estimates, risk is a hint.

<a name="download"></a>

## Lists as CSV, TSV and text

| type | files | holds |
| --- | --- | --- |
| `.csv` | `networks` `clouds` `crawlers` `services` `company-addresses` `mail-providers` | companies, cloud regions, bots |
| `.csv.gz` | `routes` `relations` `anonymizers` `disposable-domains` | the same, compressed |
| `.netset` | `tor` `vpn` `proxies` `relays` `hosting` `crawlers` `scanners` `blocklist` | address blocks for a firewall |
| `.txt` | `disposable-domains` `disposable-domains-strict` | one email domain per line |
| `.tsv.xz` | `rdns-v4` `rdns-v6` | address and reverse name |
| `.tar.gz` | `countries` | one netset for every country |
| `.mmdb` | `iplore-full` `iplore-country` and more | for MaxMind readers |

`iplore.download("networks.csv")` gets any of them. Python reads them without other packages:

**`.csv`**: which company has an AS number?

```python
import csv

networks = {row["asn"]: row for row in csv.DictReader(open("networks.csv"))}
networks["13335"]["company"]  # "Cloudflare, Inc."
```

**`.csv.gz`**: which blocks does a network announce?

```python
import csv, gzip

routes = csv.DictReader(gzip.open("routes.csv.gz", "rt"))
blocks = [row["network"] for row in routes if row["asn"] == "13335"]
```

**`.netset`**: is an address in a list?

```python
from ipaddress import ip_address, ip_network

lines = open("tor.netset").read().splitlines()
exits = [ip_network(line) for line in lines if line and not line.startswith("#")]
any(ip_address("185.220.101.34") in block for block in exits)  # True
```

**`.txt`**: is an email address disposable?

```python
domains = set(open("disposable-domains-strict.txt").read().split())
"somebody@yopmail.com".split("@")[1] in domains  # True
```

**`.tsv.xz`**: which addresses have a name under a domain?

```python
import lzma

for line in lzma.open("rdns-v6.tsv.xz", "rt"):
    address, name = line.rstrip("\n").split("\t")
    if name.endswith(".ntt.net"):
        print(address, name)
```

**`.tar.gz`**: the blocks of one country

```python
import tarfile

blocks = tarfile.open("countries.tar.gz").extractfile("de.netset").read().decode()
```

**`.mmdb`**: with `pip install maxminddb`

```python
import maxminddb

countries = maxminddb.open_database("iplore-country.mmdb")
countries.get("80.187.0.1")["place"]["country"]["code"]  # "DE"
```

Every file with its size, and smaller `.ipl` files with only a part of the answers:
[all downloads](.github/DOWNLOADS.md).

## More

[API](https://ip.tn3w.dev/docs) · [Snippets without a database](snippets/README.md) ·
[Badges](https://ip.tn3w.dev/badges) · [Build it yourself](.github/CONTRIBUTING.md) ·
[Changes](.github/CHANGELOG.md) · [Security](.github/SECURITY.md) ·
[Suggest a source](https://github.com/tn3w/iplore/issues/new)

[![M8ven Score](https://m8ven.ai/badge/mcp/tn3w/iplore)](https://m8ven.ai/mcp/tn3w/iplore?s=readme)
