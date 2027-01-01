#!/bin/bash
# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

set -euo pipefail

scope=$1
lists=$(dirname "$(realpath "$0")")/../../data/emails.json
tables=$(dirname "$(realpath "$0")")/src
mkdir -p "$2"
cd "$2"
agent='iplore (+https://github.com/tn3w/iplore)'
release=https://github.com/tn3w/iplore/releases/latest/download
raw=https://raw.githubusercontent.com

download() {
    local file=$1 address=$2
    [ -s "$file" ] && return
    curl -fsSL --retry 5 --retry-all-errors --max-time 1800 -A "$agent" \
        -o "$file.part" "$address" && mv "$file.part" "$file" && return
    echo "cannot fetch $file" >&2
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

# asks about 1,500 companies at a time, more take the service too long
ask_wikidata() {
    [ -s "$1" ] && return
    local items
    rm -f "$1.part"
    while read -r items; do
        curl -fsS --retry 5 --retry-all-errors --retry-delay 30 --max-time 300 \
            -A "$agent" -H 'Accept: text/csv' https://query.wikidata.org/sparql \
            --data-urlencode "query=${2//ITEMS/VALUES ?item { $items \}}" > answer.part
        if [ -s "$1.part" ]; then sed -i 1d answer.part; fi
        cat answer.part >> "$1.part"
    done < <({
        zstdcat operators.jsonl.zst | jq -r '.company.wikidata.id // empty'
        cut -f 6 "$tables/services.tsv" | grep Q
        cut -f 5 "$tables/providers.tsv" | grep Q
    } | sort -u | sed 's/^/wd:/' | xargs -n 1500)
    rm answer.part
    mv "$1.part" "$1"
}

fetch_wikidata() {
    ask_wikidata wikidata.csv '
        SELECT ?item (SAMPLE(?site) AS ?website) (MIN(YEAR(?start)) AS ?founded)
            (SAMPLE(?parentLabel) AS ?parent)
            (SAMPLE(COALESCE(?cityLabel, ?townLabel, ?seatLabel)) AS ?headquarters)
            (SAMPLE(?text) AS ?description)
        WHERE {
            ITEMS
            OPTIONAL { ?item wdt:P856 ?site }
            OPTIONAL { ?item wdt:P571 ?start }
            OPTIONAL { ?item p:P749 ?owned. ?owned a wikibase:BestRank;
                    ps:P749/rdfs:label ?parentLabel.
                FILTER NOT EXISTS { ?owned pq:P582 ?sold }
                FILTER(LANG(?parentLabel) = "en") }
            OPTIONAL { ?item p:P159 ?seated. ?seated a wikibase:BestRank; ps:P159 ?seat.
                ?seat rdfs:label ?seatLabel.
                FILTER NOT EXISTS { ?seated pq:P582 ?moved }
                # a mailbox in the Cayman or the British Virgin Islands
                FILTER NOT EXISTS { VALUES ?island { wd:Q5785 wd:Q25305 }
                    ?seat wdt:P17 ?island }
                FILTER(LANG(?seatLabel) = "en")
                # a building such as the Googleplex has no inhabitants, its town is told
                OPTIONAL { ?seat wdt:P131 ?town. ?town rdfs:label ?townLabel.
                    FILTER NOT EXISTS { ?seat wdt:P1082 [] }
                    FILTER(LANG(?townLabel) = "en") }
                # the city of a Chinese district
                OPTIONAL { VALUES ?kind { wd:Q748149 wd:Q1208802 }
                    ?seat wdt:P131+ ?city. ?city wdt:P31 ?kind; rdfs:label ?cityLabel.
                    FILTER(LANG(?cityLabel) = "en") } }
            OPTIONAL { ?item schema:description ?text. FILTER(LANG(?text) = "en") }
        } GROUP BY ?item'
    ask_wikidata wikidata-facts.csv '
        SELECT DISTINCT ?item ?relation ?valueLabel WHERE {
            ITEMS
            VALUES (?claim ?property ?relation) {
                (p:P452 ps:P452 "industry") (p:P127 ps:P127 "owner")
                (p:P414 ps:P414 "exchange") (p:P1454 ps:P1454 "legal_form")
                (p:P112 ps:P112 "founder")
            }
            ?item ?claim ?statement.
            ?statement ?property ?value; a wikibase:BestRank.
            FILTER(!wikibase:isSomeValue(?value) && ?value != ?item)
            # a list of industries, and the family Siemens, which looks like the company
            FILTER(?value NOT IN (wd:Q1666934, wd:Q401691))
            FILTER NOT EXISTS { ?statement pq:P582 ?end }
            FILTER NOT EXISTS { ?value wdt:P576 ?dissolved }
            # a trial that Hong Kong has ended
            FILTER NOT EXISTS { ?statement ps:P414 wd:Q496672; pq:P249 ?code.
                FILTER(REGEX(?code, "^43[3-9][0-9]$")) }
            SERVICE wikibase:label { bd:serviceParam wikibase:language "en" }
        }'
    ask_wikidata wikidata-ids.csv '
        SELECT DISTINCT ?item ?relation ?value WHERE {
            ITEMS
            VALUES (?property ?relation) { (wdt:P1278 "lei") (wdt:P946 "isin") }
            ?item ?property ?value
        }'
    ask_wikidata wikidata-employees.csv '
        SELECT ?item (YEAR(?day) AS ?year) ?employees WHERE {
            ITEMS ?item p:P1128 ?stated.
            ?stated ps:P1128 ?employees; pq:P585 ?day; wikibase:rank ?rank.
            FILTER(?rank != wikibase:DeprecatedRank && YEAR(?day) >= YEAR(NOW()) - 3)
        } ORDER BY ?year'
    ask_wikidata wikidata-tickers.csv '
        SELECT DISTINCT ?item ?ticker WHERE {
            ITEMS ?item p:P414 ?listed.
            ?listed pq:P249 ?ticker; a wikibase:BestRank.
            FILTER NOT EXISTS { ?listed pq:P582 ?end }
            # numbers of American shares in a trial that Hong Kong has ended
            FILTER NOT EXISTS { ?listed ps:P414 wd:Q496672. FILTER(REGEX(?ticker, "^43[3-9][0-9]$")) }
            # an ISIN is no ticker
            FILTER(!REGEX(?ticker, "^[A-Z]{2}[A-Z0-9]{9}[0-9]$"))
        }'
}

fetch_subsidiaries() {
    local query
    query=$(cat << 'QUERY'
        PREFIX wd: <http://www.wikidata.org/entity/>
        PREFIX wdt: <http://www.wikidata.org/prop/direct/>
        PREFIX p: <http://www.wikidata.org/prop/>
        PREFIX ps: <http://www.wikidata.org/prop/statement/>
        PREFIX pq: <http://www.wikidata.org/prop/qualifier/>
        PREFIX rdfs: <http://www.w3.org/2000/01/rdf-schema#>
        PREFIX wikibase: <http://wikiba.se/ontology#>
        SELECT DISTINCT ?item ?relation ?valueLabel WHERE {
            BIND("subsidiary" AS ?relation)
            ?item p:P355 ?statement.
            ?statement ps:P355 ?value; a wikibase:BestRank.
            ?value rdfs:label ?valueLabel. FILTER(LANG(?valueLabel) = "en")
            MINUS { ?statement pq:P582 ?end }
            MINUS { ?statement pq:P1107 ?share. FILTER(?share < 0.25) }
            MINUS { ?value wdt:P576 ?dissolved }
            # sold since, but only its own page says so
            OPTIONAL { ?value wdt:P749|wdt:P127 ?owner }
            OPTIONAL {
                { ?value wdt:P749|wdt:P127 ?item } UNION
                { ?value (wdt:P749|wdt:P127)/(wdt:P749|wdt:P127) ?item }
                BIND(1 AS ?is_owned)
            }
            FILTER(!BOUND(?owner) || BOUND(?is_owned))
            MINUS { ?value p:P749|p:P127 ?owned.
                ?owned ps:P749|ps:P127 ?item; pq:P582 ?sold }
            # sold, which Wikidata does not say: Asda, eBay Korea, McAfee, AppNexus,
            # Agfa, Partner, Telkom Kenya, Dresser-Rand, Covestro, Asda Mobile, Walmart
            # UK, Alcon. Closed: Jet.com, Diapers.com, Danger.
            # Products: Google Workspace, Voice and Ads, WIMM One
            MINUS { VALUES ?value { wd:Q297410 wd:Q29000329 wd:Q267313 wd:Q4780797
                wd:Q309245 wd:Q2000500 wd:Q7697349 wd:Q5307081 wd:Q812142
                wd:Q509284 wd:Q51712 wd:Q7950747 wd:Q271982
                wd:Q4804093 wd:Q30338489
                wd:Q684825 wd:Q22079907 wd:Q5271745 wd:Q5215986 } }
            # Siemens is no subsidiary of Siemens
            OPTIONAL { ?item rdfs:label ?name. FILTER(LANG(?name) = "en") }
            FILTER(!BOUND(?name) || STR(?name) != STR(?valueLabel))
            # software and services that are no company
            MINUS {
                VALUES ?product { wd:Q7397 wd:Q1668024 wd:Q19967801 }
                ?value wdt:P31/wdt:P279* ?product
                MINUS { ?value wdt:P31/wdt:P279* wd:Q4830453 }
            }
        }
QUERY
    )
    [ -s wikidata-subsidiaries.csv ] && return
    curl -fsS --retry 5 --retry-all-errors --retry-delay 60 --max-time 60 \
        -A "$agent" -H 'Accept: text/csv' https://qlever.dev/api/wikidata \
        --data-urlencode "query=$query" > subsidiaries.part
    [ "$(wc -l < subsidiaries.part)" -gt 50000 ]
    mv subsidiaries.part wikidata-subsidiaries.csv
}

fetch_ending_dates() {
    [ -s ending-dates.tsv ] && return
    local names='.domains[] | select(.status == "active").name'
    local date='.events[] | select(.eventAction == "registration").eventDate'
    export agent date
    jq -r "$names" endings.json | xargs -P 8 -I{} sh -c '
        curl -fsS --retry 5 -A "$agent" "https://rdap.iana.org/domain/{}" |
            jq -r "\"{}\t\" + ($date)"' > ending-dates.part || true
    [ "$(wc -l < ending-dates.part)" -gt 1000 ]
    mv ending-dates.part ending-dates.tsv
}

# every line a list ever gained or lost: day, sign, name
list_history() {
    local repository=$1
    shift
    git clone -q --bare "https://github.com/$repository.git" history
    git -C history log --reverse --format='day %as' -p -- "$@" |
        tr -d '\r' | awk '/^day / { day = $2 }
            /^[+-][^+-]/ { print day "\t" substr($0, 1, 1) "\t" substr($0, 2) }'
    rm -rf history
}

fetch_first_listed() {
    [ -s first-listed.tsv ] && return
    list_history disposable-email-domains/disposable-email-domains \
        disposable_email_blocklist.conf disposable_email_blacklist.conf > careful.log
    list_history wesbos/burner-email-providers emails.txt > wesbos.log
    list_history FGRibreau/mailchecker list.txt > mailchecker.log

    awk -F '\t' '$2 == "-" { print $3 }' careful.log | sort -u > removed.txt
    # the day wesbos deleted every name that nobody had registered
    awk -F '\t' '$1 == "2021-08-06" && $2 == "-" { print $3 }' wesbos.log > lapsed.txt
    awk -F '\t' '$2 == "+" && (!($3 in day) || $1 < day[$3]) { day[$3] = $1 }
        END { for (name in day) print name "\t" day[name] }' \
        careful.log wesbos.log mailchecker.log > first-listed.part
    rm careful.log wesbos.log mailchecker.log
    mv first-listed.part first-listed.tsv
}

fetch_emails() {
    local known=https://github.com/tn3w/iplore/releases/download/emails
    download tranco.zip https://tranco-list.eu/top-1m.csv.zip
    jq -r '.[] | "\(.name) \(.url)"' "$lists" | download_all
    fetch_first_listed
    gh release view emails > /dev/null || return 0
    download known-domains.csv.gz $known/disposable-domains.csv.gz || true
    download known-servers.csv $known/disposable-mail-servers.csv || true
    download website-mail.tsv.zst $known/website-mail.tsv.zst
}

if [ "$scope" = emails ]; then
    fetch_emails
    exit
fi

fetch_common_crawl &
common_crawl=$!
download tranco.zip https://tranco-list.eu/top-1m.csv.zip
wait $common_crawl
[ "$scope" = domains ] && exit

download_all <<LIST
iplore-full.mmdb $release/iplore-full.mmdb
rdns-v4.rdns $release/rdns-v4.rdns
atlas-sources.tar.zst $release/atlas-sources.tar.zst
vrps.csv https://console.rpki-client.org/vrps.csv
delegated.txt https://ftp.ripe.net/pub/stats/ripencc/nro-stats/latest/nro-delegated-stats
aspop.json https://stats.labs.apnic.net/cgi-bin/aspop?f=j
majestic.csv https://downloads.majestic.com/majestic_million.csv
umbrella.zip https://s3-us-west-1.amazonaws.com/umbrella-static/top-1m.csv.zip
cities.zip https://download.geonames.org/export/dump/cities500.zip
countries.txt https://download.geonames.org/export/dump/countryInfo.txt
rpki.json https://console.rpki-client.org/rpki.json
endings.json https://data.iana.org/TLD/v1/tlds.json
chrome.csv.gz $raw/zakird/crux-top-lists/main/data/global/current.csv.gz
government.csv $raw/cisagov/dotgov-data/main/current-full.csv
disposable.txt https://github.com/tn3w/iplore/releases/download/emails/disposable-domains-strict.txt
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
cloud-atlassian.json https://ip-ranges.atlassian.com/
cloud-fastly.json https://api.fastly.com/public-ip-list
cloud-telegram.txt https://core.telegram.org/resources/cidr.txt
cloud-cloudflare-v4.txt https://www.cloudflare.com/ips-v4
cloud-cloudflare-v6.txt https://www.cloudflare.com/ips-v6
relays.json https://onionoo.torproject.org/details?type=relay&running=true
abuse.json https://ip.tn3w.dev/downloads/abuse.json
crawlers.json https://ip.tn3w.dev/downloads/crawlers.json
LIST
[ -s cloud-github.json ] || gh api meta > cloud-github.json
fetch_ending_dates &
ending_dates=$!
fetch_azure
tar -xf atlas-sources.tar.zst
fetch_wikidata
fetch_subsidiaries
wait $ending_dates
