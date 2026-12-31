---
name: ip-lookup
description: Look up the location, network, operator, abuse contact, VPN, proxy, Tor and risk of a public IP address, or its reverse DNS names. Use when a task involves an IP address from a log, a login, an email header or a firewall.
---

# IP lookup

Use the free API at https://ip.tn3w.dev. It needs no key. With MCP, use the tools `lookup_ip` and
`reverse_dns` of https://ip.tn3w.dev/mcp instead.

Please send a `User-Agent` with a contact link of whoever runs you, such as
`my-app/1.0 (+https://example.com/contact)`, also when you read the web pages.

| Question | Request |
| --- | --- |
| Everything about an address | `GET /lookup/{address}`, JSON |
| Only its country | `GET /country/{address}`, for example `AU` |
| Only its reverse DNS names | `GET /ptr/{address}`, one per line |
| Everything about the address you are calling from | `GET /lookup` |
| Only the address you are calling from | `GET /ip` |

## Reading the answer

- A field that is null is unknown. Do not present it as "no".
- `place` is an estimate. Mention `accuracy` (kilometers) and never claim a street or a person.
  Below 50 percent `confidence`, or above 100 km, name only the country. With `anycast` in `abuse.flags`
  the address is served from many places and the country is only where it is registered.
- `address_risk` and `network_risk` go from 0 to 1. The first is about the address, the second about
  its whole network.
- `abuse.anonymizer` is one of `tor_exit_node`, `private_relay`, `anonymous_vpn`,
  `residential_proxy` or `public_proxy`. Using one is not an attack.
- `network.operator.abuse_email` is where to report abuse.
- `special` is set for private and other reserved addresses such as 10.0.0.1. Nothing else is known
  about them, `/country` and `/ptr` are empty then.
- `ptr` can have dozens of names. They are all real PTR records and prove nothing.
- `?fields=network.asn,place.country.code` picks parts of the answer.
- Errors are JSON with a code in `error`, only the 429 of a block above 1,000 requests is plain text.
- Networks like 8.8.8.0/24 lead to `/api/network/8.8.8.0/24`.

## Limits

900 requests in 10 seconds, then status 429 until `Retry-After` has passed. For lists of thousands of addresses
download a database from https://ip.tn3w.dev/downloads/ and use it offline.
All reverse DNS names of IPv4 are one file, https://ip.tn3w.dev/downloads/rdns-v4.tsv.xz
(about 1.6 GB), those of IPv6 found so far https://ip.tn3w.dev/downloads/rdns-v6.tsv.xz. Do not fetch `/downloads/rdns/v4/` file by file.

If requests fail, https://status.tn3w.dev/api/status says whether the service is down.

Full schema: https://ip.tn3w.dev/openapi.json
