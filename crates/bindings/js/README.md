# iplore

Look up any IP address from JavaScript: country and city, network and company, VPN, proxy, Tor, hosting
and past attacks. Offline from one file, or online by a free API without a key. Works in browsers, Node,
Bun, Deno and Workers, without dependencies.

```sh
npm install iplore-js
```

In a web page without a bundler:

```html
<script type="module">
  import { Client } from "https://cdn.jsdelivr.net/npm/iplore-js/dist/index.js";

  const client = new Client();
  const answer = await client.lookup(await client.myAddress());
  console.log(answer.place?.country?.name);
</script>
```

## Online

```ts
import { ApiError, Client } from "iplore-js";

const client = new Client();

const { network, ptr } = await client.lookup("1.1.1.1");
network?.asn; // 13335

const websites = await client.websites({ category: "ipv6", ending: "de" });
for (const website of websites.items) console.log(website.id);
```

| Call | Answer |
| --- | --- |
| `lookup`, `country`, `ptr` | Main facts of an address |
| `myLookup`, `myAddress` | The same for the own address |
| `address`, `network`, `domain`, `page`, `entries` | Everything about an address, block, website, network, company or place |
| `search`, `batch`, `shared` | Find things by any name, address or URL, ask for thousands at once, find what they share |
| `websites`, `networks`, `companies` | Lists by category, service, operator or country |
| `items` | All entries of such a list, page after page: `for await (const item of client.items(websites))` |
| `entryIds` | All ids of a list at once, however long: `await client.entryIds("asn", "3320", "prefixes")` for a firewall |
| `downloads` | Databases and lists for offline use, with size, date and checksum |
| `path` | How data gets from one network to another |
| `summary` | Who the addresses in a log are |
| `check`, `dns`, `registration`, `similar` | DNS and mail settings, records, owner and lookalikes of a domain |
| `checkEmail`, `checkEmails` | Whether email domains are disposable, a mailbox or a forwarding service. Of an address only the part after the @ is sent |
| `detection`, `listings`, `report` | Whether security filters and blocklists know it, and where to report it |
| `overview`, `sources` | Rankings, age and accuracy of the data |

Failed requests throw an `ApiError` with `status`, `code` and `message`. Rate limits, outages and network
failures are retried first. `new Client({ timeout: 5000, retries: 0 })` changes that.
Please name your program and a contact with `userAgent`, such as
`my-app/1.0 (+https://example.com/contact)`.

## Offline

`open` downloads a database and answers from memory. No address leaves the machine.

```ts
import { open } from "iplore-js";

const database = await open("https://ip.tn3w.dev/downloads/iplore-country.ipl");
database.lookup("8.8.8.8").place?.country?.code; // "US"
```

Offline answers have the fields of the online ones except `ip` and `ptr`, the reverse names. For
private, loopback and all other reserved addresses `special` says what they are for.

It also takes a `Response` or bytes, such as `await readFile("iplore-full.ipl")`. Open it once and keep it.
`iplore-country.ipl` has 0.7 MB, `iplore-full.ipl` everything:
[all files](https://github.com/tn3w/iplore/blob/master/.github/DOWNLOADS.md), built several times a day.

An invalid address throws a `TypeError`, a broken file a `DatabaseError`. Cloudflare Workers and Vercel
Edge need the WebAssembly module as
[second argument](https://github.com/tn3w/iplore/blob/master/.github/CONTRIBUTING.md#edge-workers).

Locations are estimates. [Every field](https://github.com/tn3w/iplore#what-it-knows) ·
[Licenses of the data](https://github.com/tn3w/iplore/blob/master/data/LICENSES)

## License

MIT
