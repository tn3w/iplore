# iplore

Look up any IP address from Rust: country and city, network and company, VPN, proxy, Tor, hosting and
past attacks. Offline from one file, or online by a free API without a key.

```sh
cargo add iplore
```

## Online

```rust,no_run
use iplore::Client;
use iplore::api::Websites;

fn main() -> iplore::api::Result<()> {
    let client = Client::new();

    let answer = client.lookup("1.1.1.1")?;
    println!("{:?} {:?}", answer.network, answer.ptr);

    let filters = Websites { category: "ipv6", ending: "de", ..Default::default() };
    for website in client.websites(filters)?.items {
        println!("{}", website.id);
    }
    Ok(())
}
```

There are calls for domains, networks, companies and places, DNS records and mail settings, disposable
email domains (`check_email`, `check_emails`), similar names, registrations, logs and abuse contacts,
see the [reference](https://docs.rs/iplore). The client blocks and needs no async runtime. From async code, call it in `tokio::task::spawn_blocking`.

Rate limits, outages and network failures are retried first. `Client::with_retries` and
`Client::with_timeout` change the defaults. Please name your program and a contact with
`Client::with_user_agent`, such as `my-app/1.0 (+https://example.com/contact)`. `api::Error::Api` holds the status, code and message of the
API.

Lists answer 50 entries at a time. `items` goes through all pages:

```rust,no_run
use iplore::Client;
use iplore::api::Websites;

fn main() -> iplore::api::Result<()> {
    let client = Client::new();
    let first = client.websites(Websites { category: "ipv6", ..Default::default() })?;
    for website in client.items(first).take(200) {
        println!("{}", website?.id);
    }
    Ok(())
}
```

Domains and AS numbers that no website uses are named in `unknown`, other misspelled filters fail.
`networks` and `companies` filter by category and country. A whole list of ids comes at once,
however long, such as all blocks of a network for a firewall or all `addresses` of a `domain`:

```rust,no_run
let blocks = iplore::Client::new().entry_ids("asn", "3320", "prefixes");
```

## Offline

`download` fetches the newest file, built several times a day, and does nothing if you
already have it: call it as often as you like. If the server fails, the file comes from
the [releases on GitHub](https://github.com/tn3w/iplore/releases). No lookup leaves your
machine.

```rust,no_run
use iplore::{Client, Reader};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    Client::new().download("iplore-full.ipl", "iplore-full.ipl")?;
    let database = Reader::open("iplore-full.ipl")?;
    let network = database.lookup("1.1.1.1")?.network.unwrap_or_default();
    println!("{:?}", network.asn); // Some(13335)
    Ok(())
}
```

Offline answers have the fields of the online ones except `ip` and `ptr`, the reverse names. For
private, loopback and all other reserved addresses `special` says what they are for.

`Client::downloads` lists all files, also the lists of VPNs, clouds, crawlers and networks. Open the
database once and keep it. Without the online part there is no HTTP client to compile:
`cargo add iplore --no-default-features`.

## Command line

```sh
cargo install iplore
iplore 1.1.1.1
iplore download iplore-full.ipl
iplore iplore-full.ipl 1.1.1.1
```

Locations are estimates. [Every field](https://github.com/tn3w/iplore#what-it-knows) ·
[Licenses of the data](https://github.com/tn3w/iplore/blob/master/data/LICENSES)

## License

MIT
