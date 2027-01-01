# Badges

Facts about an address, network, website or company as an SVG picture, for a README or any website.
Build one at [ip.tn3w.dev/badges](https://ip.tn3w.dev/badges).

```markdown
[![AS24940](https://ip.tn3w.dev/badge/asn/24940.svg)](https://ip.tn3w.dev/asn/24940)
```

`https://ip.tn3w.dev/badge/{kind}/{id}.svg`, `https://ip.tn3w.dev/badge/me.svg` shows everybody their own address.

| Option | Values | Default |
| --- | --- | --- |
| `size` | `badge`, `card`, `banner` | `badge` |
| `style` | `node`, `grain`, `split`, `solid`, `line` | `node`, for cards and banners `grain` |
| `theme` | `auto` (follows the reader), `light`, `dark` | `auto` |
| `show` | Fields in your order, up to 4, in a card 6 | The first ones below |
| `label` | Your text instead of the name, up to 40 letters | |
| `color` | Six hex digits without # | Colour of the kind |
| `corner` | `0`, `4`, `8`, `12` | `4`, for cards and banners `8` |
| `height` | Badges: `20`, `24`, `28` | `20` |
| `width` | Cards: `320`, `420`, `520`. Banners: `800`, `1000`, `1200` | `420`, `1200` |
| `grain` | `yes`, only for `solid` and `split` | `no` |
| `dot` | `yes`, `no` | `yes` |

| Kind | Fields |
| --- | --- |
| `ip` | `company`, `asn`, `name`, `provider`, `websites`, `block`, `country` |
| `network` | `company`, `addresses`, `asn`, `country`, `websites` |
| `asn` | `name`, `websites`, `addresses`, `country`, `customers`, `upstreams`, `peers`, `prefixes`, `registered` |
| `company` | `networks`, `websites`, `addresses`, `founded`, `country`, `employees` |
| `domain` | `rank`, `network`, `dns`, `mail`, `services`, `linked` |
| `country` | `networks`, `websites`, `addresses`, `users` |
| `provider` | `countries`, `cities`, `addresses`, `networks`, `purpose`, `company` |
| `service` | `websites`, `purpose`, `company` |

Pictures are kept for a day by browsers and a week by the cache. They leave out risk, VPN and Tor, which change
faster. Only `show=provider` names the VPN of an address, and is kept for an hour.
