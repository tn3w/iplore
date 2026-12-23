# iplore for Go

[![Go Reference](https://pkg.go.dev/badge/github.com/tn3w/iplore/bindings/go.svg)](https://pkg.go.dev/github.com/tn3w/iplore/bindings/go)

Look up any IP address from Go: country and city, network and company, VPN, proxy, Tor, hosting and
past attacks. Offline from one file, or online by a free API without a key. No dependencies.

```sh
go get github.com/tn3w/iplore/bindings/go
```

## Online

```go
package main

import (
	"context"
	"fmt"
	"log"

	iplore "github.com/tn3w/iplore/bindings/go"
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

There are calls for domains, networks, companies and places, DNS records and mail settings, similar
names, registrations, logs and abuse contacts, see the
[reference](https://pkg.go.dev/github.com/tn3w/iplore/bindings/go).

```go
var failure *iplore.Error
if errors.As(err, &failure) && failure.Code == "unknown" {
	// failure.Status is 404
}
```

The status is 0 when the server could not be reached. Rate limits, outages and network failures are
retried twice, unless the context ends first. Change `Retries`, `HTTP` and `BaseURL` on the client
before its first use.

## Offline

Get the [newest database](https://github.com/tn3w/iplore/releases/latest/download/iplore-full.ipl),
built every day. No request leaves your machine.

```go
reader, err := iplore.Open("iplore-full.ipl")
if err != nil {
	log.Fatal(err)
}
answer, err := reader.Lookup("1.1.1.1")
fmt.Println(answer.Network.ASN) // 13335
```

Open it once and keep it. An invalid address answers `iplore.ErrAddress`.

What is not known is zero. Locations are estimates.
[Every field](https://github.com/tn3w/iplore#what-it-knows) ·
[Licenses of the data](https://github.com/tn3w/iplore/blob/master/data/LICENSES)

## License

MIT
