import { full, nameOf, words } from "./dom.js";
import { explain } from "./hints.js";
import { bits, blocklistNames, day, filterNames } from "./values.js";

const SECTIONS = [
  {
    id: "overview",
    title: "Overview",
    fields: ["description", "purpose", "service", "asn", "handle", "long_name",
      "operator", "company", "provider", "user_type", "category",
      "operator_category", "flags",
      "first", "last", "addresses", "anycast_addresses", "named_addresses", "users",
      "country_share_percent", "world_share_percent", "mobile_code", "members",
      "members_with_ipv6", "capacity_mbps", "networks", "asns", "companies", "ranges",
      "rank", "rank_tranco", "rank_umbrella", "rank_majestic", "rank_common_crawl",
      "rank_chrome",
      "referring_networks", "ending", "website", "also_known_as", "probes",
      "technical_operator", "signed_websites", "status_page"],
    shares: ["user_types", "member_categories"],
    lists: ["services", "members", "member_countries"],
  },
  {
    id: "routing",
    title: "Routing",
    fields: ["block", "prefix", "origins", "rpki", "visibility", "exchange",
      "port_speed", "port_network", "prefixes_v4", "prefixes_v6", "tier", "cone",
      "policy", "traffic",
      "ratio", "scope", "type", "as_set", "looking_glass", "peering_website",
      "policy_page", "peeringdb"],
    shares: ["rpki", "irr"],
    lists: ["routes", "more_specific", "asns", "networks", "networks_by_users",
      "prefixes",
      "contested_prefixes", "invalid_prefixes", "upstreams",
      "authorised_upstreams", "customers", "peers",
      "exchanges", "facilities"],
  },
  {
    id: "registration",
    title: "Registration",
    fields: ["registrar", "holder", "registry", "registered", "changed", "expires",
      "year", "registered_country", "status"],
    lists: ["registered", "registered_inside", "transfers", "transfers_inside", "clouds",
      "clouds_inside", "ranges"],
  },
  {
    id: "reputation",
    title: "Reputation",
    fields: ["security_filters", "blocked_by", "not_blocked_by", "look_up_at",
      "live_blocklists", "listed_by", "not_listed_by",
      "address_risk", "network_risk", "risk", "risky_addresses", "threat", "reports",
      "last_seen_days", "evidence", "tor_relays", "abuse_email"],
    shares: ["threats", "services"],
    lists: ["relays", "observed"],
  },
  {
    id: "hosting",
    title: "Hosting",
    fields: ["websites"],
    lists: ["addresses", "websites", "block_websites", "nearby_websites",
      "website_endings"],
  },
  {
    id: "dns",
    title: "DNS and mail",
    fields: ["ptr", "host_count", "name_server_for", "mail_server_for", "report_action",
      "report_readers", "senders", "certificate_issuers", "is_signed", "aliases",
      "sender_policy",
      "reverse_addresses", "reverse_ranges", "reverse_file"],
    lists: ["name_servers", "mail_servers", "dns_users", "mail_users", "sender_users",
      "report_users", "issuer_users", "website_dns", "website_mail", "hosts", "names",
      "reverse_domains", "reverse_hosts", "reverse"],
  },
  {
    id: "company",
    title: "Company",
    fields: ["organisation", "parent", "owner", "subsidiary", "industry", "founded",
      "founder", "chief_executive", "employees", "legal_form", "stock_exchange", "ticker",
      "isin", "lei", "wikidata", "headquarters", "postal_address", "operator_country",
      "since"],
    lists: ["siblings", "companies"],
  },
  {
    id: "location",
    title: "Location",
    fields: ["code", "country", "region", "region_code", "city", "district", "postal",
      "metro",
      "position", "confidence", "timezone", "population", "capital", "continent",
      "square_kilometers", "internet_users", "addresses_per_person", "currency",
      "calling_code", "languages", "eu", "top_level_domain"],
    lists: ["countries", "cities"],
  },
  {
    id: "neighbours",
    title: "Neighbours",
    lists: ["nearby", "neighbours", "same_operator", "same_name", "used_together",
      "same_purpose"],
  },
];

const LABELS = {
  abuse_email: "Report abuse to", address_risk: "Risk of the address",
  also_known_as: "Also known as",
  addresses: "Addresses", as_set: "AS set",
  asn: "Network", asns: "Networks",
  authorised_upstreams: "Authorised upstreams", block: "Announced block",
  block_websites: "Websites",
  blocked_by: "Blocked by",
  capacity_mbps: "Capacity", clouds: "Cloud ranges",
  changed: "Last change", clouds_inside: "Cloud ranges inside",
  cone: "Networks behind it",
  country_share_percent: "Share of the country's users", dns_users: "Uses its DNS",
  eu: "In the European Union", facilities: "Data centres", hosts: "Host names",
  handle: "Short name", first: "First address", last: "Last address", isin: "ISIN",
  irr: "Route registry", is_signed: "Signed with DNSSEC",
  issuer_users: "Lets it issue certificates", last_seen_days: "Last reported",
  lei: "LEI", listed_by: "Listed by", live_blocklists: "Blocklists of others",
  long_name: "Full name", mail_server_for: "Mail server for websites",
  mail_users: "Uses its mail", more_specific: "Announced inside",
  name_server_for: "Name server for websites",
  network_risk: "Risk of the network", names: "Reverse names",
  nearby_websites: "Websites nearby", observed: "Seen by our sensors",
  peering_website: "Peering website", peeringdb: "PeeringDB",
  port_network: "Port of", probes: "RIPE Atlas probes", ptr: "Reverse name",
  prefix: "Size of the block", prefixes: "Address blocks", prefixes_v4: "IPv4 blocks",
  prefixes_v6: "IPv6 blocks", ranges: "Ranges", rank: "Popularity",
  rank_chrome: "Chrome", rank_common_crawl: "Common Crawl", rank_majestic: "Majestic",
  rank_tranco: "Tranco",
  rank_umbrella: "Cisco Umbrella", region_code: "Region code", registered: "Registered",
  registered_country: "Registered in", registered_inside: "Registered inside",
  relays: "Tor relays", report_action: "Forged mail", report_users: "Sends it reports",
  reverse: "Addresses named after it", reverse_addresses: "Addresses named after it",
  reverse_file: "All of them", reverse_hosts: "Host names",
  reverse_ranges: "Ranges named after it", rpki: "RPKI", senders: "May send its mail",
  sender_users: "Lets it send mail", same_name: "Same name, other ending",
  services: "Services", siblings: "Networks of the same company",
  subsidiary: "Subsidiaries", transfers_inside: "Transfers inside", tier: "Tier",
  timezone: "Time zone",
  user_types: "Use of addresses", visibility: "Seen by",
  website_dns: "DNS of its websites",
  website_endings: "Endings of its websites", website_mail: "Mail of its websites",
  world_share_percent: "Share of the world's users", year: "Given out",
};
const SAME_TEXT = {
  block: "prefix", block_websites: "websites",
  operator_category: "category", operator_country: "country", organisation: "company",
  peering_website: "website", port_network: "port", port_speed: "port", position: "lat",
  rank_chrome: "chrome", rank_common_crawl: "common_crawl", rank_majestic: "majestic",
  rank_tranco: "tranco",
  rank_umbrella: "umbrella", region_code: "iso", registered_country: "country",
  reverse_addresses: "reverse", reverse_ranges: "ranges", stock_exchange: "exchange",
};
const SHARES = ["user_types", "member_categories", "threats", "services", "rpki", "irr"];
const MOVED = {
  domain: { registration: ["abuse_email"] }, tld: { overview: ["type"] },
};
const HIDDEN = ["name", "categories", "geonames_id", "is_asked_now"];

const MAPS = {
  ip: [["Port of", "port_network"], ["Port at", "exchange"],
    ["Announced in", "block"], ["Network of", "asn"], ["Registered to", "holder"],
    ["Located in", "place"], ["Run by", "provider"], ["Named", "ptr"],
    ["Serves", "websites", 3]],
  network: [["Announced by", "origins", 2], ["Registered to", "holder"],
    ["Part of", "covering"], ["Starts in", "place"], ["Splits into", "more_specific", 2],
    ["Serves", "websites", 3]],
  asn: [["Belongs to", "company"], ["Upstream", "upstreams", 2],
    ["Customer", "customers"],
    ["Peers at", "exchanges"], ["Most addresses in", "cities"], ["Announces", "prefixes"],
    ["Hosts", "websites", 2]],
  company: [["Runs", "asns", 3], ["Holds", "registered", 2], ["Hosts", "websites", 2],
    ["Present in", "facilities"], ["Most addresses in", "countries"]],
  domain: [["Hosted by", "host"], ["Served from", "addresses"],
    ["Name server", "name_servers"], ["Mail server", "mail_servers"],
    ["Proved itself to", "services", 2], ["Serves names of", "dns_users", 2],
    ["Takes mail of", "mail_users"], ["Same name", "other_names"]],
  country: [["Largest network", "networks", 3], ["City", "cities", 2],
    ["Exchange", "exchanges"], ["Hosts", "websites", 2], ["Neighbour", "neighbours"]],
  city: [["In", "country"], ["Largest network", "networks", 3],
    ["Data centre", "facilities", 2], ["Exchange", "exchanges"], ["Nearby", "nearby", 2]],
  exchange: [["In", "country"], ["Member", "members", 5], ["Housed in", "facilities", 2]],
  facility: [["In", "country"], ["Present", "networks", 4], ["Exchange", "exchanges", 2],
    ["Nearby", "nearby", 2]],
  provider: [["Runs on", "networks", 4], ["Uses", "ranges", 2],
    ["Located in", "countries", 2]],
  tld: [["Ending of", "country"], ["Website", "websites", 4],
    ["Hosted by", "networks", 2],
    ["DNS by", "website_dns"], ["Mail by", "website_mail"]],
  service: [["Used by", "websites", 4], ["Often with", "used_together", 3],
    ["Like", "same_purpose", 2]],
  category: [["Network", "networks", 3], ["Company", "companies", 2],
    ["Website", "websites", 2], ["Country", "countries", 2]],
};
const LINES = {
  ip: ["port_network", "exchange", "place", "asn"], network: ["origins", "place"],
  asn: ["company"],
  domain: ["host", "ending"], city: ["country"], exchange: ["country"],
  facility: ["country"], tld: ["country"],
};

const joined = (...parts) => parts.flat().filter(Boolean).join(", ");
const domain = (id) => ({ kind: "domain", id });
const address = (id) => ({ kind: "ip", id });
const isGiven = (value) => value != null && value !== "" && value.length !== 0;
const isSum = (value) => value?.constructor === Object && !value.kind;

function prefixed(prefix, values) {
  const entries = Object.entries(values ?? {});
  return Object.fromEntries(entries.map(([key, value]) => [prefix + key, value]));
}

function rangeLink(range) {
  if (!range.includes("/")) return { ...address(range.split(" - ")[0]), name: range };
  const [start, length] = range.split("/");
  const isOne = length === (start.includes(":") ? "128" : "32");
  return isOne ? address(start) : { kind: "network", id: range };
}

function originText({ rpki, irr, visibility }) {
  const registry = irr && irr !== "unknown" && `route registry ${irr}`;
  return joined(`RPKI ${rpki}`, registry, `seen by ${visibility}%`);
}

function routeItem(route) {
  const { prefix, addresses, origins = [], named_addresses: named, summary } = route;
  const risky = summary?.risky_addresses;
  return {
    kind: "network",
    id: prefix,
    count: addresses,
    via: [...origins.map((origin) => origin.network), ...route.cities ?? [],
      ...route.reverse_domains ?? []],
    note: joined([...new Set(origins.map(originText))], named && `${full(named)} named`,
      risky && `${full(risky)} risky`),
  };
}

function registeredItem(entry) {
  const { range, name, description, status, created, registry, company } = entry;
  const { country, abuse_email: contact, geofeed } = entry;
  const since = created && !created.startsWith("1970") && `since ${created}`;
  return {
    ...rangeLink(range),
    via: [company],
    note: joined(name, description),
    lines: [joined(words(status), registry, country, since),
      contact && `Report abuse to ${contact}`, geofeed && `Geofeed ${geofeed}`],
  };
}

function transferText(transfer) {
  const { date, from, to, from_registry: before, to_registry: after } = transfer;
  const registries = before === after ? before : `${before} to ${after}`;
  return {
    note: `${date} ${from || "unknown"} to ${to || "unknown"}`,
    lines: [joined(transfer.is_merger ? "Merger" : "Transfer", registries)],
  };
}

const perFact = (describe) => ({ range, facts }) =>
  facts.map((fact) => ({ ...(range && rangeLink(range)), ...describe(fact) }));

const transferItems = perFact(transferText);
const cloudItems = perFact(({ provider, region, services }) => ({
  note: joined(provider, region),
  lines: [joined(services)],
}));
const relayItems = perFact((relay) => ({
  note: joined(relay.nickname, bits(relay.bytes_per_second)),
  lines: [joined(relay.flags), `Since ${relay.first_seen}, ${relay.platform}`,
    relay.fingerprint],
}));
const observedItems = perFact((seen) => ({
  note: joined(words(seen.role), `${full(seen.requests)} requests`),
  lines: [`${day(seen.first_seen)} to ${day(seen.last_seen)}` +
    (seen.robots_txt ? ", read robots.txt" : ""), ...(seen.user_agents ?? [])],
}));

function serverItem({ host, operator, addresses = [] }) {
  const networks = new Map(addresses.map(({ network }) => [network?.id, network]));
  return { ...domain(host), via: [operator, ...networks.values(), ...addresses] };
}

const serverUse = (host) => ({
  ...domain(host.host),
  note: joined(host.name_server_for && `DNS of ${full(host.name_server_for)} websites`,
    host.mail_server_for && `mail of ${full(host.mail_server_for)} websites`),
});

const CONVERSIONS = {
  routes: routeItem,
  more_specific: routeItem,
  registered: registeredItem,
  registered_inside: registeredItem,
  transfers: transferItems,
  transfers_inside: transferItems,
  clouds: cloudItems,
  clouds_inside: cloudItems,
  relays: relayItems,
  observed: observedItems,
  name_servers: serverItem,
  mail_servers: serverItem,
  hosts: serverUse,
  names: ([ip, name]) => ({ ...address(ip), via: [domain(name)] }),
  reverse_hosts: ([ip, name]) => ({ ...domain(name), via: [address(ip)] }),
};

function asLink({ network, address: ip, ...item }) {
  const cone = item.note?.match(/^cone (\d+)$/)?.[1];
  return {
    ...item,
    note: cone ? `${full(cone)} networks behind it` : item.note?.replace("rpki", "RPKI"),
    via: [network, ip && address(ip)],
  };
}

function listOf(kind, key, value, origin) {
  if (!value) return null;
  const entries = Array.isArray(value) ? value : value.items;
  const isRaw = !entries[0]?.kind || Array.isArray(entries[0]);
  const convert = isRaw && CONVERSIONS[key] ? CONVERSIONS[key] : asLink;
  const total = value.total ?? entries.length;
  return {
    total,
    reachable: origin ? value.listed ?? total : entries.length,
    items: entries.flatMap(convert),
    source: origin && `${origin}/${key}`,
    convert,
  };
}

function placeFacts(place) {
  const { city, region, country } = place ?? {};
  const isLocated = place?.lat != null && place.lon != null;
  return {
    country: country?.code && { kind: "country", id: country.code, name: country.name },
    region: region?.name,
    region_code: region?.iso,
    city: city && { kind: "city", id: String(city.geonames_id), name: city.name },
    district: city?.district,
    postal: city?.postal,
    metro: city?.metro,
    timezone: city?.timezone,
    population: city?.population,
    position: isLocated
      ? { latitude: place.lat, longitude: place.lon, accuracy: place.accuracy }
      : null,
    confidence: place?.confidence,
    continent: country?.continent,
    currency: country?.currency,
    calling_code: country?.calling_code,
    languages: country?.languages,
    eu: country?.eu,
  };
}

function operatorFacts(network) {
  const { operator } = network ?? {};
  if (!network) return {};
  return {
    asn: network.asn &&
      { kind: "asn", id: String(network.asn), name: operator?.company ?? "" },
    handle: network.handle,
    prefix: network.prefix,
    rpki: network.rpki && words(network.rpki),
    registry: network.rir,
    registered_country: network.country,
    year: network.year,
    users: network.users,
    mobile_code: network.mobile_code,
    network_risk: network.risk,
    operator_category: operator?.category,
    website: operator?.website,
    postal_address: operator?.address,
    operator_country: operator?.country,
    abuse_email: operator?.abuse_email,
    since: operator?.since,
    tier: operator?.tier,
    cone: operator?.cone,
  };
}

function abuseFacts(abuse) {
  const { provider, risk, ...facts } = abuse ?? {};
  const link = provider && { kind: "provider", id: provider };
  return { ...facts, address_risk: risk, provider: link };
}

function blockFacts(route) {
  const origins = route?.origins ?? [];
  return {
    block: route && { kind: "network", id: route.prefix },
    origins: origins.map((origin) => origin.network),
    visibility: origins[0]?.visibility,
    named_addresses: route?.named_addresses,
    ...route?.summary,
  };
}

const OF_ROUTING = ["asn", "handle", "operator_category", "users", "mobile_code",
  "website", "network_risk", "abuse_email", "postal_address", "operator_country",
  "since"];
const IN_BLOCK = ["anycast_addresses", "block_websites", "cities", "named_addresses",
  "reverse_domains", "risky_addresses", "services", "threats", "user_types"];

function blockTitles(prefix) {
  return Object.fromEntries(IN_BLOCK.map((key) =>
    [key, `${labelOf(key)} in ${prefix}`]));
}

const holderOf = (registered) => registered?.find((entry) => entry.company)?.company;

function ipPage(id, data) {
  const { place, network, abuse, server, port, special, routes = [], ...others } = data;
  const { address_risk, network_risk, detection, ...lists } = others;
  const [route] = routes;
  const located = placeFacts(place);
  const { origins, ...block } = blockFacts(route);
  const { hosts, ...uses } = server ?? {};
  const facts = {
    ...operatorFacts(network), ...located, ...abuseFacts(abuse), ...block, ...uses,
    exchange: port?.exchange,
    port_speed: port?.exchange?.note,
    port_network: port?.network,
    ptr: lists.ptr?.map(domain),
    websites: lists.websites?.total,
    ...listed(detection),
  };
  facts.asn ??= origins[0];
  const contact = lists.registered?.find((entry) => entry.abuse_email);
  if (contact) facts.abuse_email = contact.abuse_email;

  return {
    facts: origins.length > 1 ? { ...facts, origins } : facts,
    lists: {
      ...lists, routes, hosts, cities: route?.cities,
      reverse_domains: route?.reverse_domains,
      block_websites: route?.websites,
    },
    categories: lists.categories,
    about: special && `Reserved for a special use in ${special.network} ` +
      `(${special.reference}), so it belongs to nobody on the internet.`,
    moved: port ? { routing: OF_ROUTING } : {},
    titles: { exchange: "Port at", ...(port && { asn: "Network in routing data" }),
      ...(route && blockTitles(route.prefix)) },
    extra: {
      ...(port && { asn: [] }),
      holder: holderOf(lists.registered),
      place: located.city || located.country,
    },
  };
}

function networkPage(id, data) {
  const { prefix, last, addresses, first_address: start, routes = [], ...lists } = data;
  const [route] = routes;
  const isAnnounced = route?.prefix === prefix;
  const { asn, ...located } = {
    ...operatorFacts(start?.network), ...placeFacts(start?.place),
  };
  const { user_type: use, provider } = abuseFacts(start?.abuse);
  const first = address(prefix.split("/")[0]);
  const covering = routes.filter((other) => other.prefix !== prefix);
  const isGrid = prefix.endsWith("/24") && !prefix.includes(":");

  return {
    title: prefix,
    facts: {
      ...located, ...blockFacts(route), user_type: use, provider, first,
      addresses, last: address(last), websites: lists.websites?.total,
    },
    lists: {
      ...lists, routes, cities: route?.cities, reverse_domains: route?.reverse_domains,
      block_websites: isAnnounced ? null : route?.websites,
    },
    about: isAnnounced ? "" : "Not announced as this block.",
    sectionTitles: { location: `Location of ${first.id}` },
    titles: {
      prefix: `Announced prefix of ${first.id}`,
      ...(route && !isAnnounced && blockTitles(route.prefix)),
    },
    grid: isGrid && { start: first.id, names: lists.names ?? [] },
    extra: {
      holder: holderOf(lists.registered),
      place: located.city || located.country,
      covering: covering.map(routeItem),
    },
  };
}

function aboutEntity(kind, id, facts) {
  if (facts.is_asked_now) return "Not in the weekly data, so DNS was asked just now.";
  if (kind !== "category") return "";
  return explain("categories", id) || "Companies in this industry, from Wikidata.";
}

function listed(detection) {
  const { listed: count, checked, blocklists = [] } = detection ?? {};
  return {
    live_blocklists: checked && { listed: count, checked },
    listed_by: blocklistNames(blocklists, true),
    not_listed_by: blocklistNames(blocklists, false),
  };
}

function detected(detection, host) {
  const { blocked, checked, filters = [] } = detection ?? {};
  return {
    security_filters: checked && { blocked, checked },
    blocked_by: filterNames(filters, true),
    not_blocked_by: filterNames(filters, false),
    look_up_at: host,
  };
}

function entityPage(id, { kind, facts: given, lists, registration, detection }) {
  const { peering, reverse, ranks, latitude, longitude, ...others } = given;
  const { exchange, transfers, name_servers, mail_servers, ...facts } = others;
  const services = Array.isArray(facts.services) ? facts.services : null;
  const networks = Array.isArray(facts.networks) ? facts.networks : null;
  const { website, ...connection } = peering ?? {};
  const named = kind === "domain" ? { ranges: null, reverse: lists.ranges } : {};
  const hosts = lists.addresses?.items?.map((item) => item.network);

  return {
    title: facts.name ?? id,
    facts: {
      ...facts,
      ...registration,
      ...(kind === "domain" && detected(detection, id)),
      services: services ? null : facts.services,
      networks: networks ? null : facts.networks,
      ...connection,
      ...prefixed("rank_", ranks),
      peering_website: website,
      stock_exchange: exchange,
      position: latitude == null ? null : { latitude, longitude },
      reverse_addresses: reverse?.addresses,
      reverse_ranges: reverse?.ranges,
      reverse_file: reverse && `/api/domain/${encodeURIComponent(id)}/addresses.txt`,
    },
    lists: {
      ...lists, ...(networks && { networks }), ...named, services,
      name_servers, mail_servers,
      reverse_hosts: reverse?.hosts,
      ...(transfers && { transfers: [{ range: null, facts: transfers }] }),
    },
    categories: facts.categories,
    titles: {
      ...(kind === "asn" && { asn: "Number" }),
      ...(networks && { networks: "Networks of its owner" }),
    },
    moved: MOVED[kind],
    about: aboutEntity(kind, id, facts),
    extra: {
      host: hosts?.find(Boolean),
      other_names: lists.same_name?.items?.filter((other) => other.id !== id),
    },
  };
}

function textOf(key, isList) {
  const id = SAME_TEXT[key] ?? key;
  const [first, second] = isList ? ["lists", "fields"] : ["fields", "lists"];
  return explain(first, id) || explain(second, id);
}

function sectionsOf({ kind, id, facts, lists, titles, sectionTitles = {}, moved = {} }) {
  const origin = kind === "network" ? null : `/api/${kind}/${encodeURIComponent(id)}`;
  const titleOf = (key) => titles[key] ?? labelOf(key);
  const isListed = (key) => key === "websites" &&
    (!facts.websites || lists.websites?.items?.length > 0);
  const isShown = (key) => isGiven(facts[key]) && !isShare(key) && !isListed(key);
  const isShare = (key) => isSum(facts[key]) && SHARES.includes(key);
  const known = SECTIONS.flatMap(({ fields = [] }) => fields);
  const unknown = Object.keys(facts).filter((key) =>
    !known.includes(key) && !HIDDEN.includes(key) && !isSum(facts[key]));
  const knownLists = SECTIONS.flatMap((section) => section.lists);
  const others = Object.keys(lists).filter((key) =>
    !knownLists.includes(key) && !known.includes(key) && !HIDDEN.includes(key));

  return SECTIONS.map((section, index) => {
    const elsewhere = Object.entries(moved).filter(([to]) => to !== section.id);
    const away = elsewhere.flatMap(([, keys]) => keys);
    const own = [...section.fields ?? [], ...moved[section.id] ?? []];
    const fields = [...own, ...(index ? [] : unknown)]
      .filter((key) => !away.includes(key));
    const names = [...section.lists, ...(index ? [] : others)];
    return {
      ...section,
      title: sectionTitles[section.id] ?? section.title,
      facts: fields.filter(isShown).map((key) => (
        { key, label: titleOf(key), text: textOf(key), value: facts[key] })),
      shares: (section.shares ?? []).filter(isShare).map((key) => (
        { title: titleOf(key), text: textOf(key), counts: facts[key] })),
      lists: names.map((key) => {
        const isPaged = origin && (kind !== "ip" || key === "websites") &&
          !Array.isArray(lists[key]);
        const found = listOf(kind, key, lists[key], isPaged && origin);
        return found?.items.length && {
          ...found,
          title: titleOf(key),
          text: textOf(key, true),
          whole: key === "website_endings" && facts.websites,
        };
      }).filter(Boolean),
    };
  });
}

function pointsOf(kind, { facts, lists }) {
  const listed = ["cities", "facilities", "nearby"].flatMap((key) =>
    (Array.isArray(lists[key]) ? lists[key] : lists[key]?.items) ?? []);
  const points = kind === "ip" ? [] : listed.filter((link) => link.position)
    .map(({ position: [latitude, longitude], ...link }) => (
      { at: [longitude, latitude], link }));
  const { position } = facts;
  const isOwn = position && (kind !== "network" || !points.length);
  const own = isOwn && { at: [position.longitude, position.latitude],
    accuracy: position.accuracy };
  return own ? [own, ...points] : points;
}

export function describe({ kind, id }, data) {
  const build = { ip: ipPage, network: networkPage }[kind] ?? entityPage;
  const page = { title: id, titles: {}, ...build(data.id ?? id, data) };
  const { facts, lists, extra } = page;
  const pick = (key, count = 1) => {
    const found = extra[key] || (facts[key]?.kind || facts[key]?.[0]?.kind
      ? facts[key] : listOf(kind, key, lists[key])?.items);
    return [found ?? []].flat().filter((link) => link?.kind).slice(0, count);
  };
  const number = (link) => (kind === "company" && link.kind === "asn"
    ? { ...link, name: `AS${link.id}` } : link);

  return {
    ...page,
    title: kind === "category" ? nameOf({ kind, id, name: page.title }) : page.title,
    line: (LINES[kind] ?? []).flatMap((key) => pick(key)),
    map: MAPS[kind].flatMap(([relation, key, count]) =>
      pick(key, count).map((link) => ({ relation, link: number(link) }))),
    points: pointsOf(kind, page),
    sections: sectionsOf({ kind, id: data.id ?? id, ...page }),
  };
}

export function overviewList(key, value) {
  return {
    ...listOf("overview", key, value, "/api/overview/all"),
    title: labelOf(key),
    text: textOf(key, true),
  };
}

export const labelOf = (key) => LABELS[key] ?? words(key);
export const fieldText = (key) => textOf(key);
