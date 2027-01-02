# iplore

Look up any IP address from Python: country and city, network and company, VPN, proxy, Tor, hosting
and past attacks. Offline from one file, or online by a free API without a key.

```sh
pip install iplore
```

## Online

```python
import iplore

answer = iplore.lookup("1.1.1.1")
answer["network"]["asn"]  # 13335
answer["ptr"]  # ["one.one.one.one"]

for website in iplore.websites(category="ipv6", ending="de")["items"]:
    print(website["id"])
```

| Call | Answer |
| --- | --- |
| `lookup`, `country`, `ptr` | Main facts of an address |
| `my_lookup`, `my_address` | The same for the own address |
| `address`, `network`, `domain`, `page`, `entries` | Everything about an address, block, website, network, company or place |
| `search`, `batch`, `shared` | Find things by any name, address or URL, ask for thousands at once, find what they share |
| `websites`, `networks`, `companies` | Lists by category, service, operator or country |
| `items`, `entry_ids` | All entries of a list page after page, or all their ids at once |
| `downloads`, `download` | Databases and lists for offline use |
| `path` | How data gets from one network to another |
| `summary` | Who the addresses in a log are |
| `check`, `dns`, `registration`, `similar` | DNS and mail settings, records, owner and lookalikes of a domain |
| `check_email`, `check_emails` | Whether email domains are disposable, a mailbox or a forwarding service. Of an address only the part after the @ is sent |
| `detection`, `listings`, `report` | Whether security filters and blocklists know it, and where to report it |
| `overview`, `sources` | Rankings, age and accuracy of the data |

Answers are typed dictionaries, exactly as in the [API](https://ip.tn3w.dev/openapi.json).

Failed requests raise `iplore.ApiError` with `status`, `code` and `message`, more precisely
`NotFoundError`, `InvalidParameterError`, `RateLimitError`, `UnavailableError` or `NetworkError`.
The last three are retried first. `iplore.Client(timeout=5, retries=0)` changes that.
Please name your program and a contact with `user_agent`, such as
`my-app/1.0 (+https://example.com/contact)`.

Lists answer 50 entries at a time. `items` goes through all pages:

```python
import itertools

websites = iplore.items(iplore.websites(category="ipv6", ending="de"))
for website in itertools.islice(websites, 200):
    print(website["id"])
```

Domains and AS numbers that no website uses are named in `unknown`, other misspelled filters fail. A
whole list of ids comes at once, however long, such as all blocks of a network for a firewall or all
hosts of a domain:

```python
iplore.entry_ids("asn", "3320", "prefixes")  # ["2.58.100.0/24", ...]
iplore.entry_ids("domain", "github.com", "addresses")
```

## Offline

`download` fetches the newest file, built several times a day, and does nothing if you
already have it: call it as often as you like. If the server fails, the file comes from
the [releases on GitHub](https://github.com/tn3w/iplore/releases). No lookup leaves your
machine.

```python
iplore.download("iplore-full.ipl")
database = iplore.open("iplore-full.ipl")
database.lookup("1.1.1.1")["network"]["asn"]  # 13335
```

Offline answers have the fields of the online ones except `ip` and `ptr`, the reverse names. For
private, loopback and all other reserved addresses `special` says what they are for.

`iplore.downloads()` lists all files, also the lists of VPNs, clouds, crawlers and networks.

`open` takes a path or bytes. Open it once and keep it. A part without data is `None`. An invalid
address raises `ValueError`, a broken file `iplore.DatabaseError`.

[Smaller files](https://github.com/tn3w/iplore/blob/master/.github/DOWNLOADS.md) hold only a part, for example 0.7 MB with
countries. Locations are estimates. [Every field](https://github.com/tn3w/iplore#what-it-knows) ·
[Licenses of the data](https://github.com/tn3w/iplore/blob/master/data/LICENSES)

## License

MIT
