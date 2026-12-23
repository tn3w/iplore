# iplore

Look up any IP address offline: country and city, network and company, VPN, proxy, Tor, hosting and
past attacks. One file on your own machine answers, no request leaves it.

```sh
pip install iplore
curl -LO https://github.com/tn3w/iplore/releases/latest/download/iplore-full.ipl
```

```python
import iplore

database = iplore.open("iplore-full.ipl")
answer = database.lookup("1.1.1.1")

answer["network"]["asn"]  # 13335
```

- `iplore.open` takes a path or the bytes of an `.ipl` file. Open it once and keep it.
- `lookup` answers a dictionary of dictionaries. A part without data is `None`. An invalid address
  raises `ValueError`.
- `about` tells when the database was built and what it holds.
- A broken file raises `iplore.DatabaseError`.

The database is new every day and comes in
[smaller files](https://github.com/tn3w/iplore#readme) too, for example 0.5 MB with only countries.
Locations are estimates.

[Every field](https://github.com/tn3w/iplore#what-it-knows) ·
[Try it in the browser](https://ip.tn3w.dev) ·
[Source code](https://github.com/tn3w/iplore) ·
[Licenses of the data](https://github.com/tn3w/iplore/blob/master/data/LICENSES)
