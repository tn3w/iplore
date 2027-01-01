# iplore for Go

[![Go Reference](https://pkg.go.dev/badge/github.com/tn3w/iplore/go.svg)](https://pkg.go.dev/github.com/tn3w/iplore/go)

Look up any IP address from Go: country and city, network and company, VPN, proxy, Tor, hosting and
past attacks. Offline from one file, or online by a free API without a key. No dependencies.

```sh
go get github.com/tn3w/iplore/go
```

## Online

```go
package main

import (
	"context"
	"fmt"
	"log"

	iplore "github.com/tn3w/iplore/go"
)

func main() {
	ctx := context.Background()
	client := iplore.New()

	answer, err := client.Lookup(ctx, "1.1.1.1")
	if err != nil {
		log.Fatal(err)
	}
	fmt.Println(answer.Network.ASN, answer.PTR)

	filters := iplore.Websites{Category: "ipv6", Ending: "de"}
	websites, err := client.Websites(ctx, filters)
	if err != nil {
		log.Fatal(err)
	}
	for _, website := range websites.Items {
		fmt.Println(website.ID)
	}
}
```

There are calls for domains, networks, companies and places, DNS records and mail settings, disposable
email domains (`CheckEmail`, `CheckEmails`), similar names, registrations, logs and abuse contacts,
see the [reference](https://pkg.go.dev/github.com/tn3w/iplore/go).

```go
var failure *iplore.Error
if errors.As(err, &failure) && failure.Code == "unknown" {
	// failure.Status is 404
}
```

The status is 0 when the server could not be reached. Rate limits, outages and network failures are
retried twice, unless the context ends first. Change `Retries`, `HTTP`, `BaseURL` and `UserAgent`, the
name and contact of your program, on the client before its first use.

`Search` takes the kinds to find, `Lookup`, `Address` and `Page` the fields to answer:

```go
companies, err := client.Search(ctx, "orange", "company")
answer, err := client.Lookup(ctx, "1.1.1.1", "network.asn", "abuse.risk")
```

Lists answer 50 entries at a time. `Items` goes through all pages:

```go
for website, err := range client.Items(ctx, websites) {
	if err != nil {
		log.Fatal(err)
	}
	fmt.Println(website.ID)
}
```

Domains and AS numbers that no website uses are named in `Unknown`, other misspelled filters fail.
`Networks` and `Companies` filter by category and country. A whole list of ids comes at once,
however long, such as all blocks of a network for a firewall or all hosts of a domain:

```go
blocks, err := client.EntryIDs(ctx, "asn", "3320", "prefixes")
hosts, err := client.EntryIDs(ctx, "domain", "github.com", "addresses")
```

## Offline

`Download` fetches the newest file, built several times a day, and does nothing if you
already have it: call it as often as you like. It checks the SHA-256 and replaces a damaged file. If the server fails, the file comes from
the [releases on GitHub](https://github.com/tn3w/iplore/releases). No lookup leaves your
machine.

```go
if _, err := client.Download(ctx, "iplore-full.ipl", "iplore-full.ipl"); err != nil {
	log.Fatal(err)
}
reader, err := iplore.Open("iplore-full.ipl")
if err != nil {
	log.Fatal(err)
}
answer, err := reader.Lookup("1.1.1.1")
fmt.Println(answer.Network.ASN) // 13335
```

Offline answers have the fields of the online ones except `IP` and `PTR`, the reverse names. For
private, loopback and all other reserved addresses `Special` says what they are for.

`client.Downloads` lists all files, also the lists of VPNs, clouds, crawlers and networks. Open the
database once and keep it: every part is unpacked at its first use, so the first lookups are slower and
the full database grows from 21 to at most about 160 MB of memory. `LookupAddr` takes a `netip.Addr`, `About`
tells the date and sources of the file. An invalid address answers `iplore.ErrAddress`, a file of
another format `iplore.ErrFormat`.

Locations are estimates. What is not known is nil where zero is a real value, such as `Risk`, `Lat` and
`Users`, otherwise zero or empty:

```go
if risk := answer.AddressRisk; risk != nil {
	fmt.Println("risk", *risk)
}
```

[Every field](https://github.com/tn3w/iplore#what-it-knows) ·
[Licenses of the data](https://github.com/tn3w/iplore/blob/master/data/LICENSES)

## License

MIT
