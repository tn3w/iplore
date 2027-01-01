# iplore in front of your website

Caddy, nginx and Traefik can block visitors by risk, service, country or category, and pass
`X-Iplore-Country`, `-Asn`, `-Category`, `-Risk`, `-Service` and `-Provider` on to your application.
They read the database on your server and ask nobody else about your visitors.

## Caddy

Build it with the plugin, then add `iplore` to your site:

```sh
xcaddy build --with github.com/tn3w/iplore/integrations/caddy
```

```caddyfile
example.com {
	iplore * /var/lib/caddy/iplore-full.ipl {
		update
		block_risk 0.5
		block_service tor_exit_node
	}
	reverse_proxy localhost:3000
}
```

## iplore-server

nginx and Traefik ask `iplore-server`, a small service on the same machine:

```sh
go install github.com/tn3w/iplore/integrations/iplore-server@latest
sudo install "$(go env GOPATH)/bin/iplore-server" /usr/local/bin/
sudo curl -fLo /etc/systemd/system/iplore-server.service \
  https://raw.githubusercontent.com/tn3w/iplore/master/integrations/iplore-server/iplore-server.service
sudo systemctl enable --now iplore-server
```

`update` downloads a missing database and looks for a newer one every 6 hours. Nothing has to be
restarted. Without `update`, replace the file yourself, it is read again within 5 seconds.

## nginx

```sh
sudo curl -fL --remote-name-all --output-dir /etc/nginx \
  https://raw.githubusercontent.com/tn3w/iplore/master/integrations/nginx/iplore_{check,headers}.conf
```

```nginx
upstream iplore {
    server 127.0.0.1:8080;
    keepalive 16;
}

server {
    listen 80;

    location = /_iplore {
        internal;
        proxy_pass http://iplore/?block_risk=0.5&block_service=tor_exit_node;
        proxy_set_header X-Forwarded-For $remote_addr;
        include iplore_check.conf;
    }

    location / {
        auth_request /_iplore;
        include iplore_headers.conf;
        proxy_set_header Host $host;
        proxy_pass http://localhost:3000;
    }
}
```

`iplore_headers.conf` sets headers, so nginx ignores each `proxy_set_header` outside of this
`location`: repeat those you need.

## Traefik

```yaml
# dynamic config, add the middleware to your routers
http:
  middlewares:
    iplore:
      forwardAuth:
        address: http://127.0.0.1:8080/?block_risk=0.5&block_service=tor_exit_node
        trustForwardHeader: true
        authRequestHeaders: [X-Forwarded-For]
        authResponseHeaders:
          - X-Iplore-Country
          - X-Iplore-Asn
          - X-Iplore-Category
          - X-Iplore-Risk
          - X-Iplore-Service
          - X-Iplore-Provider
```

List all six headers, a visitor can forge those that are missing. Set
`http.underscoreHeadersStrategy: delete` at the entrypoint, because many applications read
`X_Iplore_Country` as the same header.

If Traefik runs in a container, start `iplore-server` with `-listen` at an address the container
reaches and with the network of Traefik in `-trusted`, such as `-trusted 172.16.0.0/12`.

## Behind a CDN or load balancer

Name its networks, or every visitor is judged by the address of the CDN:

- Caddy: `trusted_proxies` together with `trusted_proxies_strict` in the global `servers` options, or
  `trusted_proxies <cidr>` in the `iplore` block
- nginx: `set_real_ip_from <cidr>`, `real_ip_header X-Forwarded-For` and `real_ip_recursive on`
- Traefik: `forwardedHeaders.trustedIPs` at the entrypoint, and the same networks in
  `iplore-server -trusted 127.0.0.0/8,::1/128,<cidr>`

## Rules

| rule | blocks |
| --- | --- |
| `block_risk` | addresses with this risk or more, above 0 and up to 1 |
| `block_service` | `tor_exit_node` `private_relay` `anonymous_vpn` `residential_proxy` `public_proxy` |
| `block_country`, `allow_country` | these countries, or all others: two-letter codes like `DE` |
| `block_category` | `residential` `cellular` `business` `hosting` `cdn` `content` `transit` `exchange` `infrastructure` `education` `government` `military` `non-profit` `search_engine_spider` `user_triggered_fetcher` |
| `allow_provider` | nothing: lets a provider like `Googlebot` through all other rules |
| `dry_run` | nothing: only logs who would be blocked, to try the rules first |

Several values are separated by spaces in Caddy and by commas in the query string, where `dry_run` is
written `dry_run=true`. Rules need `iplore-full.ipl`: a rule on a value that a smaller file lacks is
an error.

A wrong rule, an unreadable address or a stopped `iplore-server` blocks instead of letting through.
Caddy does not start with a wrong rule, `iplore-server` logs what is wrong. Private and local
addresses always pass, and `allow_country` lets addresses without a known country pass. This shows
what is known about an address and whether it is blocked (403) or not (204):

```sh
curl -i -H "X-Forwarded-For: 185.220.101.1" "http://127.0.0.1:8080/?block_risk=0.5"
```

More in [CONTRIBUTING](../.github/CONTRIBUTING.md#integrations).
