---
name: internet-research
description: Find out who is behind an IP address, network, AS number, company or domain and how they are connected - hosting, DNS, mail, registrations, routing, peering, websites on the same server, all addresses named after a domain. Use for security investigations, infrastructure research and questions about who runs something on the internet.
---

# Internet research

Use the free API at https://ip.tn3w.dev. It needs no key. With MCP, use https://ip.tn3w.dev/mcp: its
tools have the names in the last column. It also has the prompts `investigate`, `triage_log`,
`audit_domain` and `find_impersonators`.

Please send a `User-Agent` with a contact link of whoever runs you, such as
`my-app/1.0 (+https://example.com/contact)`, also when you read the web pages.

| Question | Request | Tool |
| --- | --- | --- |
| What is this? | `GET /api/search?q={anything}`, the first of `items` is the best guess | `describe` |
| Everything about it | `GET /api/{kind}/{id}` | `describe` |
| An address block | `GET /api/network/{address}/{length}` | `describe` |
| More of a list | `GET /api/{kind}/{id}/{list}?page=1` | `list` |
| A whole list | `GET /api/{kind}/{id}/{list}?format=txt` or `csv` | |
| Name to id | `GET /api/search?q={start of a name}&kind=company,asn`, `kind` is optional | `search` |
| Up to 50 things at once | `GET /api/batch?q=1.1.1.1,AS3320,github.com` | `batch` |
| Up to 1,000 things at once | `POST /api/batch`, one per line in the body | `batch`, at most 100 |
| What do they share? | `GET /api/shared?q=github.com,npmjs.com` | `shared` |
| Which websites use this? | `GET /api/websites?service=stripe&ending=de` | `find_websites` |
| Which networks are like this? | `GET /api/networks?category=hosting&country=DE` | `find_networks` |
| Which companies are in this trade? | `GET /api/companies?category=banking&country=DE` | `find_companies` |
| Who is in this log? | `POST /api/summary`, the text in the body | `summarize` |
| How does data get there? | `GET /api/path?q=AS3320,github.com` | `path` |
| All addresses named after a domain | `GET /api/domain/{name}/ranges?format=txt` | `list`, list `ranges` |
| Who registered a domain? | `GET /api/domain/{name}/registration` | `registration` |
| Which names imitate a domain? | `GET /api/domain/{name}/similar` | `similar_domains` |
| Are its DNS and mail set up well? | `GET /api/domain/{name}/check` | `check_domain` |
| A picture for a README or website | `GET /badge/{kind}/{id}.svg`, options in https://ip.tn3w.dev/badges.md | |
| Address or country of the visitors of a website | Ready JavaScript in https://ip.tn3w.dev/snippets.md | |
| Is an email domain disposable? | `GET /api/email/{domain}` | `check_email` |
| Up to 1,000 email domains | `POST /api/email`, one per line in the body | |
| DNS records of any host name | `GET /api/dns/{host}` | `dns_records` |
| Do security filters block it? | `GET /api/domain/{name}/detection` | `where_to_report` |
| Do blocklists list an IPv4 address? | `GET /api/ip/{address}/detection` | `blocklists` |
| Where to report phishing? | `GET /api/report?q={URL, domain or address}` | `where_to_report` |
| Counts and rankings | `GET /api/overview` | `describe`, thing `overview:all` |
| Dates of the sources, accuracy | `GET /api/sources` | |
| Meaning of a field | `GET /glossary.json` | `explain` |

Kinds: `ip`, `network`, `asn`, `company`, `domain`, `country`, `city`, `provider`, `tld`, `service`, `category`.

Filters of `websites`: `category`, `service`, `dns`, `mail`, `sender`, `issuer`, `network`, `ending` and
`not`. Of `networks` and `companies`: `category`, `country` and `not`. Separate several values with commas.

The first page of a list is 0. `next` is the path of the next one or null. `?format=csv`
answers batches, search, lists, `shared`, `websites`, `networks`, `companies` and `similar` as a table,
`?format=txt` as one id or range per line, always the whole list. `csv` stops after 50,000 entries, then the
header `Link` names the next page. `batch` and `shared` do not guess names: write them as `kind:id`.

## How to work

1. Start with `search` and read the whole answer before asking more. A name can mean several things:
   look at all entries.
2. Follow the links: every object with `kind` and `id` is the next request.
3. Compare suspects with `shared` and read `strength`: `strong` connections are used by at most 100 websites
   or addresses and mean a lot, `weak` ones such as a large mail provider or a country mean little. `used_by`
   has the number.
4. Addresses and threats are built several times a day, websites twice a week. Only domains outside of it
   (`is_asked_now`), their registration, names of IPv6 addresses our scan has not found, `check`, `dns`, `email`,
   `detection` and `report` are asked right now.
5. `?fields=facts.name,lists.websites` picks parts of any JSON answer, `?lists=false` leaves out all lists,
   `?limit=10` shows fewer entries of each and `?nulls=false` leaves out what is unknown.

## Reading the answer

- `summary` says in a sentence or two who and what an address, network, company or domain is. Check the
  facts below it before you rely on it.
- `contents` of a network (IPv4, /20 and smaller) counts what every single address of it is.
- `is_new` in a registration means the last 30 days. Phishing often uses new domains, but most new ones are
  harmless.
- A null field is unknown. Do not present it as "no".
- Reverse DNS names are set by whoever holds the address and prove nothing. So do not allow or block the
  `ranges` of a domain as its own: some belong to others.
- Websites on one address may belong to strangers: shared hosting and CDNs hold thousands.
- `services` come from verification records in DNS. An account existed, it may be unused.
- `same_name` is the same word with another ending, often another owner.
- The company of an address is who registered the block. Its customer may be someone else.
- Locations are estimates of a city, never of a person.
- `websites` covers about 5 million popular domains, not all.
- `detection` counts security filters that block a name. 0 does not mean safe: new phishing is often not
  listed yet.
- `detection` of an address is the opinion of three blocklists of others, not part of `risk`.
- `similar` is a hint and no proof of phishing. `is_same_operator` probably belongs to the owner. Look at
  the others with `detection` and `registration` before you call one harmful.
- `path` is an estimate from the business relations of networks, not a measured route.
- `is_disposable` of an email domain is sure with the evidence `mail_server` and only a hint with
  `collected_list`. `forwarding` is not disposable: such an address reaches a real person. Send only the
  part after the @.
- `check` looks only at DNS, not at the website, its certificate or the mail servers themselves.
- `POST /api/summary` takes text up to 1 MB and looks at the first 5,000 different addresses. `left_out` counts the rest.
  It stores nothing. Split larger logs.
- In `report`, prefer `url` to `email`. `is_standard_address` marks a mailbox that may not exist. Never
  open the reported website.

## Limits

1,000 requests in 10 seconds, then status 429 for 10 seconds. Questions to DNS and registries are limited
to 1,000 an hour for each visitor, and then also answer 429. Domains asked before do not count.
Errors are JSON with a code in `error`. A parameter, field or value of a filter that does not exist is
refused with 400, the message names it.

If requests fail, https://status.tn3w.dev/api/status says whether the service is down.

Full schema: https://ip.tn3w.dev/openapi.json
