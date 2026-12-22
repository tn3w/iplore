---
name: internet-research
description: Find out who is behind an IP address, network, AS number, company or domain and how they are connected - hosting, DNS, mail, registrations, routing, peering, websites on the same server, all addresses named after a domain. Use for security investigations, infrastructure research and questions about who runs something on the internet.
---

# Internet research

Use the free API at https://ip.tn3w.dev. It needs no key. With MCP, use https://ip.tn3w.dev/mcp: its
tools have the names in the last column.

| Question | Request | Tool |
| --- | --- | --- |
| What is this? | `GET /api/resolve?q={anything}` gives `kind` and `id` | `describe` |
| Everything about it | `GET /api/{kind}/{id}` | `describe` |
| An address block | `GET /api/network/{address}/{length}` | `describe` |
| More of a list | `GET /api/{kind}/{id}/{list}?page=1` | `list` |
| Name to id | `GET /api/search?q={start of a name}` | `search` |
| Up to 50 things at once | `GET /api/batch?q=1.1.1.1,AS3320,github.com` | `batch` |
| Up to 500 things at once | `POST /api/batch`, one per line in the body | `batch` |
| What do they share? | `GET /api/shared?q=github.com,npmjs.com` | `shared` |
| All addresses of a domain | `GET /api/domain/{name}/addresses.txt` | `list`, list `ranges` |
| Who registered a domain? | `GET /api/domain/{name}/registration` | `registration` |
| Do security filters block it? | `GET /api/domain/{name}/detection` | `where_to_report` |
| Do blocklists list an IPv4 address? | `GET /api/ip/{address}/detection` | |
| Where to report phishing? | `GET /api/report?q={URL, domain or address}` | `where_to_report` |
| Counts and rankings | `GET /api/overview` | `describe`, thing `overview:all` |
| Dates of the sources, accuracy | `GET /api/sources` | |
| Meaning of a field | `GET /glossary.json` | `explain` |

Kinds: `ip`, `network`, `asn`, `company`, `domain`, `country`, `city`, `exchange`, `facility`,
`provider`, `tld`, `service`, `category`.

## How to work

1. Start with `resolve` and read the whole answer before asking more. A name can mean several things:
   look at all `matches`.
2. Follow the links: every object with `kind` and `id` is the next request.
3. Compare suspects with `shared`. A shared mail provider means little, a shared small network, own
   name server or the same address means a lot.
4. Addresses and threats are built daily, websites weekly. Only domains outside of it
   (`is_asked_now`), their registration, names of IPv6 addresses our scan has not found and `report` are asked right now.
5. `?fields=facts.name,lists.websites` picks parts of any JSON answer.

## Reading the answer

- A missing or null field is unknown. Do not present it as "no".
- Reverse DNS names are set by whoever holds the address and prove nothing.
- Websites on one address may belong to strangers: shared hosting and CDNs hold thousands.
- `services` come from verification records in DNS. An account existed, it may be unused.
- `same_name` is the same word with another ending, often another owner.
- The company of an address is who registered the block. Its customer may be someone else.
- Locations are estimates of a city, never of a person.
- `websites` covers about 5 million popular domains, not all.
- `detection` counts security filters that block a name. 0 does not mean safe: new phishing is often not
  listed yet.
- `detection` of an address is the opinion of three blocklists of others, not part of `risk`.
- In `report`, prefer `url` to `email`. `is_standard_address` marks a mailbox that may not exist. Never
  open the reported website.

## Limits

1,000 requests in 10 seconds, then status 429 for 10 seconds. Questions to DNS and
registries are limited further, to about 50 new domains an hour, and then also answer 429.
Domains asked before do not count. Errors are JSON with a code in `error`.

If requests fail, https://status.tn3w.dev/api/status says whether the service is down.

Full schema: https://ip.tn3w.dev/openapi.json
