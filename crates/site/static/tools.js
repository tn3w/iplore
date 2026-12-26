// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

import {
  ask, copy, element, entity, full, nameOf, outside, withFormat, withQuery, words,
} from "./dom.js";
import { explain } from "./hints.js";
import { drawMap } from "./map.js";
import { labelOf } from "./pages.js";
import {
  checksOf, country, countryName, day, dayOf, filterNames, mail, megabytes,
} from "./values.js";
import { heading, inColumns, listBlock } from "./sections.js";

const MAP_ENTRIES = 12;
const MOST_IN_LINK = 50;
const MOST_LISTED = 500;
const MOST_COMPARED = 10;
const STRENGTHS = ["strong", "medium", "weak"];
const REPOSITORY = "https://github.com/tn3w/iplore";
const PACKAGES = [
  ["Python", "pip install iplore", "crates/bindings/python"],
  ["JavaScript", "npm install iplore-js", "crates/bindings/js"],
  ["Rust", "cargo add iplore", "crates/reader"],
  ["Go", "go get github.com/tn3w/iplore/go", "go"],
];

const EXAMPLES = {
  batch: "1.1.1.1\ngithub.com\nAS3320",
  shared: "github.com\ngitlab.com",
};

export const splitThings = (text) =>
  text.split(/[,\n]/).map((part) => part.trim()).filter(Boolean);

export function identify({ kind, id }) {
  return ["ip", "network", "domain"].includes(kind) ? id : `${kind}:${id}`;
}

function listForm(address, text, action, open) {
  const input = element("textarea", {
    name: "q", rows: Math.max(3, text.split("\n").length), value: text,
    placeholder: EXAMPLES[address], spellcheck: false,
    autocapitalize: "none", label: "Addresses, networks, domains, one per line",
  });
  const form = element("form", { className: "paste", action: `/${address}` }, input,
    element("button", { textContent: action }),
    element("a", {
      href: withQuery(`/${address}`, ...splitThings(EXAMPLES[address])),
      textContent: "Example",
    }));
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    const things = splitThings(input.value);
    if (things.length) open(withQuery(`/${address}`, ...things));
  });
  return form;
}

const link = (kind, id, name) => (id ? { kind, id: String(id), name } : null);

function summary({ query, kind, id, error, facts = {} }) {
  const origin = facts.origins?.[0]?.network;
  const network = kind === "ip"
    ? link("asn", facts.asn, facts.company) : facts.network ?? origin;
  return {
    Query: query,
    Result: error ? words(error) : { kind, id, name: facts.name },
    Network: network,
    City: facts.city,
    Country: facts.country,
    "Address risk": facts.address_risk,
    "Network risk": facts.network_risk,
    Service: facts.service && words(facts.service),
    Provider: facts.provider,
    Use: facts.user_type && words(facts.user_type),
    Threat: facts.threat && words(facts.threat),
    Rank: facts.rank,
    Addresses: facts.addresses,
    Websites: facts.websites,
    Categories: facts.categories?.map(words).join(", "),
  };
}

function display(column, value) {
  if (value == null) return "";
  if (value.kind) return entity(value);
  if (column === "Country") return country(value);
  return typeof value === "number" ? full(value) : value;
}

function plain(value) {
  if (value == null) return "";
  if (Array.isArray(value)) return value.map(plain).join("; ");
  if (value.kind) return value.name ? `${value.name} (${value.id})` : value.id;
  if (typeof value !== "object") return String(value);
  return Object.entries(value).map(([key, part]) => `${key}: ${plain(part)}`).join("; ");
}

function csvCell(value) {
  const text = plain(value);
  const safe = typeof value !== "number" && /^[=+\-@\t\r]/.test(text) ? `'${text}` : text;
  return `"${safe.replaceAll('"', '""')}"`;
}

function asCsv(results) {
  const keys = new Set(results.flatMap(({ facts }) => Object.keys(facts ?? {})));
  const names = ["query", "kind", "id", "error"];
  const lines = results.map(({ facts = {}, ...result }) => [
    ...names.map((name) => result[name]), ...[...keys].map((key) => facts[key]),
  ]);
  const table = [[...names, ...keys], ...lines];
  return table.map((line) => line.map(csvCell).join()).join("\n");
}

function tableOf(label, heads, body) {
  return element("div", { className: "table", tabIndex: 0, role: "region", label },
    element("table", {}, element("thead", {}, element("tr", {}, heads)), body));
}

const sortable = (value) =>
  (typeof value === "number" ? value : plain(value).toLowerCase());

function compare(left, right) {
  const [first, second] = [sortable(left), sortable(right)];
  if (first === "" || second === "") return (first === "") - (second === "");
  if (typeof first === "number") return first - second;
  return first.localeCompare(second, "en", { numeric: true });
}

function table(results) {
  const found = results.map(summary);
  const columns = Object.keys(found[0]).filter((column) =>
    found.some((line) => line[column] != null && line[column] !== ""));
  const body = element("tbody");
  const heads = columns.map((column) => {
    const button = element("button", { type: "button", textContent: column });
    button.onclick = () => sort(column);
    return element("th", { scope: "col" }, button);
  });

  function fill(lines) {
    body.replaceChildren(...lines.map((line) => element("tr", {}, columns.map((column) =>
      element("td", {}, display(column, line[column]))))));
  }

  function sort(column) {
    const head = heads[columns.indexOf(column)];
    const isRising = head.getAttribute("aria-sort") !== "ascending";
    heads.forEach((other) => other.removeAttribute("aria-sort"));
    head.setAttribute("aria-sort", isRising ? "ascending" : "descending");
    const sorted = found.toSorted((left, right) => compare(left[column], right[column]));
    fill(isRising ? sorted : sorted.reverse());
  }

  fill(found);
  return tableOf("Results", heads, body);
}

function askForAll(things) {
  if (things.length > MOST_IN_LINK) {
    return ask("/api/batch", { method: "POST", body: things.join("\n") });
  }
  return ask(withQuery("/api/batch", ...things));
}

export async function batchPage(query, open) {
  const things = splitThings(query);
  const results = things.length ? await askForAll(things.slice(0, MOST_LISTED)) : [];
  const title = results.length ? `${results.length} looked up` : "Look up a list";
  const button = element("button", { type: "button", textContent: "Copy as CSV" });
  button.onclick = () => copy(asCsv(results), "Table");
  const note = things.length > MOST_LISTED &&
    `The first ${MOST_LISTED} of ${things.length}.`;

  return {
    title,
    nodes: [
      element("div", { className: "hero ip" },
        heading({
          kind: "ip", title, lead: `Up to ${MOST_LISTED} at once`, about: note,
        })),
      results.length > 0 && table(results),
      results.length > 0 && element("p", { className: "actions" }, button),
      listForm("batch", things.join("\n"), "Look up", open),
    ],
  };
}

function foundText({ shared_by: sharedBy }, things) {
  return sharedBy.map(({ thing, found_in: places }) =>
    `${nameOf(things[thing])}: ${places.map(labelOf).join(", ")}`);
}

function sharedList([strength, items], things) {
  const rows = items.map(({ used_by: usedBy, ...link }) => {
    const { shared_by: sharedBy } = link;
    const relation = relationText(link) || "Connected directly";
    const item = {
      ...link, note: [relation, usedBy && `used by ${full(usedBy)}`]
        .filter(Boolean).join(", "),
    };
    const places = new Set(sharedBy.map(({ found_in: found }) => found.join()));
    if (places.size > 1) return { ...item, lines: foundText(item, things) };
    const isSharedByAll = sharedBy.length === things.length;
    const names = sharedBy.map(({ thing }) => nameOf(things[thing])).join(", ");
    return { ...item, lines: isSharedByAll ? [] : [names] };
  });
  return listBlock({ title: `${words(strength)} connections`,
    text: explain("strengths", strength), total: rows.length, reachable: rows.length,
    items: rows });
}

function relationText({ shared_by: sharedBy }) {
  const places = sharedBy.flatMap(({ found_in: found }) => found);
  return [...new Set(places.filter((place) => place !== "itself").map(labelOf))]
    .slice(0, 2).join(", ");
}

export async function sharedPage(query, open) {
  const asked = splitThings(query).slice(0, MOST_COMPARED);
  const given = asked.length > 1 ? await ask(withQuery("/api/shared", ...asked)) : null;
  const unknown = given?.unknown && `Not recognized: ${given.unknown.join(", ")}.`;
  const things = given?.things ?? [];
  const items = given?.items ?? [];
  const title = things.length > 1
    ? `${given.total ? full(given.total) : "Nothing"} in common` : "What do they share?";
  const hero = element("div", { className: "hero asn" },
    heading({ kind: "asn", title, lead: "Compare 2 to 10 things", line: things,
      about: unknown ?? (things.length > 1 && !items.length &&
        "We know no network, server, company or service that links them.") }));
  const isComparable = things.length > 1 && items.length > 0;
  const named = items.filter(({ kind }) => kind !== "ip");
  const entries = (named.length ? named : items).slice(0, MAP_ENTRIES).map((item) => ({
    relation: relationText(item),
    link: item,
    from: item.shared_by.map(({ thing }) => thing),
  }));
  const drawing = isComparable && drawMap(things, entries);
  if (drawing) hero.append(drawing.figure);
  const groups = Object.groupBy(items, ({ strength }) => strength);
  const lists = STRENGTHS.filter((strength) => groups[strength])
    .map((strength) => sharedList([strength, groups[strength]], things));

  return {
    title,
    stop: drawing?.stop,
    nodes: [
      hero,
      lists.length > 0 && element("div", { className: "lists" }, inColumns(lists)),
      given?.total > items.length && element("p", {
        className: "end",
        textContent: `The first ${items.length} of ${full(given.total)}`,
      }),
      lists.length > 0 && element("a", {
        className: "csv", href: withFormat(withQuery("/api/shared", ...asked)),
        download: "shared.csv", textContent: "CSV",
      }),
      listForm("shared", asked.join("\n"), "Compare", open),
    ],
  };
}

const ROLES = {
  platform: "Platform", hosting: "Host", registrar: "Registrar", registry: "Registry",
  dns: "DNS", mail: "Mail", blocklist: "Blocklist",
  filters: "Security filters", check: "Look it up",
};
const ZONES = {
  AT: "Europe/Vienna", AU: "Australia/", CH: "Europe/Zurich", DE: "Europe/Berlin",
  EE: "Europe/Tallinn", ES: "Europe/Madrid Atlantic/Canary Africa/Ceuta",
  FI: "Europe/Helsinki", FR: "Europe/Paris", GB: "Europe/London",
  HK: "Asia/Hong_Kong", IN: "Asia/Kolkata Asia/Calcutta", IT: "Europe/Rome",
  JP: "Asia/Tokyo", KR: "Asia/Seoul", LU: "Europe/Luxembourg", LV: "Europe/Riga",
  NL: "Europe/Amsterdam", NZ: "Pacific/Auckland Pacific/Chatham", PL: "Europe/Warsaw",
  SE: "Europe/Stockholm", SG: "Asia/Singapore", TR: "Europe/Istanbul",
  TW: "Asia/Taipei", UA: "Europe/Kyiv Europe/Kiev",
  BR: "America/Sao_Paulo America/Bahia America/Fortaleza America/Recife " +
    "America/Manaus America/Belem America/Cuiaba America/Campo_Grande " +
    "America/Porto_Velho America/Rio_Branco America/Maceio America/Araguaina " +
    "America/Boa_Vista America/Santarem America/Noronha America/Eirunepe",
  CA: "America/Toronto America/Vancouver America/Edmonton America/Winnipeg " +
    "America/Halifax America/St_Johns America/Regina America/Moncton " +
    "America/Whitehorse America/Yellowknife America/Iqaluit America/Glace_Bay",
  US: "America/New_York America/Chicago America/Denver America/Los_Angeles " +
    "America/Phoenix America/Detroit America/Anchorage America/Boise America/Juneau " +
    "America/Indiana/ America/Indianapolis America/Kentucky/ America/Louisville " +
    "America/North_Dakota/ Pacific/Honolulu",
};

function isHome(country) {
  const { timeZone } = Intl.DateTimeFormat().resolvedOptions();
  return (ZONES[country] ?? "").split(" ").some((zone) => zone && (
    zone.endsWith("/") ? timeZone.startsWith(zone) : timeZone === zone));
}

function contactRow(contact) {
  const { name, roles = [], url, email, note } = contact;
  const filled = contact.is_filled && "Open with the address filled in";
  const registry = contact.is_unknown && "Open page of the registry";
  const open = contact.action || filled || registry || "Open report page";
  const links = [url && outside(open, url), email && mail(email)];
  const lines = [
    note, !url && !email && !contact.isResult && "No contact known",
    contact.is_standard_address && "Standard mailbox for abuse, not confirmed",
  ];
  const tag = contact.country ? countryName(contact.country)
    : roles.map((role) => ROLES[role]).join(", ");
  return element("li", {},
    tag && element("small", { className: "tag", textContent: tag }),
    element("b", { textContent: name }),
    element("span", { className: "via" }, links),
    lines.filter(Boolean).map((textContent) =>
      element("span", { className: "note", textContent })));
}

function contactSection(title, about, contacts, layout = "columns") {
  if (!contacts.length) return null;
  return element("section", { className: "contacts" },
    element("h2", {}, title, element("small", { textContent: about })),
    element("ul", { className: `rows ${layout}` }, contacts.map(contactRow)));
}

function reportForm(text, open) {
  const input = element("input", {
    name: "q", value: text, placeholder: "https://example.com/login", spellcheck: false,
    autocapitalize: "none", autocomplete: "off", label: "Web address, domain or IP",
  });
  const form = element("form", { className: "paste", action: "/report" }, input,
    element("button", { textContent: "Find contacts" }));
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    if (input.value.trim()) open(reportAddress(input.value.trim()));
  });
  return form;
}

async function contactsFor(query) {
  const found = await ask(withQuery("/api/report", query));
  const blocklists = Object.groupBy(found.blocklists, (blocklist) =>
    (blocklist.is_important ? "main" : "other"));
  const authorities = Object.groupBy(found.authorities, (authority) =>
    (isHome(authority.country) ? "main" : "other"));
  const main = blocklists.main.map((blocklist) => (
    { ...blocklist, roles: ["blocklist"] }));
  return {
    ...found,
    contacts: [...main, ...found.providers, ...authorities.main ?? []],
    blocklists: blocklists.other,
    authorities: authorities.other,
  };
}

function filterContact(detection) {
  const { blocked, checked, filters = [] } = detection ?? {};
  const blockers = filterNames(filters, true);
  const others = filterNames(filters, false);
  const notes = [blockers.length > 0 && `Blocked by ${blockers.join(", ")}`,
    others.length > 0 && `Not blocked by ${others.join(", ")}`];
  return {
    roles: ["filters"],
    name: checked ? `${blocked} of ${checked} block it` : "No answer",
    note: notes.filter(Boolean).join(". "), isResult: true,
    ...(blockers.join().includes("Google") && {
      url: "https://developers.google.com/safe-browsing/v4/advisory",
      action: "Advisory provided by Google",
    }),
  };
}

function detectionSection({ host, domain, detection }) {
  if (!domain) return null;
  const checks = checksOf(host).map((check) => (
    { ...check, roles: ["check"], action: "Open result" }));
  return contactSection("Is it known as harmful?", "New phishing is often not listed yet",
    [filterContact(detection), ...checks], "main");
}

export async function reportPage(query, open) {
  const found = query && await contactsFor(query).catch((error) => (
    { host: "No result", about: `${words(error.message)}.` }));
  const { host, address, domain, addresses = [] } = found || {};
  const networks = new Map(addresses.filter(({ network }) => network)
    .map(({ network }) => [network.id, network]));
  const title = host ?? "Report a website";
  const button = element("button", { type: "button", textContent: "Copy address" });
  button.onclick = () => copy(address, "Address");
  const line = [domain && { kind: "domain", id: domain }, ...networks.values()];

  return {
    title,
    nodes: [
      element("div", { className: "hero ip" }, heading({
        kind: "ip", title, lead: "Where to report phishing, scams and malware",
        line: line.filter(Boolean), about: found?.about,
        labels: address && element("p", { className: "reported" },
          element("code", { textContent: address }), button),
      })),
      reportForm(query, open),
      contactSection("Report it here",
        "Blocklists warn visitors, the others can take it down",
        found?.contacts ?? [], "main"),
      found && detectionSection(found),
      contactSection("Other blocklists", "Antivirus, firewalls and mail",
        found?.blocklists ?? []),
      contactSection("Other authorities", "Related countries first",
        found?.authorities ?? []),
    ],
  };
}

const EXACTNESS = {
  with_coordinates_percent: "With coordinates",
  within_accuracy_percent: "Of these inside the stated radius",
  median_error_km: "Typical error", error_km_of_90_percent: "Error of 9 in 10",
};

const COMPARED = {
  right_country_percent: "Right country", within_50_km_percent: "Right within 50 km",
  right_city_percent: "Right city",
};

const DATABASES = {
  iplore: "iplore", maxmind_geolite: "MaxMind GeoLite", dbip_lite: "DB-IP Lite",
  ipinfo_lite: "IPinfo Lite",
};

const FREE_OFFERS = [
  ["", "iplore", ["MaxMind GeoLite", "https://www.maxmind.com/en/geolite"],
    ["DB-IP Lite", "https://db-ip.com/db/lite.php"],
    ["IPinfo Lite", "https://ipinfo.io/lite"],
    ["ip-api", "https://ip-api.com/docs/legal"],
    ["ipapi.is", "https://ipapi.is/pricing.html"]],
  ["Country and network", "Yes", "Yes", "Yes", "Yes", "Yes", "Yes"],
  ["City", "Yes", "Yes", "Yes", "No", "Yes", "Yes"],
  ["VPN, proxy, Tor", "Yes", "No", "No", "No", "Yes, as one", "Yes"],
  ["Attackers and risk", "Yes", "No", "No", "No", "No", "Yes"],
  ["Whole database to download", "Yes", "Yes", "Yes", "Yes", "No", "Paid"],
  ["Commercial use", "Yes", "Yes", "Yes", "Yes", "Paid", "Yes"],
  ["Without an account", "Yes", "No", "Yes", "No", "Yes", "30 a day"],
  ["Requests to the API", "1,000 in 10 seconds", "1,000 a day", "–",
    "Unlimited", "45 a minute", "1,000 a day"],
  ["New data", "4 times a day", "Twice a week", "Monthly", "Daily", "–", "–"],
];

function plainTable(label, heads, lines) {
  const cells = (tag, values) => values.map((value) => element(tag, {}, value ?? ""));
  const rows = lines.map((line) => element("tr", {}, cells("td", line)));
  return tableOf(label, cells("th", heads), element("tbody", {}, rows));
}

function offersSection() {
  const [heads, ...lines] = FREE_OFFERS;
  const linked = heads.map((head) => (Array.isArray(head)
    ? element("a", { textContent: head[0], href: head[1] }) : head));
  return element("section", {}, element("h2", { textContent: "What you get for free" }),
    element("p", { textContent: "The free offers of similar services, as described on " +
      "their own pages on December 23, 2026. All of them sell more than this." }),
    plainTable("Free offers", linked, lines));
}

function comparedSection(accuracy) {
  const tested = { iplore: accuracy, ...accuracy.others };
  const names = Object.keys(DATABASES).filter((name) => tested[name]);
  const rows = Object.entries(COMPARED).flatMap(([key, label]) =>
    [["ipv4", "IPv4"], ["ipv6", "IPv6"]].map(([family, version]) => {
      const shares = names.map((name) => tested[name][family][key]);
      const best = Math.max(...shares);
      return [`${label}, ${version}`, ...shares.map((share) => (
        element(share === best ? "b" : "span", {
          textContent: share ? `${share}%` : "–",
        })
      ))];
    }));
  const count = full(accuracy.ipv4.tested_ranges + accuracy.ipv6.tested_ranges);
  return element("section", {}, element("h2", { textContent: "Right locations" }),
    element("p", { textContent: "Networks publish where their addresses are. We hid " +
      `${count} of these statements from our build and asked every free database for ` +
      "them, each in its newest version. The best answer is bold." }),
    plainTable("Compared accuracy", ["", ...names.map((name) => DATABASES[name])], rows),
    element("p", { textContent: "To be fair: iplore builds on the other three and adds " +
      "what networks publish. The others may have known the hidden statements already. " +
      "MaxMind and DB-IP call their paid versions more accurate, we did not test " +
      "those. IPinfo Lite has no cities." }));
}

function downloadsSection(files) {
  const rows = files.map(({ name, description, url, bytes, modified }) => [
    element("a", { textContent: name, href: url }),
    description, megabytes(bytes), day(modified).replaceAll(" ", "\u00a0"),
  ]);
  return element("section", {}, element("h2", { textContent: "Downloads" }),
    element("p", { textContent: "All files are free and need no account. Read the .ipl " +
      "files with the packages below, the .mmdb files with any MaxMind reader." }),
    plainTable("Downloads", ["File", "Content", "Size", "Date"], rows));
}

function packagesSection() {
  const rows = PACKAGES.map(([language, install, guide]) => [
    element("a", { textContent: language, href: `${REPOSITORY}/tree/master/${guide}` }),
    element("code", { textContent: install }),
  ]);
  return element("section", {}, element("h2", { textContent: "Use it in your code" }),
    element("p", { textContent: "Every package asks the API without a key and reads the " +
      "downloaded files offline." }),
    plainTable("Packages", ["Language", "Install"], rows));
}

export async function sourcesPage() {
  const [{ built, accuracy, sources }, files] =
    await Promise.all([ask("/api/sources"), ask("/api/downloads")]);
  const { ipv4, ipv6, others } = accuracy ?? {};
  const unit = (key) => (key.includes("_km") ? " km" : "%");
  const labels = others ? EXACTNESS : { ...COMPARED, ...EXACTNESS };
  const tested = ipv4 && Object.entries(labels).filter(([key]) => key in ipv4)
    .map(([key, label]) =>
      [label, ...[ipv4, ipv6].map((found) => `${found[key]}${unit(key)}`)]);
  const listed = sources.toSorted((left, right) => left.name.localeCompare(right.name));
  return {
    title: "Data and accuracy",
    nodes: [
      element("div", { className: "hero ip" }, heading({
        kind: "ip", title: "Data and accuracy", lead: `Built on ${dayOf(built)}`,
        about: "Threats, proxies, Tor and locations are built several times a day, websites " +
          "twice a week and reverse names every week.",
      })),
      files.length > 0 && downloadsSection(files),
      packagesSection(),
      offersSection(),
      others && comparedSection(accuracy),
      tested && element("section", {},
        element("h2", { textContent: "How exact iplore is" }),
        element("p", { textContent: `Tested on ${full(ipv4.tested_ranges
          + ipv6.tested_ranges)} ranges that the build did not see.` }),
        plainTable("Accuracy of iplore", ["", "IPv4", "IPv6"], tested)),
      element("section", {}, element("h2", { textContent: "Sources" }),
        plainTable("Sources", 
          ["Source", "Published", "Fetched", "License", "Commercial use"],
          listed.map((source) => [
            words(source.name), dayOf(source.published),
            dayOf(source.fetched)
              ?? (source.is_fetched_daily ? "Every day" : "Not available"),
            element("a", { textContent: source.license, href: source.license_url }),
            element("span", {
              textContent: words(source.commercial_use), title: source.terms ?? "",
            }),
          ]))),
    ],
  };
}

export const reportAddress = (text) => withQuery("/report", text);

export const compareAddress = (target) => withQuery("/shared", identify(target));
