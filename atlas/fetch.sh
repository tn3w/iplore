#!/bin/bash
set -euo pipefail

scope=$1
mkdir -p "$2"
cd "$2"
agent='iplore (+https://github.com/tn3w/iplore)'
release=https://github.com/tn3w/iplore/releases/latest/download
raw=https://raw.githubusercontent.com
disposable=disposable-email-domains/disposable-email-domains

download() {
    local file=$1 address=$2
    [ -s "$file" ] && return
    curl -fsSL --retry 5 --retry-all-errors --max-time 1800 -A "$agent" \
        -o "$file.part" "$address" && mv "$file.part" "$file" && return
    echo "cannot fetch $address" >&2
    return 1
}

download_all() {
    local jobs=()
    while read -r file address; do
        download "$file" "$address" &
        jobs+=($!)
    done
    local failed=0
    for job in "${jobs[@]}"; do wait "$job" || failed=1; done
    return "$failed"
}

fetch_common_crawl() {
    local graphs=https://index.commoncrawl.org/graphinfo.json
    local graph
    [ -s commoncrawl.tsv.zst ] && return
    graph=$(curl -fsSL --retry 5 -A "$agent" $graphs | jq -r '.[0].id')
    local ranks=https://data.commoncrawl.org/projects/hyperlinkgraph/$graph/domain
    curl -sSL --retry 5 -A "$agent" "$ranks/$graph-domain-ranks.txt.gz" 2> /dev/null |
        zcat 2> /dev/null | head -n 5000001 | cut -f 1,3,5 |
        zstd -q -f -o commoncrawl.part || true
    [ "$(zstdcat commoncrawl.part | wc -l)" = 5000001 ]
    mv commoncrawl.part commoncrawl.tsv.zst
}

fetch_optional() {
    while read -r file address; do
        download "$file" "$address" && continue
        echo "$address is unreachable, building without it" >&2
        gzip < /dev/null > "$file"
    done
}

fetch_afrinic() {
    local official=https://ftp.afrinic.net/dbase/afrinic.db.gz
    download afrinic.db.gz "${AFRINIC_DATABASE:-$official}" && return
    echo "AFRINIC is unreachable, building without its WHOIS data" >&2
    gzip < /dev/null > afrinic.db.gz
}

fetch_azure() {
    local folder=https://download.microsoft.com/download
    folder+=/7/1/d/71d86715-5596-4529-9b13-da13a5de5b63
    local days=$(($(date -u +%u) - 1))
    for weeks in 0 1 2 3 4; do
        local monday
        monday=$(date -u -d "$((days + weeks * 7)) days ago" +%Y%m%d)
        download cloud-azure.json "$folder/ServiceTags_Public_$monday.json" && return
    done
    return 1
}

fetch_relationships() {
    local folder=https://publicdata.caida.org/datasets/as-relationships/serial-2
    local newest
    newest=$(curl -fsSL --retry 5 -A "$agent" $folder/ |
        grep -oE '[0-9]{8}\.as-rel2\.txt\.bz2' | sort | tail -n 1)
    download asrel.bz2 "$folder/$newest"
}

fetch_peeringdb() {
    for object in net org ix fac netixlan netfac ixfac ixpfx; do
        [ -s "pdb_$object.json" ] && continue
        curl -fsSL --retry 5 --retry-all-errors --retry-delay 60 -A "$agent" -H @- \
            -o pdb.part "https://www.peeringdb.com/api/$object" \
            <<< "Authorization: Api-Key $PEERINGDB_API_KEY"
        mv pdb.part "pdb_$object.json"
        sleep 4
    done
}

ask_wikidata() {
    [ -s "$1" ] && return
    curl -fsS --retry 5 --retry-all-errors --retry-delay 30 --max-time 300 \
        -A "$agent" -H 'Accept: text/csv' -o "$1.part" --data-urlencode "query=$2" \
        https://query.wikidata.org/sparql
    mv "$1.part" "$1"
}

fetch_wikidata() {
    ask_wikidata wikidata.csv '
        SELECT ?asn ?item (SAMPLE(?site) AS ?website) (MIN(YEAR(?start)) AS ?founded)
            (SAMPLE(?staff) AS ?employees) (SAMPLE(?parentLabel) AS ?parent)
            (SAMPLE(?seatLabel) AS ?headquarters) (SAMPLE(?text) AS ?description)
        WHERE {
            ?item wdt:P3797 ?asn.
            OPTIONAL { ?item wdt:P856 ?site }
            OPTIONAL { ?item wdt:P571 ?start }
            OPTIONAL { ?item wdt:P1128 ?staff }
            OPTIONAL { ?item wdt:P749/rdfs:label ?parentLabel.
                FILTER(LANG(?parentLabel) = "en") }
            OPTIONAL { ?item wdt:P159/rdfs:label ?seatLabel.
                FILTER(LANG(?seatLabel) = "en") }
            OPTIONAL { ?item schema:description ?text. FILTER(LANG(?text) = "en") }
        } GROUP BY ?asn ?item'
    ask_wikidata wikidata-facts.csv '
        SELECT DISTINCT ?item ?relation ?valueLabel WHERE {
            ?item wdt:P3797 [].
            VALUES (?property ?relation) {
                (wdt:P452 "industry") (wdt:P355 "subsidiary") (wdt:P127 "owner")
                (wdt:P414 "exchange") (wdt:P169 "chief_executive")
                (wdt:P1454 "legal_form") (wdt:P112 "founder")
            }
            ?item ?property ?value.
            SERVICE wikibase:label { bd:serviceParam wikibase:language "en" }
        }'
    ask_wikidata wikidata-ids.csv '
        SELECT DISTINCT ?item ?relation ?value WHERE {
            ?item wdt:P3797 [].
            VALUES (?property ?relation) { (wdt:P1278 "lei") (wdt:P946 "isin") }
            ?item ?property ?value
        }'
    ask_wikidata wikidata-tickers.csv '
        SELECT DISTINCT ?item ?ticker WHERE { ?item wdt:P3797 []; p:P414/pq:P249 ?ticker }'
    ask_wikidata wikidata-tlds.csv '
        SELECT DISTINCT ?tld ?operatorLabel ?year WHERE {
            ?item wdt:P5914 ?tld.
            OPTIONAL { ?item wdt:P137 ?operator }
            OPTIONAL { ?item wdt:P571 ?start BIND(YEAR(?start) AS ?year) }
            SERVICE wikibase:label { bd:serviceParam wikibase:language "en" }
        }'
}

fetch_common_crawl &
common_crawl=$!
download tranco.zip https://tranco-list.eu/top-1m.csv.zip
wait $common_crawl
[ "$scope" = domains ] && exit

download_all <<LIST
iplore-full.mmdb $release/iplore-full.mmdb
rdns-v4.rdns $release/rdns-v4.rdns
ris-v4.gz https://www.ris.ripe.net/dumps/riswhoisdump.IPv4.gz
ris-v6.gz https://www.ris.ripe.net/dumps/riswhoisdump.IPv6.gz
as2org.gz https://publicdata.caida.org/datasets/as-organizations/latest.as-org2info.txt.gz
vrps.csv https://console.rpki-client.org/vrps.csv
delegated.txt https://ftp.ripe.net/pub/stats/ripencc/nro-stats/latest/nro-delegated-stats
aspop.json https://stats.labs.apnic.net/cgi-bin/aspop?f=j
majestic.csv https://downloads.majestic.com/majestic_million.csv
umbrella.zip https://s3-us-west-1.amazonaws.com/umbrella-static/top-1m.csv.zip
cities.zip https://download.geonames.org/export/dump/cities500.zip
countries.txt https://download.geonames.org/export/dump/countryInfo.txt
ripe.db.inetnum.gz https://ftp.ripe.net/ripe/dbase/split/ripe.db.inetnum.gz
ripe.db.inet6num.gz https://ftp.ripe.net/ripe/dbase/split/ripe.db.inet6num.gz
ripe.db.organisation.gz https://ftp.ripe.net/ripe/dbase/split/ripe.db.organisation.gz
apnic.db.inetnum.gz https://ftp.apnic.net/apnic/whois/apnic.db.inetnum.gz
apnic.db.inet6num.gz https://ftp.apnic.net/apnic/whois/apnic.db.inet6num.gz
apnic.db.organisation.gz https://ftp.apnic.net/apnic/whois/apnic.db.organisation.gz
ripe.db.role.gz https://ftp.ripe.net/ripe/dbase/split/ripe.db.role.gz
routes-ripe-v4.gz https://ftp.ripe.net/ripe/dbase/split/ripe.db.route.gz
routes-ripe-v6.gz https://ftp.ripe.net/ripe/dbase/split/ripe.db.route6.gz
routes-apnic-v4.gz https://ftp.apnic.net/apnic/whois/apnic.db.route.gz
routes-apnic-v6.gz https://ftp.apnic.net/apnic/whois/apnic.db.route6.gz
rpki.json https://console.rpki-client.org/rpki.json
probes.json.bz2 https://ftp.ripe.net/ripe/atlas/probes/archive/meta-latest
endings.json https://data.iana.org/TLD/v1/tlds.json
chrome.csv.gz $raw/zakird/crux-top-lists/main/data/global/current.csv.gz
government.csv $raw/cisagov/dotgov-data/main/current-full.csv
disposable.txt $raw/$disposable/main/disposable_email_blocklist.conf
blocked.txt $raw/StevenBlack/hosts/master/hosts
transfers-ripe.json https://ftp.ripe.net/pub/stats/ripencc/transfers/transfers_latest.json
transfers-arin.json https://ftp.arin.net/pub/stats/arin/transfers/transfers_latest.json
transfers-apnic.json https://ftp.apnic.net/stats/apnic/transfers/transfers_latest.json
transfers-lacnic.json https://ftp.lacnic.net/pub/stats/lacnic/transfers/transfers_latest.json
transfers-afrinic.json https://ftp.lacnic.net/pub/stats/afrinic/transfers/transfers_latest.json
cloud-aws.json https://ip-ranges.amazonaws.com/ip-ranges.json
cloud-google.json https://www.gstatic.com/ipranges/cloud.json
cloud-oracle.json https://docs.oracle.com/en-us/iaas/tools/public_ip_ranges.json
cloud-digitalocean.csv https://digitalocean.com/geo/google.csv
cloud-linode.csv https://geoip.linode.com/
cloud-vultr.json https://geofeed.constant.com/?json
cloud-github.json https://api.github.com/meta
cloud-atlassian.json https://ip-ranges.atlassian.com/
cloud-fastly.json https://api.fastly.com/public-ip-list
cloud-telegram.txt https://core.telegram.org/resources/cidr.txt
cloud-cloudflare-v4.txt https://www.cloudflare.com/ips-v4
cloud-cloudflare-v6.txt https://www.cloudflare.com/ips-v6
relays.json https://onionoo.torproject.org/details?type=relay&running=true
abuse.json https://ip.tn3w.dev/downloads/abuse.json
crawlers.json https://ip.tn3w.dev/downloads/crawlers.json
LIST
fetch_optional <<LIST
routes-radb.gz ftp://ftp.radb.net/radb/dbase/radb.db.gz
routes-arin.gz https://ftp.arin.net/pub/rr/arin.db.gz
routes-lacnic.gz https://ftp.lacnic.net/lacnic/irr/lacnic.db.gz
LIST
fetch_afrinic
fetch_azure
fetch_relationships
fetch_wikidata
fetch_peeringdb
