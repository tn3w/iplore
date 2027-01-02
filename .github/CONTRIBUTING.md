# Contributing

Bug reports, new feeds and code are welcome. Fork, branch off `master`, keep one topic per
pull request, and update this file when behaviour or layout changes.

```sh
cd crates
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

## Who decides

[tn3w](https://github.com/tn3w) maintains iplore alone: reviews and merges changes, makes the
releases and answers security reports. Decisions are made in the open, in issues and pull requests,
and anyone can argue for a different one there. Everyone follows the
[Code of Conduct](CODE_OF_CONDUCT.md). Report security problems as [SECURITY.md](SECURITY.md) says.

New here? Suggest a source with its license, add a feed (one JSON entry, see below) or pick a
[good first issue](https://github.com/tn3w/iplore/labels/good%20first%20issue).

## Review

A change is merged when

- it covers one topic and is no larger than needed
- every bug fix and every major new feature comes with automated tests, which fail without the change
- it is safe: new dependencies, requests and workflow permissions need a reason
- it is in [CHANGELOG.md](CHANGELOG.md) if users of the packages or files notice it
- all checks on GitHub pass

## Style

`cargo fmt`, `gofmt` and `ruff format` decide the format, Clippy, `go vet`, `tsc` and Ruff find
mistakes, and any warning fails CI. Self-documenting names, comments only for why, max 90 chars per
line, early returns, nesting below 4. Every source file starts with the copyright and license lines
the others have.

## Sources

Domain data (lists, URLs, weights, regexes) lives in `data/*.json`, code holds
mechanisms only. Adding a feed or source is a JSON entry in `data/feeds.json` or
`data/sources.json` with its `license` (a name from `data/licenses.json`) and `license_url`.
Take only sources that allow commercial use and
passing the data on. The license of the provider counts, also where it computed its data from sources with
stricter terms, because it may have a contract with them. Only a free license on a plain copy of a closed list
is worth nothing. A feed without a machine-readable list carries its documented addresses inline
in `ranges` (no `url`, nothing fetched). `listing` finds a download link that changes on a page.
Only the resolved addresses of a feed with `hosts` count, not those on its page. Senders that publish
only an SPF record are fetched as DNS-over-HTTPS JSON (`dns.google/resolve?name=…&type=TXT`)
with `regex` `ip[46]:(…)`; includes are not followed, so list each leaf record.

Rust workspace: `builder` fetches public sources and writes `dist/*.ipl`; `reader`
(library + `iplore` CLI) answers lookups. `reader` decodes LZMA with pure Rust
(`lzma-rust2`), so it builds for WebAssembly and wheels without a C toolchain; `builder`
encodes with liblzma. `crates/bindings/*` are workspace members outside `default-members`.

The file stores only facts. Anything a client can compute from the address or from another
answered value is left out: address spellings, CIDR bounds, local time, granularity, risk
levels, `is_*` booleans, brand names, ASCII names, flag emoji. Reserved space (loopback,
private, link-local, CGNAT, documentation, multicast, 6to4, Teredo, ULA, …) is masked:
it answers nothing and its names are not stored.

## Bindings

`reader` stays the only place with lookup logic; bindings only move bytes and JSON.

Errors are two kinds everywhere, never a panic: an invalid address (`reader::Error::InvalidAddress`,
CLI exit 2, JS `TypeError`, Python `ValueError`) and a corrupt database
(`Error::Corrupt`, CLI exit 1, JS `DatabaseError`, Python `iplore.DatabaseError`). `Reader`
validates the header structure once at open (sections, offsets, block sizes, LZMA settings)
and caps every decompression, so lookups on untrusted files cannot panic or blow up memory.
The address grammar is `crates/reader/tests/addresses.json`, shared with the Go reader.

| path | what |
| --- | --- |
| `crates/bindings/wasm` | `cdylib`: `allocate`, `load`, `lookup`, `about`, `output`, `output_length`; they return a status (0 ok, 1 invalid address, 2 corrupt database, 3 not loaded, 4 already loaded), one database per instance |
| `crates/bindings/js` | `iplore-js` npm package: TypeScript wrapper, `dist/iplore.wasm` (`wasm` profile, `wasm-opt -Oz`), tests |
| `crates/bindings/python` | PyO3 abi3 wheel (`iplore.open(...)`), `.pyi` stubs, pytest |
| `crates/bindings/data` | gitignored release databases the tests read |

```sh
cargo build --release -p iplore --manifest-path crates/Cargo.toml
mkdir -p crates/bindings/data && cd crates/bindings/data
gh release download --repo tn3w/iplore --pattern 'iplore-*.ipl' --pattern SHA256SUMS
sha256sum --check --ignore-missing SHA256SUMS && cd ../../..

rustup target add wasm32-unknown-unknown
cd crates/bindings/js && npm install && npm run build
npm test && npm run test:deno && npm run test:bun && npm run test:workers
cd ../../..

uv run --project crates/bindings/python pytest crates/bindings/python/tests
(cd go && go test ./...)
```

Tests assert known answers (1.1.1.1, Tor exit, reserved space, v6, v4-mapped, ports),
error cases, and that ~100 random addresses answer identically to the native CLI;
`test:workers` runs the wasm inside workerd (Miniflare). `IPLORE_DATA` and `IPLORE_CLI`
override the database directory and CLI path. `crates/reader/tests/corrupt.rs` mutates
`crates/bindings/data/iplore-country.ipl` (truncation, header lengths, flipped bytes) and
needs it present, otherwise it is skipped; CI downloads and checksums it first.

`crates/reader/fuzz` changes databases at random and looks for panics and hangs. CI runs it on every
change. Give it a database to start from:

```sh
cargo install cargo-fuzz && cd crates/reader
mkdir -p fuzz/corpus/database && cp ../bindings/data/iplore-country.ipl fuzz/corpus/database
cargo fuzz run --sanitizer none database -- -max_len=1048576
cargo fuzz run --sanitizer none rdns
```

`.github/workflows/bindings.yml` builds and tests on every change. Every push to `master`
updates the `bindings` pre-release in place (wheels for Linux x86_64/aarch64, macOS,
Windows, `iplore.tgz` and `SHA256SUMS`; stale assets are removed); it is never marked latest,
so `releases/latest` stays the database. CI tests against one pinned database release whose
checksums it verifies.

`.github/workflows/publish.yml` publishes to PyPI (the tested wheels of the `bindings` release and the
source), to crates.io or to npm (the tested package of that release). Start it by hand after raising
the version and a green `Bindings` run. All three trust the workflow itself, no token is stored.

| package | version in | publish |
| --- | --- | --- |
| PyPI | `crates/bindings/python/Cargo.toml` | `gh workflow run publish.yml -f registry=pypi` |
| crates.io | `crates/reader/Cargo.toml` | `gh workflow run publish.yml -f registry=crates-io` |
| npm | `crates/bindings/js/package.json` | `gh workflow run publish.yml -f registry=npm` |
| Go | `userAgent` in `go/client.go` | `git tag -s go/v<version> && git push origin go/v<version>` |

All four have the same calls and types: a new request of the API needs a method in `crates/reader/src/api`,
`crates/bindings/python/python/iplore`, `crates/bindings/js/src` and `go`. `IPLORE_LIVE=https://ip.tn3w.dev`
runs their tests against the real API too.

### Edge workers

Cloudflare Workers and Vercel Edge forbid compiling WebAssembly at runtime, so import it
(`iplore/iplore.wasm`, on Vercel `iplore/iplore.wasm?module`) and pass it as second argument:

```ts
import { open } from "iplore-js";
import wasm from "iplore-js/iplore.wasm";
import country from "./iplore-country.ipl";  // bundled as ArrayBuffer

const database = await open(country, wasm);

export default {
  fetch(request: Request) {
    const address = request.headers.get("cf-connecting-ip");
    if (!address) return new Response("no client address", { status: 400 });
    return Response.json(database.lookup(address));
  },
};
```

`wrangler.toml` needs a rule so `.ipl` files bundle as data:

```toml
[[rules]]
type = "Data"
globs = ["**/*.ipl"]
fallthrough = true
```

Everything is held in memory: use `country`, `anonymizer` or `traffic` builds where memory
is capped (Workers 128 MB).

## Old API paths

`/ipv4` and `/ipv6` stay for old clients, but the API description leaves them out. `modified` in
`/api/downloads` stays a Unix time, because the published packages read it as a number.

## Releases

`.github/workflows/database.yml` asks for a build every hour (or on demand), of which GitHub
starts about four a day. The reverse DNS file and the company addresses are only
built by the first one on Sundays, otherwise they are taken from the previous release. The `build` job
(read-only token; secrets only on the fetch step) checks canaries: 1.1.1.1, 8.8.8.8,
9.9.9.9, a front end of Google and GitHub Pages have abuse risk below 0.4 and are not in `blocklist.netset`, whose entry count is
within 15% of the previous release (or `accept_blocklist_change` is set by hand), and the location benchmark finds the right country for
at least 95% of the tested ranges. Only then the `publish` job writes `SHA256SUMS`,
attests build provenance, creates a draft `db-<date>` release, publishes it as latest and
deletes all but the newest eight. Wikidata often refuses GitHub's
servers and IP2Location allows few downloads a day, so their files, GitHub's ranges and the
bgp.tools list are kept between runs, and a build without any copy of a `core` source stops. The users of
APNIC are fetched for every build, a copy of up to 7 days stands in if that fails or is no valid JSON (`json`).
The country file has to agree with the full one. Required repository secrets: `MAXMIND_LICENSE_KEY`,
`IPINFO_TOKEN`, `IP2LOCATION_TOKEN`, `BGPTOOLS_USER_AGENT`. Downloads are limited to
`max_bytes` (optional in `sources.json`, default 4 GiB) and 4x that unpacked; sources are
fetched over https only, unless their `url` starts with `http://`; `Text::clean` drops control characters and caps strings at 128
characters.

| release asset | selection |
| --- | --- |
| `iplore-full.ipl` | `full` |
| `iplore-place.ipl` | `place` |
| `iplore-network.ipl` | `network` |
| `iplore-country.ipl` | `place.country.code` |
| `iplore-abuse.ipl` | `abuse.anonymizer+abuse.provider+abuse.risk` |
| `iplore-anonymizer.ipl` | `abuse.anonymizer` |
| `iplore-traffic.ipl` | `network.asn+network.operator.category+abuse.user_type` |
| `iplore-*.mmdb` | same selections as MaxMind DB |
| `blocklist.netset` | `blocklist` |
| `networks.csv` | `bulk`: every AS number with its operator, users and risk |
| `routes.csv.gz` | `bulk`: every announced block with its AS number and RPKI state, one row per origin |
| `clouds.csv` | `bulk`: ranges of hosting and CDN providers, with the region the cloud names, or the city of its geofeed |
| `crawlers.csv`, `services.csv` | `bulk`: ranges of trusted crawlers and of online services with their names |
| `anonymizers.csv.gz` | `bulk`: every range with an `abuse.anonymizer`, its provider and evidence |
| `company-addresses.csv` | `builder registers`: registered addresses of companies with an AS number |
| `relations.csv.gz` | `bulk`: customers and peers of networks from the public routes |
| `tor.netset`, `vpn.netset`, `proxies.netset`, `relays.netset` | `bulk`: addresses by `abuse.anonymizer` |
| `hosting.netset` | `bulk`: addresses with the `abuse.user_type` hosting |
| `scanners.netset` | `bulk`: addresses with the `abuse.threat` scanner |
| `crawlers.netset` | `bulk`: crawlers published by their operator or verified by reverse DNS |
| `countries.tar.gz` | `bulk`: one `<code>.netset` for every country |
| `atlas-sources.tar.zst` | `operators.jsonl.zst`, `routes_v4`, `routes_v6` and `relations` for the atlas |
| `sources.json` | age of every source and the result of the location benchmark, shown on `/sources` |
| `SHA256SUMS` | checksums of all of the above |

## Atlas

`crates/atlas/` builds `atlas.db`, the data behind ip.tn3w.dev: networks, companies, places,
domains and how they are connected. `crates/atlas/store/` is its file format: sorted records with
an index, memory-mapped, no SQL. `crates/site/` reads it. All three are crates of their own.

```sh
crates/atlas/fetch.sh all sources
cd crates/atlas && cargo build --release
target/release/atlas domains ../../sources ../../sources/domains.txt
target/release/atlas resolve websites resolvers.txt ../../sources/domains.txt ../../sources/dns.tsv
target/release/atlas resolve regions google.txt own.txt ../../sources/region-addresses.tsv
target/release/atlas build ../../sources ../../atlas.db
```

| file | content |
| --- | --- |
| `crates/atlas/fetch.sh` | Every source and where it comes from |
| `crates/atlas/src/resolve.rs` | Asks DNS. A failed question is written as `?`, never as no record |
| `crates/atlas/resolvers.txt` | Resolvers asked |
| `crates/atlas/src/sources.rs`, `bulk.rs` | Read the sources |
| `crates/atlas/src/world.rs` | Counts everything in memory |
| `crates/atlas/src/categories.rs` | Rules for the categories of networks and websites |
| `crates/atlas/src/industries.tsv` | Category, industries of Wikidata, parts of company names that belong to it and parts that rule it out |
| `crates/atlas/src/providers.tsv` | Providers of addresses: name, what they offer, website, company and its Wikidata entry |
| `crates/atlas/src/services.tsv` | Services websites use: name, purpose, verification records, website, company, its Wikidata entry and a description |
| `crates/atlas/src/sectors.tsv` | Official websites of governments, universities and armed forces whose ending does not tell it. Candidates from Wikidata (CC0) and the [university domains list](https://github.com/Hipo/university-domains-list) (MIT), without closed and resold domains |
| `crates/atlas/src/operators.tsv` | Server domains of one DNS or mail operator, its own domain and its name |
| `crates/atlas/src/shared-hosts.txt` | Websites of many owners: they belong to a network only if its name contains theirs |
| `crates/atlas/src/build.rs` | Writes the tables |
| `crates/site/src/live.rs` | The only requests to others: registration of a domain, DNS of a website the atlas lacks, security filters, blocklists |
| `crates/site/src/report.tsv` | Where to report abuse: providers, registries, blocklists and authorities |
| `crates/site/static/glossary.json` | Meaning of every field, list and category, for the page, API and MCP |

`own.txt` holds the websites of network operators, `google.txt` the resolvers 8.8.8.8 and 8.8.4.4,
which tell name servers the place of the question. An address in a network of the owner comes first,
so github.com counts as hosted by GitHub although it answers from Microsoft in some places.

`operators.tsv` groups the server domains of one operator, `*` stands for a number. A row needs a
document of the operator that names the servers, the operator's own domain must use them, or the
server domain must redirect to the operator.

An empty DNS answer counts only with the start of authority that proves it, or when two resolvers agree.

`report.tsv` has the columns kind, name, page, email, matches and note. Providers match host names and
AS numbers, registries endings, authorities a country. `{address}` in a page becomes the reported
address: use it only where the page really fills it in. Open every page before adding it.

Blocklists asked live (`BLOCKLIST_ZONES`) must allow it in their terms and answer through a public
resolver. Only `127.0.0.x` is a listing, an unclear answer is left out. Not usable: fmb.la forbids
showing its data in public, justspam.org does not want scoring, Spamhaus refuses public resolvers.

A block of the database can lie in several routes, so `routes_of` splits it where a smaller route
begins. IPv6 is counted in networks of 64 bits: an address count would exceed every number.

A new field, list or category needs a text in `glossary.json` and its type in `openapi.json`.
Parameters and fields that are not in `openapi.json` are refused with 400 (`crates/site/src/contract.rs`).
A new request usually also becomes a tool in `mcp.rs`.

`uv run crates/site/schema.py [address] [seed]` checks the answers of a server against its
`openapi.json`: the examples, every category and about 600 random pages and lists that these answers
link to, others every day. It also refuses fields that the file does not describe.
The workflow `schema` validates the file on every pull request and checks `ip.tn3w.dev` every day: pull
requests have no atlas to answer with, so run it yourself after a deploy.

| file | answers |
| --- | --- |
| `crates/site/src/filter.rs` | `/api/websites` intersects the sorted website ranks of categories, services and operators; `/api/networks` reads the atlas table `networks` |
| `crates/site/src/similar.rs` | `/api/domain/{name}/similar`: about 2,000 changed names, looked up in the atlas |
| `crates/site/src/same-operators.txt` | domains of one owner per line, made by hand where neither DNS nor network shows it. Only add what a certificate, a redirect or the owner proves, no licensees |
| `crates/site/src/check.rs` | `/api/domain/{name}/check`: judges DNS and mail settings asked right now |
| `crates/site/src/emails.rs` | `/api/email`: what `emails.db` knows about a domain, and its mail servers, SPF and DMARC right now |
| `crates/site/src/path.rs` | `/api/path`: up over providers, across at most one peering, down to customers |
| `crates/site/src/summary.rs` | `/api/summary` and `contents` of a network: counts who many addresses are |
| `crates/site/src/sentence.rs`, `table.rs` | `summary` of an answer, `?format=csv` of a list |
| `crates/site/src/badge.rs`, `draw.rs` | `/badge/…`: picks the facts, draws the SVG. Every option has few values, or Cloudflare would keep too many pictures |
| `crates/site/src/glyphs.json` | Letters of the site's fonts as outlines, written by `uv run crates/site/glyphs.py` |
| `crates/site/static/snippets.md` | The snippets, also read by the page `/snippets`. A new one needs its result in `snippets.js` |
| `crates/site/src/prompts.rs` | Prompts of the MCP server |

`.github/workflows/atlas.yml` runs after every database build: four jobs ask DNS about the 5.6
million websites, one builds the file. Routes, relations and operators come from
`atlas-sources.tar.zst` of the newest database release, so both databases name the same operator. The
result goes into the release `atlas`, encrypted with `age` for the keys in `crates/atlas/recipients.txt`.

An industry needs at least 30 companies, or its page is not worth a visit. Members come from the
name of the company and its industries in Wikidata.

## Email domains

`.github/workflows/emails.yml` builds the lists of disposable email domains and mail providers every
day into the release `emails`:

```sh
crates/atlas/fetch.sh emails sources
cd crates/atlas && cargo build --release
target/release/atlas emails list ../../sources ../../domains.txt
target/release/atlas resolve mail resolvers.txt ../../domains.txt ../../sources/mail.tsv
target/release/atlas resolve servers resolvers.txt ../../servers.txt ../../sources/server-addresses.tsv
target/release/atlas emails build ../../sources ../../release
```

`servers.txt` holds the mail servers in `mail.tsv` and those in `throwaway_mail_servers`.

| evidence | a domain is listed because | not if |
| --- | --- | --- |
| `mail_server` | its mail goes to a throwaway service, known by name, by address or learned | it is a mail provider |
| `careful_list` | a list names it whose keepers check every entry | also a university or government, or in the Tranco list and not on Throwlist |
| `checked_list` | a list names it that was collected first-hand | also in the Tranco list, many owners share it, its mail goes to a service for companies (`COMPANY_MAIL`, such as Microsoft 365), or the careful list took it off |
| `collected_list` | only lists name it that were put together from others, or stopped changing | as above |

No evidence lists an official ending such as `co.id`. Below `careful_list`, neither is a name
below a mail provider, a free
subdomain zone (`SHARED_ZONES`), or one whose mail goes to aliases and mailboxes (`PERSONAL_MAIL`). The
strict list also leaves out `checked_list` names with their mail at a business host
(`BUSINESS_MAIL`).

A mail server is learned if it serves at least 10 domains with different first labels, 95% of
them on lists and 30% on good ones or generated subdomains. `SURE_SERVERS` are named by hand. The
atlas run adds `website-mail.tsv.zst`, the mail servers of all websites: without it, an ordinary
mail host could look like a throwaway one. It also finds domains no list has. `first_seen` is the
day the first of three lists with a history added the domain, otherwise the day our list did. The
service of the day before counts only when DNS gave no answer.

Sources are in `data/emails.json`. `use` is the evidence they give (`careful`, `checked`,
`collected`), `mailbox`, `old_mailbox`
and `forwarding` for domains that are not disposable, `provider` for described
providers or `servers`. A new source needs a license that allows this. Forwarding services such as
SimpleLogin are never disposable: their users can be reached. Lines with a `"hostname"` name a mail server and are not read.

| file | content |
| --- | --- |
| `disposable-domains.csv.gz` | every domain with status, evidence, service, mail server, number of lists (copies count, so it says little) and first day |
| `disposable-domains.txt` | the same domains, also those that are gone |
| `disposable-domains-strict.txt` | without `collected_list` and without those that are gone |
| `disposable-mail-servers.csv` | servers of throwaway services with their number of domains |
| `mail-providers.csv` | domain, kind, name and cost of mailboxes, forwarding services and internet providers |
| `emails.db` | all of it for `crates/site/`, which reads it beside `iplore-full.ipl` |

## Quick start

```sh
cp crates/builder/.env.example .env    # optional keys, see Sources
cargo build --release --manifest-path crates/Cargo.toml
crates/target/release/builder fetch  # cached in inputs/, fresh files skipped
crates/target/release/builder curate
crates/target/release/builder full place network abuse place.country.code blocklist
crates/target/release/iplore dist/iplore-full.ipl 1.1.1.1
```

| command | does |
| --- | --- |
| `builder fetch` | download sources (`sources.json`), feeds (`feeds.json`), whois-referenced geofeeds |
| `builder curate` | split [abuse.json](https://ip.tn3w.dev/downloads/abuse.json) into the feeds `tn3w_*`, without VPNs, Tor, mobile networks, CDNs and real crawlers, as known by the previous database |
| `builder crawlers` | write the feed `verified_crawlers`: addresses whose reverse name ends in a suffix of `crawlers.json` and leads back to them |
| `builder wikimedia` | write the feeds `wikimedia_*`: addresses all Wikipedias have blocked in the last year as proxies or for abuse, without data centres. At most 200 requests a minute are allowed |
| `builder relations` | read the RouteViews tables, and those of the collectors at the exchanges in Amsterdam, London, Singapore, São Paulo, Johannesburg, Sydney, Ashburn and Santiago for peers, which only meet there: `routes_*` (origin of every prefix), `relations` (who sells transit to whom: every step below two `largest_carriers`, then every step below a sale found that way. Of two opposite sales the one more observers see counts, and a buyer with 20 customers of its own needs two observers, because a leaked route turns a carrier into a customer) and `cones` (networks seen below each one, itself included). Against CAIDA in December 2026: 95% of the IPv4 sales are there too, 81% of its sales are found, 92% of the cones are equal. IPv4 decides, because some carriers give IPv6 transit away; networks with IPv6 only are taken from the IPv6 table and count in the cones of all carriers above them. Only `largest_carriers` are tier 1: others without a visible provider just hide it |
| `builder <selection>...` | write `dist/iplore-<selection>.ipl`; `blocklist` writes `dist/blocklist.netset` |
| `builder rdns` | pack `inputs/rdns-v4.tsv.zst`, written by `.github/fetch-rdns.sh` from [ip.tn3w.dev](https://ip.tn3w.dev/downloads/rdns/v4/), into `dist/rdns-v4.rdns`. The workflow also publishes the dump as `rdns-v4.tsv.xz` |
| `builder bench-place` | geofeed holdout benchmark (every 10th row held out): city, country, within 50 km, within `accuracy`, error km p50/p90, written to `dist/accuracy.json`. The same ranges are looked up in GeoLite2 City, DB-IP City Lite and IPinfo Lite (`others`) |
| `builder bench-category` | agreement of domain/name/user rules with listed categories |
| `builder operators` | write `dist/operators.jsonl.zst`: every AS number with its operator and the Wikidata item and GLEIF company found for it |
| `builder registers` | write `inputs/company_addresses` from the company registers (`registers.json`, about 7 GB to download); a register that fails keeps its last addresses |
| `builder sources` | write `dist/sources.json`: when every source was published and fetched, with `dist/accuracy.json` |
| `builder licenses` | regenerate `data/LICENSES` from `licenses.json` and every source and feed |
| `builder check <a.ipl> <b.ipl>` | union property: common fields answer identically |
| `iplore <file> <address>` | JSON answer (v4, v6, v4-mapped, `[addr]:port`, `%zone`); exit 2 invalid address, 1 unreadable or corrupt file |
| `iplore <file>.rdns <ipv4>` | `{"ip": …, "ptr": [...]}` from a reverse DNS file |
| `iplore <file> --about` | header: fields, vocabularies, tables, sections, sources |
| `iplore <file> --bench` | open time, cold/warm lookups, peak RSS |

## Answer

```json
{
  "place": {"lat": -33.8679, "lon": 151.2073, "accuracy": 100, "confidence": null,
    "country_confidence": null,
    "city": {"name": "Sydney", "geonames_id": 2147714, "population": 5638830,
      "district": null, "postal": "1001", "metro": null, "timezone": "Australia/Sydney"},
    "region": {"name": "New South Wales", "iso": "AU-NSW", "geonames_id": 2155400},
    "country": {"code": "AU", "name": "Australia", "continent": "OC", "currency": "AUD",
      "calling_code": "+61", "languages": "en-AU", "eu": false}},
  "network": {"asn": 13335, "handle": "CLOUDFLARENET", "prefix": 24, "rir": "apnic",
    "country": "AU", "year": 2011, "rpki": "valid", "users": 20792088,
    "mobile_code": null, "risk": 0.17,
    "operator": {"company": "Cloudflare, Inc.", "category": "cdn",
      "website": "cloudflare.com",
      "address": "101 Townsend St, San Francisco, CA 94107-1934", "country": "US",
      "abuse_email": "abuse@cloudflare.com", "since": 2010, "tier": 2, "cone": 1033}},
  "abuse": {"risk": null, "threat": null, "reports": null, "last_seen_days": null,
    "service": null, "evidence": null, "provider": null,
    "cloud_region": null, "user_type": "hosting",
    "flags": ["anycast"]}
}
```

51 fields (was 102); missing = `null`. Field names come from `data/schema.json` (table columns,
links followed from `spine`).

| field | meaning |
| --- | --- |
| `place.lat/lon/accuracy` | point (1e-4°), radius in km |
| `place.confidence` | 0–100, measured share of such addresses within 50 km, null without a point |
| `place.country_confidence` | 0–100, measured share of such addresses in the right country |
| `network.prefix` | announced prefix length (CIDR = address masked to it) |
| `network.year/rir/country` | registry delegation of the block |
| `network.users` | APNIC estimated users of the ASN |
| `network.mobile_code` | `MCC-MNC` of the carrier, listed in `mobile_codes` or matched by name (`310-160`) |
| `operator.website` | IPinfo AS domain, else the website of the Wikidata item |
| `operator.address` | headquarters from GLEIF, else the seat in Wikidata, else a company register, else the city in LACNIC or ROR |
| `network.risk` | ASN-wide risk 0–1 |
| `abuse.risk` | address risk 0–1 |
| `abuse.reports` | independent reporting groups; empty if only the neighbourhood is risky |
| `abuse.last_seen_days` | tightest listing window that hit, rounded up to a step of `freshness` in `scoring.json` |
| `abuse.cloud_region` | region as the cloud names it (`us-east-1`): Amazon, Google, Oracle, Azure, or the city a host publishes in its geofeed. A /24 or /48 of a host takes the city of at least 95% of its listed addresses |
| `abuse.user_type` | category of this range: named feed, else the words in its reverse names (`adsl`, `gprs`, `vps`, …) |
| `abuse.flags` | `anycast`, `satellite` |

Removed as derivable: `address.*`, `network.cidr/start/end`, `place.time`,
`place.point.granularity`, `abuse.level`, `abuse.is_*`, `operator.brand`, `city.ascii`,
`city.postal_partial`, `country.flag/iso3/numeric/official/common`, carrier `user_type`/
`is_mobile`, operator `rir`. Merged: `place.point` into `place`, carrier into `network`,
operator street/city/state/postal into `operator.address`, district/metro into strings,
`mcc`+`mnc` into `mobile_code`, `operator.domain` into `operator.website`.

Removed for low information per byte (sampled over 5,000 addresses + section sizes):
`network.roas` (215 KB, 70% "1", `rpki` already says valid/invalid), `operator.scope`
and `operator.peering` (PeeringDB self-description, IXP count), `city.elevation`,
`city.type`, `region.type`, `country.capital`, `country.driving_side`.

## Selections

`+`-joined terms; a term matches a field at dotted-segment boundaries (`place`,
`abuse.risk`, `country`); `full` = all. `field=a,b` narrows a vocabulary field to those
values: `builder abuse.anonymizer=tor_exit_node` builds a 5 KB Tor-exit file. Builds without
`place.lat/lon/accuracy` or a country snap place to /24 (v4) and /48 (v6) by address majority.

## Ratings

Feed risk is computed, not listed:

```
claim risk   = threat_risk[threat] × freshness[window] × quality[quality]
address risk = max(1 − Π_groups (1 − max claim risk in group), service floor)
service floor = service_risk[service] × evidence_weight[evidence] × quality
network risk = noisy-OR(ASN feeds, √(risk-weighted share of announced space))
```

| table | values |
| --- | --- |
| threat | botnet 0.9, malware 0.85, phishing 0.8, bruteforce 0.65, web_attack 0.6, abuse 0.55, spam 0.5, scanner 0.3 |
| freshness (days) | ≤3 1.0, 7 0.95, 14 0.9, 30 0.85, 60 0.75, 90 0.7, 120 0.65, 180 0.6, 365 0.5 |
| quality | high 1.0, normal 0.85, low 0.6, minimal 0.3 |
| service | tor 0.85, public proxy 0.75, residential proxy 0.7, VPN 0.5, private relay 0.15 |
| evidence | published/measured 1.0, reported 0.85, inferred 0.6 |

Trusted (operator-published CDN/crawler, public DNS resolver, Apple, Meta) ranges carry no
reported risk and accept only published/measured services. Public resolvers (Google, Quad9, OpenDNS,
AdGuard, Mullvad, DNS.SB) are trusted because they show up in DNS-recursion and VoIP lists
by design: 9.9.9.9 was listed by `dataplane_dnsrd`, `dataplane_dnsrdany` and `voipbl`
(risk 0.5, blocklisted) and failed the release canary. The strongest service claim wins by
weakness, evidence, service order; an address is named after a published service on it (iCloud
Private Relay) before the network it leaves from (Akamai), and of equal claims after the narrowest: UptimeRobot
before the cloud it runs in. Addresses that fetch pages because a user asked for it (`user_triggered_fetcher`: the proxies
of Google, ChatGPT-User, …) are no crawlers and not trusted: anyone can make them send requests, so reports about
them count. They stay out of the blocklist like every shared service. `not_in` drops a feed inside
networks of a category: of the probes that `riskdb_net_hosting` and `ipcat_datacenters` call servers in residential
networks, 47 of 50 are at home. `yields_to` in `feeds.json` drops a
feed where the named provider has its own claim: Akamai's list contains all of Linode, IP2Proxy 75% of the Tor relays that are no exits; `user_type` comes from the strongest range claim (not
weak, then named provider, then narrowest). ASN baselines (tags, inferred VPN/proxy
brands, satellite operators) reach every address but carry no address risk. The threat is the one
with the highest risk, but a scanner known by name (Shodan, Censys) stays `scanner`. Blocklist: own
risk ≥ 0.40 outside trusted ranges (service floors make published VPN lists of normal
quality, proxies and Tor exits qualify; private relays at 0.15 do not). Space nobody announces is in
it too: thieves announce the unused ranges of Spamhaus DROP between two builds. It leaves out the ranges of online services
(`services.csv`: SendGrid, Zscaler, UptimeRobot). Those keep their risk, but are no proxies because a
free proxy list says so: only published and measured claims count there, as in trusted ranges.

A VPN address without a brand gets the one of its neighbours if at least `neighbors.minimum` (3) servers in its
/24 are named and all alike. With every named server left out once, that is right for 99.6% of 46,000 and names 107,000
more (2026-12-31).

A feed with `shared` names addresses of many owners at once, like a published online service:
only published and measured claims of a proxy or VPN count there, and they stay out of the
blocklist. `front_ends` is such a feed: `atlas.yml` lists the addresses of the 10,000 most
popular websites and of any 100 websites.

A feed or whois geofeed that fails or answers nothing keeps the copy of an earlier build for
up to 7 days, with its date in `sources.json`. Without one, `database.yml` opens an issue.

Neighborhood (`scoring.json` → `hosting`): cloud addresses churn faster than lists follow
(300 random addresses per provider: under 4% of Hetzner, AWS, GCP, Azure, Linode or OVH
carried any risk). Inside ASNs of category hosting, a /24 (v4) or /48 (v6) with listed
addresses (threat claims of one address or one /64) gives its unlisted, service-free
addresses risk 0.1 from 3, 0.2 from 8, 0.3 from 16 listed units. It is no
report, so `reports` stays empty. It stays below the blocklist threshold (a 0.45 tier at 24
split dense /24s into ~200k small gaps), never adds to
network risk, and skips proxies and VPNs, which keep their own floor (a noisy-OR of floor and
threat risk instead of `max` grew the blocklist 28%, mostly from one 365-day spam report).

## Pipeline

```
data/sources.json ─► fetch ─► inputs/ ─► parse ─► resolve ─► merge ─► write ─► dist/*.ipl
                                                                  └─► dist/blocklist.netset
```

| module | role |
| --- | --- |
| `fetch.rs` | env placeholders, host headers, dated listings, pages, lanes, retries, magic-byte unpacking, line filters, hostname resolution, whois geofeeds |
| `feeds.rs` | feeds → rated claims |
| `geo.rs` | GeoNames, ISO regions (Wikidata, names, Natural Earth), postal, place votes, geofeed vouching |
| `network.rs` | routes, RPKI, registry, operators, categories, carriers |
| `companies.rs` | Wikidata item and GLEIF company of every AS number |
| `registers.rs` | addresses of companies in public registers |
| `reverse.rs` | type of every /24 block by the words in its reverse names |
| `abuse.rs` | claim folding, hosts, network risk, blocklist |
| `assemble.rs` | tables + spine merge, reserved masking |
| `write.rs` | schema → fields, selection rebuild, encoding |

Place: geofeeds > MaxMind GeoLite2 City > DB-IP City Lite; DB-IP leads only where MaxMind
is silent and otherwise votes once per MaxMind range (majority by address mass). `accuracy` is what the source states, `city_radius_km` for a city its
network published and `unstated_radius_km` where DB-IP leads, which states none. Where MaxMind knows only the country (or region), DB-IP lends its city if it
agrees on country and region: MaxMind keeps its radius, and `confidence` has its own column, `borrowed`. It lends every city of its smaller ranges, not one for the whole MaxMind range.
Blocks wider than `widest_borrowed_block` (/15) lend none: DB-IP puts them at the seat of the holder.
Districts in its names, "Bonn (Beuel)", count as their city.
Where neither names a city of mainland China, `ip2region` does (`fill_gaps`): only IPv4, as it was right
within 50 km for 88 of 145 such Atlas probe blocks (2027-01-02, `confidence` → `filled`), but for 17 of 61 in
IPv6, which it mostly calls Beijing. It only counts names ending in 市, short ones are towns elsewhere too.

A range of MaxMind with a radius up to `sharp_radius_km` that is narrower than a geofeed row
of the same country names its city instead: rows inside a wider one were right 62% (IPv4) and
56% (IPv6) of the time, with this rule 67% and 73% (2026-12-30). Rejected: taking IPinfo's
country for IPv6 where MaxMind is unsure. Latency supported it (nearer for 20 of 23 prefixes
that answered), but the held-out country fell from 98.8 to 89.7%, all in one /32 in Macau,
and a release needs 95%.

`bench-place` also writes the rows behind every share, each /16 and /32 counted once, and
rows inside a wider row apart from the others.

`confidence` is the measured share of addresses within 50 km of the point. `place.json` → `confidence` has it by the radius the source states and by whether DB-IP names
a city within `agreed_km`, because the radius tells far more: with a radius of 10 km 82 to 94% are that
near, with 250 km 24 to 59%. Every value is the middle of two tests, as both are biased: Atlas probes (2026-12-29, 13,559 v4
and 6,631 v6 blocks, only for testing), which are harder than published ranges, and the ranges of `bench-place`
(2027-01-01), where each /16 and /32 counts once for every score. Without that one operator with thousands of rows decided
alone: a score of 36 held 91% of the rows, but 42% of the blocks. `published_around` is for a geofeed row with narrower rows
inside, whose remaining addresses are less certain. `bench-place` prints the share for every score: it should rise with it.

`country_confidence` is the measured share of IPv4 blocks in the right country for the same rules: `country_by_confidence`
has it by `confidence`, `country_disagrees`, `published_country` and the like for rows without a point (2027-01-01).

Where IPv4 and IPv6 of one host lie in different countries, IPv6 is wrong three times out of four: it repeats
the country its block was registered in. The place of the network's IPv4 blocks does not help, it is right in half of
the cases. `atlas build` counts such websites and names the networks with most of them.
Anycast ranges and those nobody announces, such as the networks of internet exchanges, get no city
unless a geofeed names one: free databases put them at the office of the holder. They have neither `confidence` nor `country_confidence`.
Whether a network of `anycatch` really is anycast was measured on 2026-12-29 with a ping from New York,
Frankfurt and Singapore: answers too fast for light to reach any single place prove it. Networks whose
times fit one place are in `except`.
MaxMind's city-less coordinates are one fixed point per country (Dublin for all of IE), so
they are never snapped to a city. DB-IP overrides MaxMind's country only on DB-IP ranges
where IPinfo Lite names DB-IP's country (alone DB-IP is right 11–37% of the time when they
disagree). A geofeed row naming only a country or region takes the voted city when it lies
in that country and region, instead of the largest city.

Network: the RouteViews tables (iptoasn where they are silent), VRPs, NRO registry; unannounced
space takes the registry holder's operator. Registry
holder: the NRO opaque id links a delegated block to the ASNs of the same holder; when one
company holds at least `holder_company_share` (0.5) of them, its most-routed ASN lends its
operator (company, category, website, abuse contact, …) without `asn`. The share check
keeps NIR pools (one APNIC id holds 5,431 ASNs of IRINN members, others CNNIC, IDNIC) out.

Abuse contact per ASN: asn-abuse, which leaves out domains that no longer exist. A network without one takes
that of the same company in the same country, or of its website if the mailbox is on that domain. No register with an
open license names the rest, mostly networks of AFRINIC and ARIN.

Whois geofeeds: `geofeed:` and `remarks: Geofeed` on LACNIC inetnums (short v4 prefixes like
`2.152.34/23` are expanded before parsing).
A geofeed row counts only inside the range that references it, and rows of a feed with
`announced_by` only in ranges these AS numbers announce. Anycast ranges without a
published city keep only the country of their registration, and a range of which only the country is known has
coordinates only if the country is small (MaxMind radius up to `country_radius_km`). Parts of a city (`PPLX`) count as the city around them.

Operator per ASN: handle and company come from the iptoasn description, else from bgp.tools and
IPinfo Lite; names in `text.json` → `placeholders` (`IDDQD-AS`) give way to the next source.
Where at most four letters follow the dash, they are the legal form and no name: "ES1 Star Satellite - PJSC".
The country is that of the registry; `network.json` → `regions` (`EU`, `AP`) are no countries.
`websites` lists domains that never name a company (`shared`), those of mail providers and other
services that count only for a company of that name (`services`), and `wrong` IPinfo domains. A
website is only the host, without its path. Names without a letter are dropped, damaged ones give
way to the next source, and spellings that differ only in
case, accents or punctuation, within one country also in spaces, take the most common one. `since` is the year of the current registration: a number given to a new holder starts
again. Routes of AS numbers no registry was ever handed (IANA's in `nro_delegated`) are leaks and
left out, also from `relations`. So are blocks smaller than `maximum_prefix` (/24, /48), which most
networks ignore. The first origin of a block names it, `routes.csv.gz` has all that 3 views saw.

Company per ASN (`companies.json`): a Wikidata item counts when it states the AS number and shares
a name, an alias or the initials of the operator (many state numbers of a former holder, like
NCsoft that of a 911 district), when it is the only one with the operator's website and shares its
name, or when name and country are unique. An item that only shares website and country is the
`group`: it lends website and category, never name, country or address. A GLEIF company counts when
Wikidata states its LEI, when full name and country are equal, or when a name without its legal
form is unique in the country. An address is used only in the operator's own country, and networks
of one company share it. The only research organization in ROR with the operator's website and
country adds its category where Wikidata has none, and its city unless it is a company (a quarter
of those name another city than GLEIF).

Company registers (`registers.json`): an entry counts when its website, else its full name, else its
name without legal form belongs to one address only. Its address fills in where only a city is
known, and only if it lies in that city: of the companies with a name alone, 4.9% were the wrong one
in Brazil, with the city 0.9%. Texas and Colorado (`is_vague`, as are the US non-profits and schools) also list foreign companies and agents:
in 42 to 47% they name another city than the known one. Without a known city, they count only when
two registers name the same town. Sole traders are left out, as their address is often their home,
and so is what follows "c/o" or "attn".

Category per ASN: first the few large networks every list disagrees on, named in
`network.json` → `known`, then the handles in `handles` (`DNIC-…` are the AS numbers of the US
Department of Defense in ARIN: military). `known` also keeps research
networks out of the government lists (Jisc, SWITCH, RedIRIS, BELNET). For all others the strongest of `network.json` → `strength` wins, and `cdn` never beats a `hosting` tag:

1. Primary: bgp.tools class and coverage — a category whose
   provider-named feed ranges (AWS, Cloudflare, T-Mobile geofeed, …) cover ≥ 50% of the
   ASN's announced space.
2. Tags (bgp.tools `dsl`/`mobile`/`vpsh`/…, risk-db): capabilities, not identity. Once a
   `dsl`/`mobile` tag is present, only eyeball tags count — ISPs carry `vpsh`/`cdn`,
   hosters never carry `dsl`/`mobile` (bgp.tools' `Eyeball` class also fires on VPN
   hosters, so it does not decide this). A bgp.tools `Carrier` with a cone of 500 networks loses
   its hosting tag. An ASN tagged both `dsl` and `mobile` (299 of 384
   `mobile`: Deutsche Telekom, Virgin Media, Sky UK, Bell, …) is converged and its
   `mobile` tag is dropped: fixed lines hold most of its addresses, mobile pools come back
   as cellular range types, and a mobile name still makes it cellular through the eyeball.
3. Eyeball: APNIC users > 1,000 on a stub ASN, or ≥ 1M on any → residential, or
   cellular when the name says mobile/GPRS/LTE/celular/…; joins the vote.
4. Silent lists, or nothing but a `weakest_tag` (`business`): the strongest of domain (`.gov`,
   `.edu`, …) or name keywords, eyeball, reverse names that type half of the announced space,
   and the kinds of the Wikidata item and GLEIF company. A `trusted` kind (education) from
   Wikidata also votes against lists. Hosting name keywords and `.host`/`.hosting` domains were
   scored against the `vpsh`/risk-db hosting tags: 64% / 81% hosting, base rate 8%.

5. Nothing at all: more than 1,000 users → residential, also for networks that sell transit. A network
   without customers or users whose name has a legal form (`company` → `forms`) and no word of a provider
   (`provider_parts`) → business. Against PeeringDB (2026-12-29, only for testing) 91% of the first are providers.
   Of the second 63% call themselves enterprise or content and 27% provider, though companies that are no
   provider rarely join it. Active networks without category 35,682 → 23,450.

Names are searched for `keywords` in their order, the first match counts. Banks, insurers, hospitals,
airports and other businesses are found last but one: unless a list tags them as a provider or they
have `institution_users` (20,000), nothing makes them residential or cellular. Before, their guest
WiFi, the word `Internet` in "Internet Bank" or a mobile brand (MTS Bank) did.

Rejected: unnamed datacenter lists as ASN coverage (X4BNet, FireHOL, MISP, ipcat, …: 62% at any
share, they include whole ISP ASNs; still range claims), hosting words `servers` (8%, root
servers), `cloud` (52%), `.cloud` (33%), `vps` (43%).
Not covered: unrouted blocks whose holder registered no ASN; only whois names them.

Carrier `mobile_code`: cellular or eyeball networks matched by name or website to MCC-MNC lists in the
operator's country; the most-matched code wins (lowest on ties).

Range type (`abuse.user_type`) splits mixed operators the ASN category cannot: a /24 block with at
least `minimum_names` (16) own reverse names, half of them with a word of one `network.json` →
`reverse` class (cellular, residential, business, hosting), becomes a weak claim (any named feed
wins, narrowest range next). `endings` do the same for operators whose names say it only by their domain,
such as `d1-online.com`, and `ranges` hold the mobile pools of German carriers without such names.

## File format

```
"IPLORE" 0x00 0x01 | header length:u32 LE | header (raw LZMA1 JSON) | sections
```

| encoding | block | content |
| --- | --- | --- |
| `keys` | 16,384 | sorted starts as varint gaps; v6 gap of upper 64 bits + low 64 |
| `ints` | 16,384 | width byte (1/2/4/8, bit 7 = zigzag delta) + fixed-width values |
| `strings` | 16,384 | one sorted pool, front-coded |

Every value: `0` = null, else `value + 1` (zigzag for signed, `scale`, vocabulary index,
flag bitmask, link row). Raw LZMA1 blocks, `[lc,lp,pb]` and delta chosen per section by
sample. Rows ranked by use or natural key. Hosts (single addresses differing from their
range) are checked before the spine.

### MaxMind DB

Each selection is also written as `dist/iplore-<selection>.mmdb` (MaxMind DB 2.0,
`ip_version` 6, smallest record size of 24/28/32 bits). IPv4 sits at `::/96`, aliased
from `::ffff:0:0/96`. Records are the `.ipl` answer as nested maps; every table row,
merged `network` map and record is written once and referenced by pointer, the first
use of a string inline and later uses by pointer when shorter. Hosts are folded into
the spine as single-address ranges. Reserved networks have `special`, and every record its `address_risk` and
`network_risk`, as the readers answer (250,030 of 250,031 addresses equal). The exception is `::/104`: MaxMind
readers keep IPv4 there. `::1` is loopback, and so is 0.0.0.1, which has the same place in the file.

### Reverse DNS

A separate file, not an `.ipl` selection:

```
"RDN1" | block count:u32 LE | per block: first address:u32, end offset:u32 | blocks
```

Consecutive addresses whose PTR names follow one pattern share a run. The pattern is a
template: literal bytes plus codes for an octet (plain, `%03`, hex), an affine value of
the address or its low 24/16/8 bits (decimal or base36, with offset and width). Several
names join with `0x1f`. A block holds about 1 MiB of runs: count, start gaps, lengths
(varints), templates split by `0x00`, raw LZMA1 `[4,0,0]` with a 2 MiB dictionary.

## Integrations

`integrations/` holds one Go package (`github.com/tn3w/iplore/integrations`): `lzma.go` (raw
LZMA1), `reader.go` (`.ipl` decoder, six fields), `rules.go` (rules), `guard.go` (headers, client
IP, download and reload of the database). The download comes from the published module `go/`. Its
reader is not used, because it decodes all 50 fields: 300 instead of 207 MB after 1,000 visitors and
130 instead of 18 ms for the first. The Caddy module (`caddy/`, own go.mod) and the
`iplore-server` sidecar (`iplore-server/main.go`, rules come from the query string) wrap it.

Rules (all three): `block_risk` (0 < x <= 1, >=), `block_service`, `block_country`,
`allow_country`, `block_category`, `allow_provider`. Matching ignores case. Rules fail closed:
the sidecar answers `400` and logs why, and Caddy refuses to load on an unknown key, an unknown
service, category or country, an unparseable, NaN, zero, negative or above-1 `block_risk`, an empty
list, malformed percent-encoding, a key given twice or a rule on a field the file lacks. The known
services and categories come from the file. `allow_provider` skips the other rules only for
records without an anonymizer `service`; use it for crawler labels (`Googlebot`), never for hosting
or VPN providers. `dry_run` logs a match and lets it pass; wrong rules and unreadable addresses
still block.

Client address: the sidecar trusts `X-Forwarded-For` (all header lines, rightmost untrusted
hop) only when the TCP peer is inside `-trusted` (default loopback); other peers are judged by
their own address. A malformed hop, an invalid peer or an empty address answers `403`; a
database read error answers `500`. A trusted peer without `X-Forwarded-For` and a private or
loopback peer with it that is not in `-trusted` answer `400`: the sidecar would judge the proxy
instead of the visitor and let everybody through. Caddy's `iplore` block takes the same list as
`trusted_proxies`; without it the client IP of Caddy counts, which follows the global
`trusted_proxies`. Client-sent
`X-Iplore-*` and underscore variants (`X_Iplore_Country`) are stripped; nginx and Traefik
drop underscore headers, Caddy strips them in the module. Provider strings lose control
characters and are capped at 128 bytes. Reserved addresses and addresses without a record get
no headers and pass.

Update: `update` in Caddy and `-update` of the sidecar download a missing file before the start and
ask for a newer one at the start and every 6 hours (`Download` of `go/`: `If-Modified-Since`, GitHub
if the server fails). A failed update is logged and the present file stays. The folder must be
writable.

Reload: the database is re-read at most every 5 s after the file changes. A file that fails
the structural check (header, offsets, sections, key order) is rejected, the previous
database keeps serving and the error is logged once per distinct message. All `iplore` blocks of
Caddy with the same file share one database.

Routing: the examples apply the strictest policy to every path and relax it only for the exact
routes `/open`, `/allow-country` and `/no-hosting` (case-sensitive, nginx and Traefik match the
normalized path). Anything else, including `/Open` or `/open/../x`, gets the strict policy.
Upstream paths are not normalized by nginx; keep relaxed routes to plain segments. Traefik
drops underscore headers, rejects encoded slashes and has no forwardAuth timeout, so
`respondingTimeouts` bounds a hung sidecar; nginx sets short `proxy_*_timeout` on the auth
locations. Upstreams get `X-Forwarded-For` from the proxy, `Forwarded` and `X-Real-IP` are
removed. nginx cannot strip unknown `X-Iplore-*` names (only the six it overwrites).
Containers run non-root, read-only, `cap_drop: ALL`, `no-new-privileges`, images pinned by
digest.

Setup per server: `integrations/caddy/Caddyfile`, `integrations/traefik/*.yml`,
`integrations/nginx/nginx.conf`.

| server | design | size |
| --- | --- | --- |
| Caddy | module `http.handlers.iplore`, built with xcaddy | caddy binary +65 KB |
| Traefik | `forwardAuth` to `iplore-server`, `authResponseHeaders` for the six `X-Iplore-*` | see below |
| nginx | `auth_request` to `iplore-server`, `iplore_headers.conf` | 6.6 MB static |

Traefik needs `trustForwardHeader: true` (otherwise it replaces `X-Forwarded-For` by the
connection address) together with entrypoint `forwardedHeaders.trustedIPs` (drops the header
from untrusted peers); `iplore-server -trusted` lists the same proxy CIDRs, nginx passes
`$http_x_forwarded_for, $realip_remote_addr` so the sidecar applies the same rule. Both send no
other header of the visitor to the sidecar. nginx keeps connections to it open (`keepalive`);
Traefik keeps at most 2 idle ones, which cannot be configured for `forwardAuth`. A match
answers `403` from the sidecar, a `204` copies the headers, and headers missing from the
answer are removed from the request. The decoder runs native, cold and warm requests stay
below 25 ms with `iplore-full.ipl`. Caddyfile paths starting with `/` need the matcher `*`.

`integrations/test.sh` copies the release files from `crates/bindings/data/` (or downloads them) to
`integrations/.scratch/` (ignored), runs `go vet`/`go test` for both modules, diffs the Go
decoder against `iplore` on 200 addresses for three databases, then starts all three servers
with `docker compose` and checks cold/warm latency below 100 ms, headers, `403`s, IPv6, forged
`X-Forwarded-For` (several lines, malformed hops), forged and underscore `X-Iplore-*`, path
case/encoding/dot-segment variants, sidecar rule errors, sidecar down or hung (never `200`)
and a truncated database during reload (old data keeps serving).
CI: `.github/workflows/integrations.yml`.

Publishing: `go install github.com/tn3w/iplore/integrations/iplore-server@latest` and
`xcaddy build --with github.com/tn3w/iplore/integrations/caddy` install the newest tags. Tag
`integrations/vX.Y.Z` first, then `integrations/caddy/vX.Y.Z`, whose `go.mod` must require the
former (its `replace` only serves local builds).

## Data files

| file | holds |
| --- | --- |
| `sources.json` | database fetches with `license`, `license_url` (+ `attribution`), host headers, geofeed fetch limits |
| `feeds.json` | 1,202 feeds: `license`, `license_url`, `ranges`, `section` (only the JSON list of this name is read), `scope`, `format`, `regex`, `hosts`, `geofeed`, `announced_by` (its rows count only where these AS numbers announce the range), `listing`, `except` (ranges the feed is wrong about), `suffix`, `provider`, `user`, `service`, `evidence`, `threat`, `window`, `quality`, `group`, `flags`, `weak`, `trusted`, `shared`, `yields_to`, `not_in` (a category of networks) |
| `emails.json` | lists of disposable email domains and mail providers with `use`, `license`, `license_url` |
| `crawlers.json` | reverse name suffix of every crawler, with the page of its operator that documents it |
| `schema.json` | vocabularies, tables and column kinds, snapping, file format, natural orders |
| `scoring.json` | ratings, trust, network risk, blocklist, inference brands |
| `licenses.json` | commercial use and duty of every license name |
| `network.json` | `mailboxes` whose stated contacts stay although a carrier uses them too, route/holder limits, holder company share, reserved registries, category sources, strength, coverage share, keywords, eyeball rule, reverse name classes with `words`, `endings` of whole names and `ranges` checked by hand |
| `registers.json` | company registers: columns or patterns of `names`, `website` and `address`, `keep` and `drop` conditions, `rewrite`, `parts` of one download, `seats` (a second file with the addresses), `is_history` (Slovakia's JSON with all former names and seats), `is_licenses` (pages of the Greek JSON), `issuer` (the certificate a server leaves out), `is_vague` |
| `companies.json` | `outdated_networks`: AS numbers a Wikidata item no longer holds, legal forms, words too common to match a company, GLEIF kinds left out |
| `place.json` | snap radii, confidence, `unplaced` (the confidence of anycast and unannounced ranges), `widest_city_radius_km` (no city beyond it), votes, widest borrowed block, `postal_codes` (Taiwan), region and country fixes, countries whose districts are regions, EU, US DMA labels |
| `text.json` | diacritic folding, placeholders, junk, street words, parser regexes |

## Results (2026-11-06)

| build | bytes | predecessor |
| --- | ---: | ---: |
| full | 19,190,020 | 19.2 MB |
| place | 6,373,655 | 6.3 MB |
| network | 6,224,263 | 7.4 MB |
| abuse.anonymizer+abuse.provider+abuse.risk | 5,264,624 | – |
| abuse.anonymizer=tor_exit_node | 10,484 | – |
| place.country.code | 469,727 | 378 KB |
| blocklist.netset | 7.2 MB, 418,245 CIDRs | 9.4 MB, 619k |

- Categories of the 1,500 largest ASNs by APNIC users: residential 1,049, cellular 316,
  hosting 70, transit 20, none 22 (before: transit 267, cellular 202); `mobile_code` on 29% of
  sampled addresses (was `mnc` 6%), `website` 88% (was 63%).

- 2026-12-23, same inputs before → after, 20,000 random v4 / 5,000 v6 addresses:
  `operator.address` 59.8 → 80.3% / 46.8 → 56.6% (GLEIF names without legal form, wider Wikidata
  seats, ROR, shared by networks of one company), `region.iso` 95.8 → 97.2% / 92.6 → 94.2%,
  `cloud_region` on 5.3% / 1.5%. Any risk: ThreatFox 32.9 → 37.1%, AbuseIPDB 78.7 → 80.5%, forum
  spam 36.6 → 37.0%; large websites stay below 0.4. Full file +362 KB, blocklist +5,532 CIDRs.
- 2026-12-28, 280 more feeds, before → after: held-out ranges v4 61,382 → 115,988, v6 62,906 →
  70,556, so the scores are not directly comparable: v4 country 98.3 → 98.6%, within 50 km 89.1 →
  90.9%, city 79.7 → 85.0%; v6 98.9 → 98.9%, 93.1 → 92.3%, 79.8 → 78.9%. Full file 21.20 → 21.14 MB,
  blocklist 446,045 → 451,996 lines (+1.3%). None of 325 addresses of large websites and public
  resolvers has a risk of 0.4 or more.
- 2026-12-29, 236 more feeds, before → after: held-out ranges v4 116,039 → 123,761, v6 → 70,870, so
  the scores are not directly comparable: v4 country 98.6 → 98.5%, within 50 km 90.9 → 90.6%, city
  85.2 → 85.2%; v6 98.9 → 98.8%, 92.2 → 92.0%, 77.7 → 77.6%. Full file 21.2 → 21.3 MB, blocklist
  455,898 → 448,984 lines (-1.5%). None of 321 well-known addresses has a risk of 0.4 or more.
- 2026-12-29, 21 of 24 company registers, same inputs before → after: networks with a street 22,409 →
  34,437 of 124,180, with any address 42,710 → 49,636. Most in Brazil, the UK and the US. SIRENE, the
  Romanian and the Singapore register were only tested on a part of their files.
- 2026-12-29, same inputs before → after, 40,000 random v4 / 5,000 v6 addresses: postal code 90.3 →
  92.4% / 82.2 → 85.1% (Wikidata where GeoNames has none and one plain code is stated, 46 cities of
  Taiwan), `mobile_code` 31.9 → 32.4% / 25.0 → 25.3% (`mobile_codes`, found with the Android and GNOME
  carrier lists; their other matches name the host of a reseller). 234 peering networks from the
  member exports of 62 operators: `exchange` 65 → 234, right city 70 → 182 of 182. Yahoo's geofeed:
  right city 442 → 455 of 594 rows, 106 of the others are not announced at all.
- 2026-12-29, `accuracy` as the source states it, no longer raised to the median of all ranges nor to the
  distance of DB-IP's place: median of 1,500 random v4 addresses 690 → 200 km, at most 25 km for 0 → 31%.
  The published city lies inside it for 96.3 → 89.8% of the held-out v4 and 97.3 → 91.2% of the v6
  ranges, MaxMind's own radius holds 90%. Places and cities stay the same.
- 2026-12-29, relations against CAIDA (only for testing): sales the wrong way round 715 → 291, right
  98.7 → 99.0% of those CAIDA knows, found 82.0 → 81.2%, equal cones 91.4 → 91.6%.
- 2026-12-29, two lists without a license, same inputs before → after: `knock_knock` (37,460 addresses
  that tried to log in to honeypots in 30 days, 19% without any risk before) and `bsdly_greytrap` (2,915
  that wrote to spam traps in 24 hours, 85%). Blocklist 448,890 → 451,904 lines (+0.7%), full file
  +30 KB. None of 763 addresses of large websites, mail servers and resolvers changed.
- 2026-12-30, 18 feeds and two registers, same inputs before → after: of 100 assigned blocks of each RIPE
  exchange pool `exchange` 18 → 100 (v4) and 22 → 100 (v6). 264 more networks with a street from US
  non-profits and schools: their town is the one in GLEIF for 76 and 83%, so they are `is_vague`.
  Blocklist 448,893 → 454,135 lines (+1.2%), the canaries are unchanged.
- Places against RIPE Atlas probes (2026-12-24, 16,357 v4 / 8,391 v6 blocks, only for testing, their
  terms forbid commercial use): within 50 km MaxMind 71.5 / 65.2%, DB-IP 66.2 / 64.7%, iplore
  73.0 / 72.6%, with every borrowed city 73.6 / 73.4%. IP2Location LITE reaches 85% there, but only
  57% in blocks where no probe was before: it contains the probes. Test only with new blocks.
  Without gain: majority votes with IP2Location, ipapi.is (47%), place words in reverse names (2% of
  the blocks, 81% right where iplore has 83%).
- `geolocatemuch_geofeeds` (2026-12-22) collects the geofeeds of thousands of operators and replaces those
  found through the closed registry databases. It makes the held-out test harder: city
  v4 82.5 → 77.1%, v6 94.0 → 74.1%, because ranges of few large operators no longer dominate it.
- Holdout city agreement (every 10th geofeed row held out): v4 81.6%, v6 81.8%; with
  borrowed DB-IP cities and registry holders (2026-11-14) v4 82.5%, v6 81.9%.
- LACNIC whois geofeeds (48 operator feeds, 34k rows) and the Hetzner geofeed (169k rows,
  not referenced in RIPE whois), same inputs before → after: held-out rows v4 60,547 →
  62,433, v6 76,573 → 91,817; city agreement v4 81.0 → 81.3%, v6 79.0 → 82.7%. Addresses
  inside LACNIC-referenced geofeeds answer from the geofeed (confidence 95) in 52% of
  samples, before 4%.
- Natural Earth admin1 pads DBF fields with NUL bytes; trimming only spaces had left every
  `gn_a1_code` unmatched. Fixed, `region.iso` on 2,000 delegated v4 / v6 addresses:
  67.2 → 89.0% / 62.2 → 87.7% (RIPE 44 → 81%, APNIC 59 → 90%).
- Region codes: manual `region_fixes`, then Wikidata (GeoNames ID P1566 → ISO 3166-2 P300,
  one SPARQL query), then ISO name match, then Natural Earth.
  The old "country + GeoNames admin1 code" rule disagreed with Wikidata on 530 of 999
  regions (Tokyo `JP-40` is Fukuoka, Aichi `JP-01` is Hokkaido, Riyadh `SA-10`, Madrid
  the province `ES-M`) and was dropped; ~9% of sampled v4 addresses had a wrong code. Name
  match agrees with Wikidata 98.9%, Natural Earth 96.6%.
- 2026-12-30, 89 more feeds, same inputs before → after: 321 of 325 sampled addresses of mail senders have
  their name (before: 3). Country as stated by the operator for 198 → 248 of 250 tunnels of Hurricane
  Electric and 156 → 221 of 224 networks of Akamai, whose geofeed is read for the place only: its header
  forbids naming Akamai by it. Blocklist 448,941 → 449,749 lines (+0.2%), full file +21 KB.
- 2026-12-30, registers of Taiwan, Canada's charities and Mexico, same inputs before → after: 286 more networks
  with a street (Taiwan 181), none replaced. The town is the one in GLEIF for 8 of 8 in Taiwan and 49 of 53 in Canada, the other four only spell it differently.
- 2027-01-02, 13 geofeeds and 3 mail senders, same inputs before → after: city as in LACNIC's geofeed service for 9,590
  → 11,014 of 13,910 rows, TEC 4,935 → 17,219 of 21,703, ThreatOff 829 → 1,179
  of 7,797 and right country 6,654 → 7,797. Atlas probes within 50 km: v4 10,223 → 10,223 of 13,620, v6
  4,929 → 4,935 of 6,730. Held-out ranges v4 123,812 → 126,457, so the scores are not directly comparable:
  country 98.5 → 98.5%, within 50 km 90.9 → 90.2%, city 85.1 → 83.6%; v6 98.8 → 98.8%, 93.4 → 93.5%,
  79.7 → 79.8%. Full file 21.45 → 21.49 MB.
- 2027-01-02, `ip2region` and names with a legal form, same inputs before → after: 20,000 random v4 addresses of
  mainland China with a city 15 → 76%, Atlas probe blocks there within 50 km 296 → 342 of 491, their
  country right for 145 of 145 new ones. `bench-place` stays the same. 43 operators get their name
  back, 8 AS numbers the satellite flag. Full file 21.45 → 21.49 MB.
- 2027-01-02, CRTC register, RouteViews collector in Santiago, Docomo, two geofeeds, same inputs before → after:
  streets for 136 more Canadian networks, the town agrees for 43 of 48 companies (5 name another office); peerings
  129,095 → 131,313, sales and cones the same; city as in the geofeeds of Logic 60 → 95 of 96 and Greenlight
  220 → 251 of 269; of 150,000 random v4 addresses 3 have another place and 3 another user.
- 2027-01-02, registers of Croatia and the Australian charities, 29 feeds, pools of exchanges, same inputs before →
  after: streets for 39 more networks in Croatia and 62 in Australia, the town agrees for 14 of 14 and for 37 of 62
  known before (the others mostly name a suburb); blocks for exchanges typed as such, ARIN 50 → 187 of 241 v4 and
  45 → 166 of 169 v6, the other v4 blocks are routed by networks; of 100,000 random v4 addresses none has another user.
- 2027-01-02, Slovak register of legal entities, same inputs before → after: streets for 134 more networks, the town
  agrees for 42 of 42 known before; 555 MB more to download once a week, read in 2.5 minutes.
- 2027-01-02, registers of Greece and Serbia against the published file: streets for 57 and 56 networks without one;
  of the 8 known before 4 have the same town or postal code. Private persons are left out.
- Coverage of 2,000 delegated v4 / v6 addresses (2026-11-14, before → after): city
  43.5 → 95.1% / 9.6 → 94.0%, operator company 90.9 → 98.2% / 84.4 → 98.0%, abuse email
  79.0 → 88.4% / 35.9 → 65.0%, category 80.7 → 86.5% / 38.2 → 54.7%; full file +151 KB.
- Datacenter neighborhood, hosting keywords, lease ranges, converged eyeballs (2026-11-15,
  same inputs before → after, 200 random v4 addresses per provider, any risk): DigitalOcean
  45 → 83%, Contabo 4 → 73%, Scaleway 4 → 24%, GCP 1 → 22%, Vultr 2 → 14%, Tencent
  0 → 14%, Alibaba 2 → 12%, Hetzner 1 → 7%; AWS, Azure, OVH, Linode unchanged (sparse
  listings or no hosting ASN category). Blocklist 420,298 → 422,031 CIDRs (+0.4%), full file
  +821 KB; canaries unchanged.
- Reserved space (127.0.0.1, 10/8, 169.254/16, 100.64/10, 224/4, ::1, fe80::/10,
  fc00::/7, 2002::/16, …) answers nothing.
- Spot checks: 1.1.1.1 Cloudflare AS13335 anycast; 185.220.101.1 tor_exit_node;
  66.249.66.1 Googlebot crawler, no risk; 172.224.226.1 private_relay published;
  98.97.0.1 Starlink satellite.
- Union vs full (100k addresses): 0 mismatches for place, network, abuse and, without /24 snapping
  since 2027-01-02, place.country.code (27 before, the file grew from 0.5 to 0.7 MB).
- Reader: open 0.4–3.5 ms; cold lookup 0.2 µs–0.58 ms; warm 360k/s (full, 2026-12-24), 700k/s (place),
  3.3M/s (country), 7.8M/s (Tor); peak RSS up to 100 MB (full). Each lookup walks every link once
  (spine → network → operator, …) and reads all fields from the resolved rows.
- Every header carries the license list of all 1,274 sources and feeds (~5 KB).

## Sources

Keys in `.env` (never logged; missing key = source skipped):

| key | used for | without it |
| --- | --- | --- |
| `MAXMIND_LICENSE_KEY` | GeoLite2 City, the leading place source | v4 city agreement 81.6% → ~54% |
| `IPINFO_TOKEN` | IPinfo Lite AS domain | `operator.website` fallback lost (website 88% → 63% of addresses) |
| `IP2LOCATION_TOKEN` | IP2Proxy LITE PX1 | 3.6 million public proxies, 98% of them |
| `BGPTOOLS_USER_AGENT` | contact UA bgp.tools requires (not a secret) | ASN classes and tag lists fail |

Measured and dropped (rebuild without the source, compare 100k addresses + feed overlap +
holdout): IP2Location DB11 (v4 city agreement better without: 79.3% → 81.6%), IP2Proxy
(website fallback only), MaxMind GeoLite2-ASN (no field changed), AbuseIPDB API (1% of its
IPs not already in keyless mirrors), AlienVault OTX (610 unique IPs per month), Cloudflare
Radar (ASN data duplicates PeeringDB), ARIN bulk whois (access not granted). Per-host auth headers live in `sources.json` → `host_headers`.

Feed candidates skipped (verified 2026-11-06 and 2026-11-14; revisit if size or role is
solved):

| candidate | URL | why skipped |
| --- | --- | --- |
| AbuseIPDB mirrors, DataPlane, StopForumSpam, GreenSnow, DShield, Turris, Binary Defense, abuse.ch ThreatFox and URLhaus, CleanTalk | removed 2026-12-22 | their terms forbid commercial use or passing the data on |
| IPsum | `stamparm/ipsum` | copy: holds 97–99% of AbuseIPDB's daily list, DataPlane, GreenSnow and Turris |
| FFraud | `FFraud-com/ip-fraud-database` | copy: holds 99.6% of AbuseIPDB's addresses last seen 60–180 days ago and 92% of ThreatFox |
| Vetter, ip-db.com | `vetter.sh`, `ip-db.com/en/datasets` | no redistribution / merges closed lists |
| James Brine, myip.ms (also FireHOL `myip`), FireHOL `firehol_proxies` | removed 2026-12-22 | non-commercial / no redistribution / contains iBlocklist, for personal use only; its large part, IP2Proxy LITE, is read from the publisher (only PX1 and PX10 are CC BY-SA 4.0) |
| FireHOL level1 | `iplists.firehol.org/files/firehol_level1.netset` | contains bogons (`0.0.0.0/8`, `10.x`); level4 (186k) too broad |
| bitwire inbound / outbound | `bitwire-it/ipblocklist` `inbound.txt` (67 MB, 1.4M IPs) / `outbound.txt` (99k) | aggregate of feeds already listed |
| romainmarcoux | `romainmarcoux/malicious-ip` `full-40k.txt`, `malicious-outgoing-ip` | arbitrary 40k cut of mixed sources |
| Data-Shield critical | `duggytuxy/Data-Shield_IPv4_Blocklist` `prod_critical_*.txt` | 120k IPs, overlaps `datashield` |
| 100k-entry proxy lists | `MuRongPIG/Proxy-Master`, `ErcinDedeoglu/proxies` (65k–100k each) | mostly dead, bloats host list |
| MISP `public-dns-v4` | `MISP/misp-warninglists` `lists/public-dns-v4` | 63k resolver hosts, no matching `user` class |
| MISP `hetzner` | `lists/hetzner` | 166k single IPs; `hetzner_ranges` has the 92 CIDRs |
| MISP `sinkholes`, `smtp-sending-ips`, `dynamic-dns` | `lists/*` | no fitting category / hostnames only |
| hagezi DoH | `hagezi/dns-blocklists` `ips/doh.txt` | public resolvers, no fitting category |
| O-X-L `ip/kind_{crawler,hosting,isp}`, `net/kind_isp` | `O-X-L/risk-db-lists` | 430k–1.4M entries, up to 20 MB |
| dataplane `proto41` | `dataplane.org/proto41.txt` | 6.6 MB, tunnel protocol not abuse by itself |
| Stanford ASdb | `asdb.stanford.edu/static-website/data/<date>_categorized_ases.csv` | "satellite" = satellite TV/cable; 55% of hosting ASNs also ISPs |
| bgp.tools `anycast`, `tor`, `ddosm`, `vpn` tags | `bgp.tools/tags/<slug>.txt` | capability tags, ASN-wide: `vpn` covers China Unicom, Cloudflare, Amazon; `ddosm` is not a CDN |
| stale mirrors | AlienVault reputation (2021), FireHOL `nixspam`, `et_botcc` (2021), `normshield` (2020), `datacenters` (2019), `cybercure`, `graphiclineweb`, `iblocklist_malc0de`, `cleantalk_new_1d`, `vxvault` | source file older than 3 months |
| ThreatHive | `threathive.net/hiveblocklist.txt` (185k) | correlates 20+ public feeds already listed (61% overlap) |
| CAIDA pfx2as, as2org, as-rel2, AS Rank, PeeringDB, RIPE, APNIC and AFRINIC database dumps | removed 2026-12-22 | their terms forbid commercial use or passing the data on |
| C2IntelFeeds, Maltrail trails, C2watcher | `drb-ra/C2IntelFeeds` (copy with an MIT label: `mthcht/awesome-lists`), `stamparm/trails`, `Xanderux/C2watcher` | CC BY-NC-SA / commercial license needed, only the program is MIT / CC BY-NC; `c2magnet` replaces them |
| Indicators of ESET, Unit 42, Volexity, Prodaft, ThreatLabz, davidonzo | GitHub | 0–5 new addresses each |
| IXPDB | `api.ixpdb.net` | no licence, all rights reserved |
| MISP `*-nt-scanning` (Bufferover, Cyberresilience, IPIP), `vpn-ipv4/6`, `stackpath` | `MISP/misp-warninglists` | duplicates of listed scanner lists / X4BNet mirror / empty since the CDN shut down |
| Umkus datacenter ASNs | `Umkus/ip-index` `data/asns_dcs.csv` | ASN numbers only, last update 2025-12 |
| CleanBrowsing, Control D resolvers | `cleanbrowsing.org/filters`, `controld.com/free-dns` | addresses only rendered client-side, not verifiable |
| Viriback C2 tracker | `tracker.viriback.com/dump.php` | full history since 2019, no window |
| Threatview Cobalt Strike C2, Perfect Privacy (gluetun), New Relic synthetics, SparkPost SPF | `threatview.io/Downloads/High-Confidence-CobaltStrike-C2 -Feeds.txt`, `gluetun-servers` `perfect privacy.json`, `nr-synthetics-assets` `ip.json`, `_spf.sparkpostmail.com` | last generated 2026-02 / 404 / 403 / SPF `exists:` macro, no list |
| LittleJake, GoodBots `semrushbot`, rezmoss and lord-alfred mirrors | `LittleJake/ip-blacklist`, `AnTheMaker/GoodBots`, `rezmoss/cloud-provider-ip-addresses`, `lord-alfred/ipranges` | aggregate of listed feeds / one IP / mirror official lists already fetched |
| SSLBL IPs, darklist.de, CruzIT, C2-Tracker | `sslbl.abuse.ch/blacklist/sslipblacklist.txt`, `darklist.de/raw.php`, `cruzit.com/xwbl2txt.php`, `montysecurity/C2-Tracker` | deprecated 2025 / empty / parked / 404 |
| Turkish Cyber Security Directorate (USOM) and its mirrors | `siberguvenlik.gov.tr` API, `Tagoletta`, `elliotwutingfeng` | site terms forbid passing the data on without written permission |
| CriticalPathSecurity | `CriticalPathSecurity/Public-Intelligence-Feeds` | origin of 18,878 "C2" addresses not named, contains Cloudflare / 2.4% confirmed by other lists |
| ISX DNSBL, CaptSpify, MagicTeaMC, scriptzteam | `bl.isx.fr`, `CaptSpify/abusive_ips`, `MagicTeaMC/bad-ips`, `scriptzteam/badIPS` | partly copied from "another block list" / spoofed addresses, never expires / 1.6M without origin / copy of IPsum |
| Criminal IP, Adversary-Hunter, NDY-A, CrowdSec copies | `criminalip/C2-Daily-Feed`, `NDY-A/malware-egress-blocklist` | no license / Shodan data / AlienVault OTX data / copy of a closed list |
| Stratosphere AIP, The Hateful List, NERD, honeynet.asia | `mcfp.felk.cvut.cz`, `Luccifer/The-Hateful-List`, `nerd.cesnet.cz`, `honeynet.asia` | last update 2026-08 / one day old, blocks unexplained / 1.5% and 4.2% new |
| Ultimate Hosts, mastodon spam ranges, `tyabus/banned_ips` | GitHub | no confirmed address / 34 ranges / hosting ranges chosen by hand |
| Local blocks of Wikipedia | `en.wikipedia.org/w/api.php?list=blocks` | pages of 500 only, then no answer; global blocks are read already |
| FCC Form 499 filers, NIC.br owners | `apps.fcc.gov/cgb/form499`, `ftp.registro.br` | refuses automated access / "distribution, commercialization, reproduction [...] expressly prohibited" |
| rezmoss Selectel, Qrator, CDNvideo, EdgeCenter, VK Cloud | `rezmoss/cloud-provider-ip-addresses` | whole announced space of their AS, not a published list (verified 2026-12-23) |
| Lumar, Freshping, Kimi-User, Kimi-SearchBot | `lumar_ip_list_feb_2026.json`, GoodBots `freshpingbot`, `kimi.ai/policies/*.json` | dated file, mostly regional proxies / service ended 2026-03 / same four addresses as KimiBot |
| cl0q, Conare, Sofya, Hydrozen, CookieHub, OneUptime, IsonSearchBot | `<site>/bot/ips.json` and similar | 1–6 addresses of little known services |
| Mozilla VPN, Mullvad app relays, Windscribe browser list, Datadog synthetics | `vpn.mozilla.org/api/v1/vpn/servers`, `api.mullvad.net/app/v1/relays` | same servers as the listed feeds, or only their entry addresses |
| Proton VPN location | `api.protonvpn.ch/vpn/location` | shows only the address of the visitor |
| Brave | its crawler page | no list or DNS check on the page |
| cdncheck Tencent, Alibaba, Baidu, Jiasule, Yundun | `projectdiscovery/cdncheck` `sources_data.json` | typed in without a source; of the /24 that DNS answers for 250 places in China 14 to 24% are in it, none for the last two. Wangsu: 45% of 391 (2027-01-01) |
| Netlas IOCs, rtbh.com.tr, BPH_Research, InsightFlare | `public.netlas.io/netlas_sslbl_malicious_hosts.csv`, `list.rtbh.com.tr`, GitHub | half of the "ransomware" servers are home connections / 78% have a risk of 0.4 already, 21 of 200 belong to Google / 22 of the confirmed or suspected networks are active with a risk below 0.4: some changed the owner, the others get few reports for their size / made from PeeringDB |
| Geofeeds of Aeza, BlueVPS, Namecheap, FlokiNET, HostDare, Enzu, Spartan Host, WebHorizon | `<site>/geofeed.csv` | found through the registries already, no row in a wrong country that is not rented out |
| HoneyLabs, Public Mosaic | `honeylabs.net/feed/exploiters`, `publicmosaic.com/feed/iocs.csv` | passing the data on or commercial use needs a paid licence |
| SiberKapan | `siberkapan.org/api/v1/list/txt` | does not say which rows come from GreenSnow, Emerging Threats and others |
| OpenProxyDB, badiplist | `NetworkCats` on GitHub | blocks of the single Wikipedias without a date, 2 of 3 single proxies known / 97% known |
| Agentic Attack Detections, pop3gropers | `ThreatDefence/agentic-attack-detections`, `home.nuug.no/~peter/pop3gropers.txt` | 235 servers seen in 2026-11 / never expires, 82% home connections |
| QQWry, ip-location-db, Merged-IP-Data | GitHub | copy of a commercial database without a licence / made from the registries, RIPE RIS and databases already read / merges the same databases |
| Collections Open-Source-Threat-Intel-Feeds, threat-intelligence-feeds, awesome-lists, deepdarkCTI | GitHub | everything else is known, offline, needs a key or has no addresses (2027-01-01) |
| Collections ip-radar, ipscout, NETSHIELD, ipapi.is | GitHub | the same lists again, or feeds that need a key |
| O-X-L `net/kind_crawler`, `asn/kind_{crawler,vpn}`, `{ip,net}/kind_vpn`, `ip/kind_{maybe_hacked,scanner}`, `net/kind_scanner` | `O-X-L/risk-db-lists` | files 172–181 days old; 198 of 200 sampled "crawler" addresses are home and mobile users of VNPT, FPT and China Mobile; whole hosting networks named VPN |
| VoIPBL | `voipbl.org/update` | contains 0.0.0.0, 7.2% unrouted addresses and the websites of Netflix and Let's Encrypt; 73% in no other list |
| Old proxy lists: clarketm, jetkai, ShiftyTR, vakhov, r00tee, proxifly, dpangestuw, TheSpeedX, mmpx12 | GitHub | not updated for 130–1,370 days, or fresh files that repeat those old ones |
| sudesh0sudesh Surfshark, TorGuard, ExpressVPN, CyberGhost | GitHub | 575–609 days old; `surfshark_servers` and gluetun are newer |
| Feodo Tracker, SSL Blacklist | `feodotracker.abuse.ch/downloads/ipblocklist*.txt`, `sslbl.abuse.ch` | CC0, but the address lists are unchanged since 2026-03 and 2025-01 |
| ImageKit, RSS API copies | `AnTheMaker/GoodBots` | 1,097 and 915 days old; ImageKit is read from its own list |
| Snort, Talos, Bambenek, Dan.me.uk Tor | `snort.org/downloads/ip-block-list`, `talosintelligence.com/documents/ip-blacklist`, `faf.bambenekconsulting.com/feeds/c2-ipmasterlist.txt`, `dan.me.uk/torlist` | 403/404/rate-limited without a key or allowlisted UA |
| lula73 | `lula73/bot-detector` | 205,252 decoy visitors in home networks, listed for months, 187,856 with one expiry date / scanners listed for 18 months (verified 2026-12-28) |
| SmartLoader C2, Serp07, HProxy | `studennikov-serg/smartloader-c2-tracker`, `Serp07/dude_blacklist_ip`, HProxy | keeps servers of 2025-03 / nothing expires / 98% known |
| Geofeeds with one city for most rows | Tele2, Videotron, Fastwyre, Tricolink, Sunwire, AS4226, Database Mart, EBOX, Devoli, CentraCom | the head office, not the place of the addresses |
| Geofeeds of address brokers, SFR, Altima, Versa | IPXO, IPv4Center, Code200, InterLIR, PrefixBroker, SFR upload of 2023 | rented space / no reference in the registry / refuses the builder or answers rarely |
| SPF of GoDaddy, Locaweb, one.com, Cloudflare Email, cyber_Folks, LH.pl, `spf.aliyun.com`, KingHost, Jino, Hostland, Netim, Onet, SendCloud, plala | `_spf.*` | ranges shared with other services, too wide |
| SPF of SoftBank, HiNet, Netvigator, Frontier, Oi, Mailganer, parts of au and Orange | `_spf.*` | also hold customers, phones or other companies by their reverse names (verified 2026-12-30) |
| danilgpt85, 0x1-so | `danilgpt85/scanner-ip-list`, `0x1-so/honeypot-blocklist` | only 2% in no other list (verified 2026-12-30) |
| Government domains of Software Heritage | `SoftwareHeritage/world-gov-domain-names` | CC0, but the new ones are mostly French laboratories, museums and schools without a sector |
| Prefixes of RouteViews São Paulo and AMS-IX, ASPA records | `archive.routeviews.org`, `console.rpki-client.org/rpki.json` | both are read for peers only; usable: 25,533 and 5,571 more prefixes, 7,292 signed provider pairs; need code |
| Brazilian routing registry (TC) | `ftp.radb.net/radb/dbase/tc.db.gz` | cities of 11,481 prefixes, terms do not clearly allow passing them on: ask first |
| opengeoip geofeed catalog | `opengeoip/geofeeds` | without address brokers it changes the place of 17 of 1,620 Atlas probes, 5 for the better and 11 for the worse, for 7,000 more requests (5,021 tried, 2026-12-30) |
| ipverse categories | `ipverse/as-metadata` | CC0, but where we have none it guesses by names: "Adhesives Research" is education, "Capital City Home Loans" government (verified 2026-12-30) |
| Sat-geoip | `ipanalytics/Sat-geoip` | everything derived from it must exclude certain parties too |
| M-Lab, OpenINTEL, PCH, LACeS, RIPE RIS | their sites | signed agreement / non-commercial / logo on the product, revocable |
| Avastel, 1 day | `antoinevastel/avastel-bot-ips-lists` | 499,798 mostly shared home addresses, 5% of them listed the next day, the author advises against blocking; the 8-day ranges are read |
| CZ.NIC HaaS | `haas.nic.cz/stats/export/` | usable: 5,754 SSH attackers in 7 days, 18% new; the [terms](https://haas.nic.cz/static/pdf/en/conditions_of_use_of_haas.pdf) reserve the database right (3.5) and grant nothing: ask first |
| PSBL, SERPRO, Public Mosaic | `psbl.org`, `serpro.gov.br` blocklist | needs rsync, 62% in clouds / no license, origin not stated / license needed for feeds |
| Litport proxies, copy of the PIA servers | `litportnet/free-proxy-list`, `Joe12387/open-source-vpn-ip-lists` | exits change within 20 minutes, 45 on CDNs / second-hand |
| OpenProxyDB | `NetworkCats/OpenProxyDB` | CC0, but blocks have no date and can be years old, 71% in no other list (verified 2026-12-30) |
| Discord link previews | `cdn.discordapp.com/ipranges/discord.json` | all 20 are in `discord_ranges` (verified 2026-12-30) |
| Fixed lists of single cloud addresses | Workato, Braze, Customer.io, Klarna, Make, Snyk and 30 more | on documentation pages only, rented addresses change owner unnoticed |
| Geofeeds of Claro and Vivo Brazil, Aruba, EGIHosting | GitHub | personal accounts, 15 million addresses, ask the operators / of 2023 / broker |
| Geofeeds of ArisKISP, zuuab, SparkTech, Des Capital, PIT Peru, MoeDove, beakonet | `ariskisp.com`, GitHub | mostly ranges that others announce, leased or of customers; few of their own change (2027-01-02, as the rows below) |
| Geofeeds of SNTISP, Tube-Hosting, InstantNode | `sntisp.com`, `tube-hosting.com`, GitHub | one city, the same as ours already / Eygelshoven is not in GeoNames |
| Copies of the geofeeds of NTT and Linode | `python-modules/geofeed-tools`, `tuna4ll/bitcoin-infrastructure-independence` | test data of others, the operators' own are read |
| Geofeeds that change next to nothing | 3hcloud.com, acquirebpo.com, adamseew, allianz, arcticfoxnetworks, as-snark, as213151.net, Atomic-Networks, avondale.edu.au, capti.com.au, ccts.com.au, cflmmercer, chacal1231, cloudlink.nz, cog-ms, crystalwatersfibre.net.au, daryll-swer, datacenter-volia, ebox-as1403, edgevana.com, EIS-Engineering, emutel.com.au, entecnet, exodus.host, fastrack-technology, fbw-networks, feenix.co.nz, ffimsl, fiboss.com.au, ftp.registro.br, GalaxyDigitalPublic, gathering, giancarlo-dinardo, Gigafy-US-NOC, gohaywire, gold.net.au, grangeresources.com.au, GrapheneOS, Grupoedivaldo, hostednetwork.com.au, hut8corp-legacy, img1.wsimg.com, ImOnCommunications, innov8it.com.au, intelite.com.au, introserv.com, ip.me, ipregistry, iptelco.com.au, Ivanjuniior, ix.gu, jb3, JouanDeag, juanfrancisco-18, KawaiiNetworks, keiranchippendale, kesko-dev, knetsystem, LangYa466, lietparkas, Limon-MineDel, localpref.com.au, lolocompany, malugapy-sudo, mariix.net, MCdawanjia, megnet-in, metacrypt-networks, MiguelEduardoNunez, moesoha, mqng, MrMoreira, netbright.com.au, netinvent, Nextlink-Internet, Novanet-Studio, null31, obeone, orangejx, osi.com.au, pentanet.com.au, Perspektiva-IT, perthmint.com, pmci.pw, Potat0000, pravhjp, Purple-Cow-Internet, pwtsai, Qubitbytesltd, Ray1020-a, rbe.net.au, rbsofttechnology, redswitches.com, renylson, rileynet.stream, rotkonetworks, safercities.com, Sakarin-Network, servinga, SessionHu, siptalk.com.au, snel.com, sobornost.net, sparkedhost, splice.au, ssh-sysadmin, stepbrobd, SupremeD60193, techfutures, telair.com.au, theuscarvalho, TiekoetterNET, tsukudani0412, tuist, twofatmonkeys.com, Tyler-OBrien, uog.edu, viejojavi, wheronet.co.nz, wicnoc, x6c-co, xcdtelecom, XionCol, xqymain, yb-cs, ZellaTech, zeropointnetworks.com, zl4c.at, zulcao | read by way of the registries already, or up to 25 ranges with another place, or ranges nobody announces |
| Geofeeds without public addresses | dn42 (`SessionHu`, `KSKBpage`), `nokia.com/geofeed.csv` | private ranges / no rows |
| openipdata.org, ipapi.is places | `openipdata.org/download`, `ipapi.is/data`, `ipapi-is/ipapi`, Hugging Face `ipapi-is` | CC0 / CC BY-SA 4.0, but of 13,620 v4 Atlas probe blocks right within 50 km: ours 75%, theirs 66% and 36%; where they differ ours is right more often |
| RIPE IPmap | `ftp.ripe.net/ripe/ipmap` | terms of the RIPE NCC, as for its database |
| GeoCN, LemonDB, `metowolf/iplist`, `cn-city-iprules`, `Awkee/china-ip-list`, IP_database, `fa1seut0pia/ip2region-xdb`, ipdatacloud, old ip2region copies | GitHub | queried from closed services, copies of QQWry, GeoCN and GeoLite2, or without a license or origin / commercial |
| Country lists of China, Iran, Vietnam, Korea | `17mon/china_ip_list`, chnroutes, `chnroutes2`, `chnroutes-alike`, `chnroute`, `chn-iplist`, `get_cnip`, `mmdb_china_ip_list`, `geolite2_china_ip_list`, `mayaxcn/china-ip-list`, `ASN-China`, `china-mainland-asn`, `china-operator-ip`, `dnsmasq-china-list`, `iran-ip-ranges`, `iran_ip_ranges`, `iran-ip`, `MPTM-Database`, `vietnam-ip-ranges`, `korea-ip-ranges`, `country-ip-blocks`, `Official-IANA-IP-blocks`, `sun-lite/firewall`, `cidre` | made from the registries, BGP or MaxMind, which are read themselves |
| ISP lists of KRNIC | `krnic.or.kr`, `data.go.kr` 15156098, 15156100, 15156101, 15106830, 15119677, 15128323, 15143094 | allocations without places / statistics / contacts of 2023 / one-time files |
| Sat-geoip | `ipanalytics/Sat-geoip` | 23,777 of its 25,029 ranges are flagged already; of its AS numbers many are of others: NASA JPL is Eze Castle Software, Rocket Lab a credit union, Carnival a condominium. Databases made from it must exclude Anthropic too |
| openwrt-isp-split | `jihebube/openwrt-isp-split` | lists made from it must exclude certain parties too |
| Lookup service of perfSONAR | its public Elasticsearch | no license stated; of 278 v4 blocks 172 are within 50 km already, the places are typed in by hand, some with a wrong sign |
| Geofeeds of South Africa and its neighbours, Venezuela | web-telecoms.co.za, zappiehost.com, smartonline.co.za, fibertime.com, telecloud.co.za, one-carrier.com, fiven.com.ve, lineserve.net, packetvis.com, econotel.co.za, Freedom-Connect, datonet.co.za, technolutions.co.za, iinet.co.za | 109 of 151 rows as ours already, 31 more are announced by nobody; the one of iinet is gone |
| Other databases of places | `whofrom`, `thereabouts`, `ip-geolocation-dbs`, `ip2location-lite-db11`, ProdIPData, `ipinfo/sample-database`, IP Geolocation Accuracy of OCODATA | made from DB-IP, MaxMind and IP2Location / needs a login / samples / 42 rows of statistics |
| Places without addresses | UN/LOCODE (also `triplicatedocs.com`), airport lists, Cloudflare colos, `opencloudmodelhq/regions`, postal code files and alternate names of GeoNames, US gazetteer, GHSL and `theurban.world`, Kontur, town and postal code lists of China, Japan, India, Brazil, Argentina, Taiwan, Australia | GeoNames names the cities already; of 162 blocks that openipdata places by cloud region, 158 are right with us |
| Place codes in router names | `pewpath`, `django-openipmap`, `openss7`, `meraki-integration-tools`, `lookout`, `Route-Hopper`, `goline-looking-glass`, `mtr-ng`, `ultimate-packet-inspector`, NetworkOptimizer, MiGreedy | tables and programs without addresses, need code |
| Speed test servers, NLNOG RING, resolvers | `public-iperf3-servers`, `russian-iperf3-servers`, `iperf3serverlist.net`, `menog-internet-study`, `xykt/Utilities`, `explore-xd/speedtest`, `librespeed.org`, `kiwisdr.com`, `api.ring.nlnog.net`, `dnscrypt.info` | single addresses of volunteers, for tests only: of the 727 v4 nodes of the RING we place 561 within 50 km |
| Subscribers of each town and provider | Anatel, ENACOM, MinTIC Colombia (`datos.gov.co`, `postdata.gov.co`), OSIPTEL, Subtel, ARCOTEL, SUTEL | no addresses; could tell where a small provider works, needs code |
| EdgeOne | `api.edgeone.ai/ips` | ended 2026-07-31, answers 0.0.0.0/0 |
| Zscaler, other clouds | `config.zscaler.com/api/{zscloud,zscalerthree,zscalerbeta}.net/cenr/json` | of 1,946 ranges all but 9, shared with Zenlayer, are named already |
| Articles, papers and overviews of geofeeds and satellites | `getfastah.com`, `ipgeolocation.io`, `ipregistry.co`, `networkdatalabs.com`, `middle.network`, `dope.security`, `made4it.com.br`, NANOG 96, `simon2026first.pdf` | no data of their own; Netskope's ranges are read from Netskope |
| Cloud, CDN and crawler ranges, second-hand | `cloud-ip-ranges`, `ipranges`, `datacenter-ip-ranges`, `cloud-ips`, `ip-fetcher`, `cdn-ip-ranges`, `cdn-ip-database`, `CloudIPAtlas`, `ipsets`, `cloudip-db`, `databricksIPranges`, `IP-Data`, `dcip`, `googlecloud-iprange`, `ip-to-cloudprovider`, `CDN-Cloud-MagiTrickle`, `trusted-ips-whitelist`, `hexydec/ip-ranges`, `anthropic-ip-blocklist`, `openai-ip-blocklist`, `icloud-private-relay-iplist`, `icloud-private-relay-mmdb`, `myip-address.com` | collect the operators' lists that are read themselves |
| Tor exits, second-hand | `Tor-IP-Addresses`, `lists_torexit`, `torfilter`, `tor-exit-nodes`, `torbulkexitlist`, `tor-exit-list`, `torexitnodes_simple`, `ros-tor-exits` | the Tor Project is read itself |
| HFish copies, Pelos747, ddrimus, OneLiteFeather, botvrij | `anonymous99-Rise/honeypot-blocklist`, `PENZA84/honeypot-blocklist`, `yuexuan.cv`, `Pelos747/honeypot-blocklist`, `ddrimus/http-threat-blocklist`, `OneLiteFeatherNET/BlockedIPsList`, `botvrij.eu` | copies of a list that is read / 827 and 325 addresses, 84% of them with a risk of 0.5 already / finders of Minecraft servers / 50 addresses |
| Agent6, summitkris, gazpitchy92, DXC-0, cercatrova21 | GitHub | 23,504 and 25,556 addresses, 2% with a risk of 0.5, without dates or a license / chosen by hand / no license |
| Merged blocklists | `nEcOLiNhOO/ioc-feeds`, `arnsec/cti-feed`, `JuanSocTVT/ThreatFeeds`, `NETMOUNTAINS/Curated-IP-Blocklist`, `ip-blocklist-dewd`, `spydithreatintel`, `NETSHIELD`, `IP_blocklist_mikrotik`, `threat-intelligence-feeds`, `CTI-feeds`, `pfBlockerNG/feeds` | repeat lists that are read or closed / "proprietary sources" / gone / collections of links |
| Lists of AS numbers | `bad-asn-list` (brianhama, bountyyfi), `BurrowGate-ASN-Lists`, `NullifiedCode/ASN-Lists`, `vpn-block-list`, `residential-asn-dataset`, `infrastructure-datasets`, `openasn`, `sg-mobile-asn-ranges`, `quantcdn/asn-info`, `as-ip-blocks` | whole networks chosen by hand / 1,233 of 1,390 rows "not verified" / prices of proxies / made from the same lists / names and prefixes only |
| VPN lists, second-hand | `VPN-List` (fastasfuck-net), `vpn-ip-lists` (coocoobau), `vpn-ip-list` (SyntaxDevTeam), `open-source-vpn-ip-lists-csv` | from lists and servers that are read, or without origin |
| SPF of providers in New Zealand, Australia and Fiji | Two Degrees, Spark, Inspire, Voyager, Optus, Aussie Broadband, Synergy Wholesale, hostedmail.net.au, mailcluster, MessageMedia, Connect, Digicel, Vodafone Fiji | their own networks, named after them already; single addresses elsewhere |
| Xorlent, `mzyui/proxy-list`, `gfpcom/free-proxy-list`, DoH lists of dibdot and jameshas | GitHub | archived 2026-10-25 / collected from other proxy lists / public resolvers, no fitting category |
| AS names of thyme and the CIDR report | `thyme.apnic.net`, `cidr-report.org` | names only, known from the registries and bgp.tools |
| Critical infrastructure and leases of LACNIC | `ftp.lacnic.net/pub` | blocks of exchanges that the dump names already / 13 rows |
| Help pages of Coc Coc and Sogou | their sites | no addresses; both crawlers are known by their reverse names |
| Azion | `azion.com` | the page names no ranges, they need an account |
| Programs without data | `firefart/network_info`, `rir-mcp`, `honeybt`, `LJH-angues556/honeypot-main`, `sxper123/sxp`, `kos-defense-cc-attack`, `anthropic-firewall` | programs, or rules against certain parties |
| eduGAIN | `mds.edugain.org/edugain-v2.xml` | ranges of 413 universities and institutes: 1,126 of 1,208 are education already |
| Carriers of Japan, second-hand | `IP-Address-Ranges-for-Japanese-Mobile-Carrers`, `openpne/mobile_ip_list` | of 2022 and 2021; Docomo and au are read themselves |
| Members of internet exchanges | AMS-IX, INEX, LONAP, SeattleIX, InterLAN, QIX, UIXP, `lg.de-cix.net`, `lg.ix.br`, `bgp.he.net/report/exchanges`, World Bank `PCH_IXP`, `ixp_prefixes`, `ix-prefix-scraper`, `ix-sensor`, `bdix-isp-blocks` | the address ranges of the exchanges are known, the rest are members and sessions |
| Starlink points of presence | `geoip.starlinkisp.net/pops.csv` | where the traffic leaves, not where the users are; the geofeed is read |
| AS numbers to organizations | `InetIntel/Dataset-AS-to-Organization-Mapping`, `IIL-AS2Org-v2`, Zenodo 18340701, `NU-AquaLab/borges` | acceptable use agreement of Georgia Tech / a program |
| Relations and peers of bgpkit, `rpki.cloudflare.com` | `data.bgpkit.com` | made from the tables and certificates that are read already |
| Fullbogons of Team Cymru | `team-cymru.org/Services/Bogons` | space that is not assigned, follows from the registries' statistics |
| Disposable email domains, second-hand | `niagalves/email-domain-blocklist`, gists of bitbybit, DuncanWilder and MarcosBL | 72 of 3,437 are new, among them Windstream, Sohu, Sify and Riseup / no license |
| Lists for blocked networks in Russia, ranges of ISPs | `russia-whitelist`, `russia-mobile-whitelist`, `FrenchOperatorAsnRange`, `isp-ip-list`, `unifi-isp-splitter`, `autorosvpn`, `nchnroutes`, `netify.ai`, `myipscan.net` | what a filter lets through / whole announced space, known from the routes |
| Second-hand threat lists and abuse contacts | `stamparm/blackbook`, `cybercrime-tracker.net`, `ziyadnz/threat-intel-ip-feeds`, `ip-radar-blocklist`, `packettale/dns-blocklist`, `ds-ukassel/cdns`, ELLIO, Abusix, `iptrust.co`, `internetdata.io`, `ip.cc` | domains and hacked websites, or merged from lists that are read / paid |
| Reverse names with places | Hoiho of CAIDA, The Aleph, `ReverseDNSGeolocation`, `rDNS-Crawler`, `jp-tower.com`, `wiki.dead.jp` | terms of CAIDA / a service / programs / descriptions of the names of Japanese providers, need code |
| Codes of telephone exchanges (CLLI) | `taginfo.openstreetmap.org/keys/clli`, `codecenter.commonlanguage.com` | no addresses / customers only |
| Broadband coverage | FCC Form 477, FCC study areas and `broadbandmap.fcc.gov`, `red_is_sus`, `cori.data.fcc`, ISED Canada, CRT Mexico, Arcep, Anatel stations, IBGE | streets, cells and hexagons without IP addresses |
| Geofeeds of Great Plains, Ellijay, Bigleaf, MTA Alaska, Wikstrom, IU13, Emerald, CANIX | their sites, GitHub | 18 of 1,959, 197 of 40,220 and 21 of 250 ranges change / 2 to 12 |
| Geofeed of Fusion | `FusionWebmaster/geofeed-source` | names the state where the city belongs |
| Copy of the geofeed of Amazon Leo, `opengeoip/geofeed-builder` | GitHub | the operators' own files are read |
| Geofeeds of 38 European operators, among them Gcore, Digi Romania, AS6461, Delta, Syn, Hydracom, Blacknight, Softnet, brsk, Freedom, Eweka, Hostup, Konica Minolta, eir, 84grams | their sites | as above: read by way of the registries already, or up to 25 ranges with another place (2027-01-02) |
| Geofeeds of Giganet, Connect Fibre, Orion Telekom, adsl.cat, TerraTransit | their sites | one city / Belgrade for all, also for ranges of others / leased space |
| Mail senders Acumbamail, TOM, 139.com, 21CN, part of Sina's | their SPF records | whole ranges shared with others |
| Mail servers of Rediff, WP, Libero, Interia, Nate, abv.bg, mail.bg, manitu | their SPF records | own networks, which carry their names already |
| Webkernel, Muse, Mysterium, LaunchDarkly US government, MongoDB government | their sites | 3 addresses / no addresses / empty / refused |
| Geofeeds of iDOM, EDIS, AS290 | their sites | 13 ranges with another place / "Frankfurt" for Frankfurt am Main / 3 ranges nobody announces |
| Mail servers of T-Online, blocks for exchanges in Africa | `postmaster.t-online.de`, `afrinic.net/consolidated-policy-manual` | 4 addresses in an example / the manual reserves a block without naming it |
| Full postcodes of Great Britain, the Netherlands and Canada | `download.geonames.org/export/zip/*_full.csv.zip` | one code stands for a few houses, wrong for nearly all addresses of a city; the short codes are read |
| Names of mobile gateways (`epdg.epc.mnc*.pub.3gppnetwork.org`) | 3GPP TS 23.003, DNS | the gateway's address, no ranges; would give 69 networks a mobile code, needs code |
| Geofeeds of DeiC, Imagine, Openfactory Basel, SNT, Sewan, ACE Telecom, dsh-mirror, ncryptd, ZTel, Pacific Internet Thailand | their sites | do not answer (2027-01-02) |
| VNNIC members and `thongkeinternet.vn`, 3CORESec, SoftBank home ranges, TANet threat list, `npanxxsource.com`, ASINT | their sites | refuse programs or do not answer (2027-01-02) |
| Gone | `fardian0142/iran-network-asns`, `Artigo-19`, `carbonblack/active_c2_ioc_public`, `mobile443-filter`, `AVSISP/avsisp.com`, `stephenxxxx/awesome-threat-intelligence`, NTU blocklist, BTK operators, geofeeds of Uninett, EOLO, Wavenet, 31173, dyon-network, ipv.net.pl, netgo, IKBnet | not found or refused (2027-01-02) |

MaxMind GeoLite2 City, DB-IP City Lite, IPinfo Lite, ip2region, GeoNames, iso-codes, Wikidata, Natural Earth,
IANA special registries, RouteViews, GLEIF, ROR, iptoasn, rpki-client VRPs,
NRO and LACNIC dumps, bgp.tools, APNIC aspop, asn-abuse, MCC-MNC lists, operator
geofeeds and 1,202 feeds. `data/LICENSES` links the license or terms of each one
(generated by `builder licenses`); every built file carries the same list in its header.

## Roadmap

**Places from reverse names.** Names of AT&T, Comcast, Verizon, Cox, OCN and Orange hold a town, state or prefecture,
by estimate in over 100 million records. Idea, untested: match codes such as `nycmny` with towns of GeoNames and
check them against known places.

**More company registers.** `registers.json` reads 36 of them. Left out so far, with the number of AS
numbers that would gain a street (2026-12-28):

| register | gain | reason |
| --- | ---: | --- |
| India, internet providers of the DoT | 935 | PDF under a changing address, with names of contact persons, no license stated |
| Israel, companies | 143 | addresses only in Hebrew, the file is refused to programs |
| Finland, PRH | 131 | 1.5 GB of nested JSON |
| US, E-Rate providers of USAC | | where Texas or Colorado agrees, only 18 to 31% are in the town GLEIF names, those two together 82% |
| Indonesia, members of APJII | 1,720 | 87 pages of a website, no license stated: ask first |
| Cyprus, registrar | 109 | streets only in Greek, the known cities in Latin letters |
| Mexico, other sectors of the DENUE | | the server broke off, finance (52) lists branches |
| Brazil, CNPJ of the Receita Federal | 700 | 7 GB in twenty files |
| Chile, legal persons of the SII | 170 | no license stated: ask first; lists former offices too, the town agrees for 103 of 188 |
| Peru, RUC of the SUNAT (copy: `tribio-padron-ruc`) | 153 | no license stated: ask first; towns only as codes |
| Nigeria, licensees of the NCC | 75 | no license stated: ask first |
| Australia, radio licences of the ACMA | 72 | names and addresses only for managing the radio spectrum |
| Japan, corporate numbers of the NTA | at most 609 | free with credit, but names in Japanese and the download needs a session |
| Mauritius, ICT companies; New Zealand, charities | 4 and 3 | too few |
| Kazakhstan, companies by OpenSanctions | | CC BY-NC |
| Taiwan, companies and tax register | | names only in Chinese, the networks have English ones |
| Thailand, DBD | | refuses programs |
| India, companies of the MCA; Kazakhstan, legal persons | | `api.data.gov.in` and `data.egov.kz` need a key |
| Suppliers of public contracts (`data.open-contracting.org`): Ghana, Zambia, Nigeria, Liberia, Tanzania | 9, 8, 4, 3 and 0 | too few; the lists of the Nigerian states, Kenya and South Africa name next to no company |
| Alaska, corporations | 139 | the town agrees for 80% of the known ones, but the page with the terms refuses programs |
| Seattle and Los Angeles, business licences | 186 | free, but where one agrees with Texas or Colorado only 62% are in the known town, of those two together 77%: former head offices |
| US, intermediate providers of the FCC | 97 | the town agrees for 13 of 47 |
| Quebec, register of enterprises | | CC BY-NC-SA |
| Chicago, business licences | | license only "see terms of use" |
| North Cyprus, providers of the BTHK | | with streets, no license stated: ask first |
| Hong Kong, licensed trust companies | | no networks |
| Kenya, licensees of the CA; Paraguay, CONATEL and RUC; Indonesia, Komdigi | | post boxes or towns only |
| South Africa ICASA, PITA and TIO members, Colombia RUES, Ecuador RUC, Hong Kong new companies and OFCA, Chile new companies, Turkey ESB and TELKODER, VNNIC members, Japan registered carriers (`soumu.go.jp`, `kakuyasu-sim`) | | no street in the files |
| Belgium, operators of the BIPT | 61 | personal use only |
| Moldova, ARCOM; Albania, AKEP; Malta, MCA | 60, 54 | PDF, no license stated or all rights reserved |
| Australia, ABN and ASIC; Netherlands, ACM; Ukraine, companies | | no street in the files |
| Italy, AGCOM; Portugal, ANACOM; Iceland; Bulgaria | | refuse programs or are gone |
| Spain, CNMC; Hungary, NMHH; Luxembourg, ILR; North Macedonia, AEK | | search pages, no file |
| Saudi Arabia, Dubai, Iran, Algeria, Tunisia, Dominican Republic, Mexico CRT, Montenegro, Bosnia, Russia RKN, Florida, Ohio, Virginia, New Zealand schools, Australian government and schools | | refuse programs or do not answer (2027-01-02) |
| Colombia, companies (`datos.gov.co`, `c82u-588k`); Korea, KRNIC | | not looked at closely yet |
| Oregon, Connecticut, Pennsylvania, New York | | wrong too often: agents and branches |
