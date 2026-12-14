---
name: ip-lookup
description: Look up the location, network, operator, abuse contact, VPN, proxy, Tor and risk of a public IP address, or its reverse DNS names. Use when a task involves an IP address from a log, a login, an email header or a firewall.
---

# IP lookup

Use the free API at https://ip.tn3w.dev. It needs no key. With MCP, use the tools `lookup_ip` and
`reverse_dns` of https://ip.tn3w.dev/mcp instead.

| Question | Request |
| --- | --- |
| Everything about an address | `GET /lookup/{address}`, JSON |
| Only its country | `GET /country/{address}`, for example `AU` |
| Only its reverse DNS names | `GET /ptr/{address}`, one per line |
| The address you are calling from | `GET /ip` |
| Only its IPv4 or IPv6 address | `GET https://ipv4.tn3w.dev` or `GET https://ipv6.tn3w.dev` |

## Reading the answer

- A field that is null is unknown. Do not present it as "no".
- `place` is an estimate. Mention `accuracy` (kilometers) and never claim a street or a person.
- `abuse.risk` and `network.risk` go from 0 to 1. The first is about the address, the second about
  its whole network.
- `abuse.service` names an anonymizer: `tor_exit_node`, `private_relay`, `anonymous_vpn`,
  `residential_proxy` or `public_proxy`. Using one is not an attack.
- `network.operator.abuse_email` is where to report abuse.
- Private addresses such as 10.0.0.1 have no answer.

## Limits

1,000 requests in 10 seconds, then status 429 for 10 seconds. For lists of thousands of addresses
download a database from https://ip.tn3w.dev/downloads/ and use it offline.

Full schema: https://ip.tn3w.dev/openapi.json
