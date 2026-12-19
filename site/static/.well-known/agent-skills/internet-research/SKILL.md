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
| What do they share? | `GET /api/shared?q=github.com,npmjs.com` | `shared` |
| All addresses of a domain | `GET /api/domain/{name}/addresses.txt` | `list`, list `ranges` |
| Registration and DNS now | `GET /api/live/{ip, asn or domain}/{id}` | `live` |
| Counts and rankings | `GET /api/overview` | `describe`, thing `overview:all` |
| Meaning of a field | `GET /glossary.json` | `explain` |

Kinds: `ip`, `network`, `asn`, `company`, `domain`, `country`, `city`, `exchange`, `facility`,
`provider`, `tld`, `service`, `category`.

## How to work

1. Start with `resolve` and read the whole answer before asking more.
2. Follow the links: every object with `kind` and `id` is the next request.
3. Compare suspects with `shared`. A shared mail provider means little, a shared small network, own
   name server or the same address means a lot.
4. Confirm what matters with `live`: the other answers come from a data set that is built weekly.

## Reading the answer

- A missing or null field is unknown. Do not present it as "no".
- Reverse DNS names are set by whoever holds the address and prove nothing.
- Websites on one address may belong to strangers: shared hosting and CDNs hold thousands.
- `services` come from verification records in DNS. An account existed, it may be unused.
- `same_name` is the same word with another ending, often another owner.
- The company of an address is who registered the block. Its customer may be someone else.
- Locations are estimates of a city, never of a person.
- `websites` covers about 5 million popular domains, not all.

## Limits

1,000 requests in 10 seconds, then status 429 for 10 seconds. `live` is limited further and also
answers 429: wait a minute.

Full schema: https://ip.tn3w.dev/openapi.json
