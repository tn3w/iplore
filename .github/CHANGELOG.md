# Changes

Versions of the Python, JavaScript, Rust and Go packages. The databases are rebuilt several times a
day and named by date.

## Next version

- Databases: places from LACNIC's geofeed service, which covers Latin America and the Caribbean, and from the
  geofeeds of 12 more operators, among them TEC in Mexico
- Databases: the mail filters of SMX and MailGuard are named
- Databases: cities for three of four IPv4 addresses in mainland China, before for one of seven
- Databases: the networks of Yahsat, Anuvu, Iridium Communications and Panasonic Avionics are satellites
- Databases: names of operators such as "PJSC" or "FZCO" are whole again
- Databases: streets of about 140 more networks in Canada, from the lists of its telecom authority CRTC
- Databases: 2,200 more peerings, seen at an exchange in Santiago de Chile
- Databases: all ranges Docomo gives to phones are mobile, also those it does not announce
- Databases: the exchanges of AMS-IX in Chicago and San Francisco are in the US, not in the Netherlands
- Databases: places from the geofeeds of Logic (Cayman Islands) and Greenlight Networks
- Databases: streets of about 350 more networks in Slovakia, Australia, Greece, Serbia and Croatia
- Databases: the addresses of exchanges in North America and Asia are exchanges, not businesses or homes
- Databases: all regions of Datadog, the government and China ranges of Microsoft 365 and 13 more mail
  senders are named

## 0.10.0 (2027-01-02)

- API: lists answer every entry with any `limit`, a limit that is no multiple of 50 left some out
- API 4.1.0: `nulls=false` leaves out unknown values, `limit` up to 50 shortens the lists of a page
- API: the specification and llms.txt promise to announce breaking changes 90 days before, as the terms do
- The Postman collection has API 4.3.2
- API: `nearby_websites` counts only the websites it lists, not those of the address itself
- API: paths that do not exist are answered with JSON, browsers still get a page
- `.mmdb` files are for generic readers such as `maxminddb`: the `geoip2` packages of MaxMind refuse them,
  the documentation said otherwise
- API: `/api/downloads` has checksums of `abuse.json` and `crawlers.json`, and always their current size
- API: `/api/domain/{name}/similar` takes a quarter of the time, pages and long lists about a third less
- API: things in a batch have every field of their kind, unknown values are null as on their own page
- API 4.2.0: every record of `/api/dns/{host}` has the `name` it belongs to, as an alias also brings those of its target
- API 4.2.0: `openapi.json` describes the facts of every kind of thing in a batch
- API: broken JSON is refused with 400 and no longer read as text, also an empty `fields`
- API: a JSON list for `/api/batch` gets one answer for every entry in the same order, also for empty ones
- API: after something recognized `/api/search` lists only what starts the same: no Rio de Janeiro for `DE`
- Databases: without cities that GeoNames marks as duplicates
- API 4.3.0: `lists=false` also for addresses and blocks: 8.0.0.0/8 then has 1 KB instead of 65
- API: records of `/api/dns/{host}` are kept for 5 minutes at most and never longer than their `ttl`, not for hours
- API: `lists.ranges` of a domain without any is an empty list instead of null, `count` of a company or network can be null
- API: websites have the same name everywhere, GitHub also in `/api/search` and as one of the `things` of `/api/shared`
- A daily check compares about 700 answers of the API with `openapi.json`, others every day
- API: names that cannot exist, such as `foo..bar`, are `invalid_domain` (400) everywhere and no longer `no_answer`
- API: `total` of `/api/search` is described as the number of entries shown, at most 12
- MCP: `batch` answers `{"total": …, "items": […]}` like the API, its list was inside of a second `items`
- Domains: an address in a network of the owner comes first and counts as the host, github.com is GitHub's
  everywhere and no longer Microsoft's. Websites hosted by others, such as stackoverflow.com, stay as they were
- API 4.3.2: the specification says that `networks` of a domain are about its owner and not its host
- Packages: `batch` sends a list, so every thing has one answer in its place, also one with a comma
- Python, JavaScript and Rust: `user_agent`, `userAgent` and `with_user_agent` name your program and a contact
- Rust: `lookup_json` has `special`, `address_risk` and `network_risk`, as `lookup` does
- `.mmdb` files: `::1` is `loopback` and no longer `this_network`. 0.0.0.1 has the same place in the file and
  is `loopback` there too
- Databases, lists and API: no more Netherlands Antilles (AN) and Serbia and Montenegro (CS), which no longer exist
- Databases, lists and API: texts of geofeeds, clouds and company registers have no broken letters such as `JosÃ©`
  and no blanks as regions, as two ranges of RAKsmart did
- Databases: an unreadable list of users stops the build. On 2027-01-02 one lacked all `users`, so about 10,000
  networks had another category or none
- Databases, lists and API: crawlers inside of clouds, such as Bingbot, have the `user_type` `search_engine_spider`
  and are no longer in `hosting.netset`
- `iplore-country` has the country of every address as `iplore-full` does, not the most common one of its /24.
  It grows from 0.5 to 0.7 MB, as `.mmdb` from 5.5 to 8.7 MB
- API: `lists=false` also leaves out `websites` of the `routes` of addresses and blocks

## 0.9.0 (2027-01-01)

- API 4.0.0: unknown values are always null, a field is never missing. Only links have the facts of their
  list, and things in a batch those of their kind
- API 4.0.0: `/api/batch`, `/api/downloads` and `POST /api/email` answer `{"total": …, "items": […]}` like other lists.
  **These calls of the packages up to 0.8.0 fail with it, update to 0.9.0**
- API 4.0.0 and databases: `confidence` of a place is only about its point and null without one.
  `country_confidence` is new and says how sure the country is
- API and packages: `limit` sets how many entries a page of a list has, up to 1,000. `entries` in Rust and
  `Entries` in Go take it as the last argument, 0 means 50
- Packages: the types say which values can be null, and no longer that they can be missing
- API: `openapi.json` allows fields that it does not name, as new ones can come at any time
- API: the documentation warns that `ranges` of a domain are only named after it, which anybody can do
- Databases: about 80 services that run in a cloud and publish their addresses, such as UptimeRobot, Okta,
  Sentry and DuckDuckBot, are the `provider` of them and no longer the cloud. `cloud_region` stays
- API and website: providers new in the last days, such as Wangsu and MJ12bot, have a purpose, website and company

## 0.8.0 (2027-01-01)

- API 3.0.0: what does not exist is refused with 400 and named: parameters (`unknown_parameter`),
  fields (`unknown_field`, with a hint such as `facts.name`), and categories, services, countries and endings in
  filters (`unknown_value`). The header `X-Unknown-Parameters` is gone
- API 3.0.0: `/api/search` answers `{"total": …, "items": […]}` like other lists. **`search` of the
  packages up to 0.7.0 fails with it, update to 0.8.0**
- API 3.0.0: links have no `note` any more, its facts have names: `rank`, `cone`, `rpki`, `purpose`, `handle`, `region`,
  `distance_km`, `date`, `from`, `to`, `country_share_percent`, `is_exit` and `bytes_per_second`, also in CSV and the packages
- API 3.0.0: ids of providers are written like those of companies, `cloudflare-dns`. Names such as
  `Cloudflare DNS` and any case still work. `providers` of a summary have `kind`, `id` and `name`
- API 3.0.0: a page after the last is refused with `unknown_page`, `unknown_list` names the lists there are
- API 3.0.0: `addresses` of an IPv6 block is null instead of 0, and `summary.unit` says what its numbers count
- API: `lists=false` leaves out the lists of a page, which makes that of AS13335 1 KB instead of 50
- API: the 429 of the request limit is JSON with `too_many_requests`, and scripts on websites can read it
- API: [the documentation](https://ip.tn3w.dev/docs) starts with links and clients, and groups its requests by topic
- API: `openapi.json` has all values of the filters and says which of two paths to use and what a
  new version means
- Databases: `confidence` of a place is measured anew, each block of an operator counts once. Higher values are
  now more often right, while 36 and 85 used to be right about as often
- API: what Wikidata knows of the maker of a service or provider is in `company_facts`, so SAP
  SuccessFactors no longer seems to be from 1972. The category `no_mail` is now `no_mail_server`,
  as mail can still go to the address of the website
- API: a search for `Allianz SE` finds Allianz, and companies on a stock exchange such as Samsung
  Electronics come first. `is_same_operator` finds far more domains, such as microsoft.co.uk,
  and knows families such as github.dev, githubapp.com, amazon.jobs and discordapp.com from a list
- API: a report about a Brazilian network links to the registry, which hides the address of the operator
- Databases: about 4,500 more networks have a category, that of the other networks of their company
- Databases: mobile customers of T-Mobile Austria and tele.ring are `cellular`
- Databases: servers of Surfshark and hide.me in one block with ProtonVPN no longer have its name
- Databases: about 500 more servers of ProtonVPN are known one by one
- Website: Tencent sits in Shenzhen and no longer in the Cayman Islands, and closed companies such
  as Jet.com are no subsidiaries
- Go: `Download` fails with `no_checksums` where no list of checksums can tell a damaged file
- API and website: a provider such as ProtonVPN has what it offers, its website, its company and what
  Wikidata knows of it. A company lists its services and providers in `products`. All 582 providers have a purpose
- API and website: VPNs, proxies, Tor exits and relays are counted again for networks and providers
- Website: the company of a service such as Anthropic links to its page, and a network in the graph has its
  AS number where its name is there already
- Databases: about 50 networks such as AS132203 have the name of the company, Tencent, and no longer its postal
  address
- Databases: a network whose owner has a mailbox at Tuta no longer has tuta.com as its website
- API and databases: `abuse.service` is gone, only `abuse.anonymizer` is left, also in the `.ipl` and
  `.mmdb` files and as column of `anonymizers.csv.gz`. **Packages up to 0.6.1 no longer recognize
  Tor and VPNs, update to 0.7.0**
- `iplore-server` and Caddy module 0.2.3: use the Go client 0.7.0 and read the new name
  `abuse.anonymizer` in the files. **Older versions no longer block Tor and VPNs with new files**
- API: a search for `SAP` or `BP` finds the company before cities with that airport code, an ISIN
  is no ticker, and ended listings in Hong Kong are gone together with their exchange
- Databases: Windscribe is in Canada and no longer in Antarctica, as it told its registry, and it
  and networks of Proton and NordVPN count as hosting instead of homes
- Databases: the office networks of 15 companies such as Intel, IBM, Ford and Lloyds are `business`
  and no longer homes
- API: about 90 companies that closed or were sold are no longer subsidiaries, Serbia and Cuba have
  the right neighbours, Anguilla and the Comoros the right area.
- Data: the delivery networks Wangsu and CDNetworks and the hoster Naver Cloud have names,
  crawlers such as LinkupBot, Siteimprove and MJ12bot are recognized, addresses BitTorrent users
  report have a low risk. The honeypots of James Brine are a new source of attackers. 50 networks have
  the right category, among them Netskope and Cato Networks, which are no homes.

## 0.7.0 (2026-12-31)

- Packages: a lookup of an address without a reverse name no longer fails in Rust, Python and the
  command line, `ptr` can be null
- Go: a file is checked against its SHA-256 and repaired when damaged, web pages and broken
  downloads never replace it, the database takes half the memory, fits 32-bit systems and has
  `About`, `LookupAddr` and `ErrFormat`. Lookups take `fields`, a search takes kinds, and the
  client `UserAgent`. **`AgeDays`, `ExpiresInDays`, `IsNew`, `IsSigned` and three numbers of Tor
  relays are now pointers, nil where nothing is known, and counts are `int64`.**
- Databases: a subsidiary no longer has the facts of its parent, such as Allianz Technology those
  of Allianz. Its `matched_by` is `group`
- Packages: a lookup accepts spaces around an address like the API, and the types know `message`,
  `exists` and `anycast`. Python takes objects of `ipaddress` and has `iplore.__version__`
- Command line: `--version` and `--help`, and `iplore FILE --about | head` no longer panics
- Databases: mobile networks of Telekom, Vodafone and O2 are `cellular`, banks are no longer
  `content`, 960 more VPN servers of five brands, SlickVPN is no longer Ghost Path, and a company
  name alone makes no VPN of space that nobody announces
- Databases: places with a radius of 1,000 km name no city, anycast addresses such as 1.1.1.1 have a
  `confidence` of 10
- Databases: 107,000 more VPN addresses have a brand, the one all their neighbours share. 1,200 more
  networks have a category, networks of hobbyists count as hosting and no longer as homes, and two
  lists no longer make home connections of providers such as Init7 hosting
- `relations.csv.gz`: far more peers, also from exchanges in Amsterdam, London,
  Singapore, São Paulo, Johannesburg, Sydney and Ashburn
- Databases: builds remember for a week the addresses that names of VPN servers stood for, so
  Surfshark, hide.me and CyberGhost are recognized more often. 21,000 VPN addresses have their
  brand instead of their hosting provider, and scanners such as Shodan, IPinfo and Shadowserver
  and inner Tor relays are no longer reported as VPNs or proxies
- Lists: `anonymizers.csv.gz` and all netsets of services hold only announced space. The
  blocklist holds all of Spamhaus DROP, 13 million addresses more, and says that it holds VPNs and
  proxies only from a risk of 0.40 on
- API: companies have the facts of Wikidata again, without sold subsidiaries and ended tickers,
  the search finds companies by name, cities by their local names and whole words first,
  names in other languages only by their beginning. Insurers and shops are no banks,
  networks have `announced_addresses`, and mail providers have their real names,
  also by who runs their mail server
- API: the subsidiaries of a company are complete, with GitHub at Microsoft, and leave out products,
  the company itself and more that were sold, such as Asda, McAfee and AppNexus
- Databases: `mobile_code` is one in operation and the main one of its company, such as 310-410 for
  AT&T, also for the mobile networks of Iran and China, and no longer comes from everyday words
  such as Liberty, Wave or Gujarat. 215 networks no longer count as homes because of them
- API: similar domains know more of the same owner, such as `youtube.de`, `dhl.de`, `github.org` and
  `deutsche-bank.es`
- API: a service such as Anthropic has its company, website, a description and what Wikidata knows of
  the company, and links to the companies behind it that hold networks
- API: addresses and networks have `kind` and `id` like everything else, the blocklists of a
  private address are an empty list instead of 404, and the header `X-Unknown-Parameters` names
  parameters that do not exist
- API 2.6.0: empty lists are 200 with no entries and unknown ones 404 `unknown_list`, live
  lookups that get no answer are 503 with a JSON body, failed entries of a batch have `error` as
  code and `message` as text, `fields` works on lists, CSV columns stay the same when empty, and
  `.uk` registrations are read again. An email check tells whether the domain `exists`
- `company-addresses.csv`: the British, Swedish and Lithuanian registers are read again
- Databases: the hagezi threat list is read from its new home, and a bot check no longer
  empties a geofeed
- Databases: VPN Gate, WebPageTest, Sentione, FreakHosting and Cryptostorm are read again
- Disposable email: free subdomain zones such as `mooo.com` are no longer listed, Spamgourmet
  names all count as forwarding, and a provider with a throwaway mail server is disposable
- API: an email check asks DNS for four record types instead of ten, so it fails less often and
  costs less of the rate limit, which is now documented
- Disposable email: official endings such as `go.id` are no longer listed, nor are aliases,
  names below mail providers, names the careful list removed or popular domains on it. The strict
  list is about a tenth smaller with far fewer real domains, more throwaway servers are known,
  and lists are built twice a day
- Lists: an ISP no longer counts as hosting over a few leased blocks, the scanner list drops
  widened DigitalOcean space, Gmail servers are no proxies, CloudFront and Microsoft 365 keep
  their names, `clouds.csv` is much smaller, `crawlers.csv` names more crawlers, country lists
  hold only known space, and netset headers name their sources
- Email: clients take `can_receive_mail`, `spf` and `dmarc` as null when DNS did not answer and
  name what is missing in `unanswered`. **In Rust and Go their types are now optional.**
  Profiles and batch know disposable subdomains, and broken names are answered with 400
- Networks of five national registries no longer name the registry as abuse contact, British
  companies are read again, a part of the reverse DNS names is no longer published as all of
  them, and the file list and README are up to date
- Website and API: new data shows within an hour or so, no longer only every six hours
- Website: the grain of badges and cards no longer shows a dot pattern or vanishes when zoomed
- Databases: a sharp range of MaxMind names the city inside a wider geofeed row
- A VPN or residential proxy that is known by the name of its network has the name of the
  brand as `provider`, such as ProtonVPN and no longer Proton AG
- Website and API: lists of networks and companies are ten times as fast and no longer slow
  single answers. Answers no longer wait long for a reverse name. A failed DNS question is
  named as such, mail checks then still say what the lists know, and `can_receive_mail`, `spf`
  and `dmarc` are null. Websites nearby leave out those of the address itself
- Databases: an address in front of many websites is no proxy or VPN because a list says so
  and stays out of the blocklist, a feed that fails keeps its copy for up to 7 days, Google
  Public DNS no longer names IPv6 web servers, and a few large networks changed category
- `abuse.service` is now called `abuse.anonymizer`, in the API and in all packages, because services of websites
  are something else. **Code that blocks by it needs the new name, or it no longer finds Tor and VPNs.**
- Go: numbers that can truly be zero, such as `Risk`, `Lat`, `Lon` and `Users`, are pointers, and nil where
  nothing is known. Before, an unknown risk looked like no risk. Code that reads them needs a check for nil
- Rust: `Special::networks` lists all reserved networks
- Python, JavaScript, Go: `Detection`, `Listings` and `Registration` have `kind` and `id`, as the API answers
  now. They replace `host` of `Detection` and `address` of `Listings`

## 0.6.1 (2026-12-26)

- Rust: crafted offsets in a reverse DNS file no longer overflow
- JavaScript: a base URL with very many slashes at its end is handled quickly
- `iplore-server` 0.2.2: repeated query parameters can no longer forge lines in the log
- Caddy module 0.2.2: updated go-jose, `golang.org/x/net` and `golang.org/x/crypto`, whose old versions had
  known vulnerabilities (GO-2026-5932, GO-2026-6810 to 6813, GO-2026-6860, GO-2026-6866, GO-2026-7051,
  GO-2026-7052)

## 0.6.0 (2026-12-24)

- Check whether email domains are disposable

## 0.5.0 (2026-12-24)

- Find companies, look up your own address and read whole lists of any length

## 0.4.1 (2026-12-24)

- Downloads come from GitHub if the server fails, and a file that was cut short is never kept
- Every outage is retried

## 0.4.0 (2026-12-24)

- Reserved addresses are named offline, with their risk
- Lookups are two to five times faster

## 0.3.1 (2026-12-24)

- Empty values are refused as invalid everywhere

## 0.3.0 (2026-12-23)

- Whole lists as text, large batches are split
- Misspelled filters are named in the error

## 0.2.0 (2026-12-23)

- List and fetch the downloads, walk through whole lists

## 0.1.0 (2026-12-23)

- First release of the packages: offline lookups and the online API
