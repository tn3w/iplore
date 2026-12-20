import { ask, copy, element, entity, full, nameOf, outside, words } from "./dom.js";
import { drawMap } from "./map.js";
import { labelOf } from "./pages.js";
import { checksOf, country, countryName, mail } from "./values.js";
import { heading, inColumns, listBlock } from "./sections.js";

const MAP_ENTRIES = 12;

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
      href: `/${address}?q=${encodeURIComponent(splitThings(EXAMPLES[address]).join())}`,
      textContent: "Example",
    }));
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    const things = splitThings(input.value);
    if (things.length) open(`/${address}?q=${encodeURIComponent(things.join())}`);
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
    Risk: facts.risk,
    Service: facts.service && words(facts.service),
    Provider: facts.provider,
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
  const node = element("table", {}, element("thead", {}, element("tr", {}, heads)), body);
  return element("div", { className: "table", tabIndex: 0, role: "region",
    label: "Results" }, node);
}

export async function batchPage(query, open) {
  const things = splitThings(query);
  const results = things.length
    ? await ask(`/api/batch?q=${encodeURIComponent(things.join())}`) : [];
  const title = results.length ? `${results.length} looked up` : "Look up a list";
  const button = element("button", { type: "button", textContent: "Copy as CSV" });
  button.onclick = () => copy(asCsv(results), "Table");
  const note = things.length > results.length && results.length > 0 &&
    `The first ${results.length} of ${things.length}.`;

  return {
    title,
    nodes: [
      element("div", { className: "hero ip" },
        heading({ kind: "ip", title, lead: "Up to 50 at once", about: note })),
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

function sharedList([title, items], things) {
  const rows = items.map((item) => {
    const { shared_by: sharedBy } = item;
    const places = new Set(sharedBy.map(({ found_in: found }) => found.join()));
    if (places.size > 1) return { ...item, lines: foundText(item, things) };
    const isSharedByAll = sharedBy.length === things.length;
    const names = sharedBy.map(({ thing }) => nameOf(things[thing])).join(", ");
    return { ...item, lines: isSharedByAll ? [] : [names] };
  });
  const sorted = rows.toSorted((left, right) =>
    (left.kind === "ip") - (right.kind === "ip"));
  return listBlock({ title, text: "", total: rows.length, reachable: rows.length,
    items: sorted });
}

function relationText({ shared_by: sharedBy }) {
  const places = sharedBy.flatMap(({ found_in: found }) => found);
  return [...new Set(places.filter((place) => place !== "itself").map(labelOf))]
    .slice(0, 2).join(", ");
}

export async function sharedPage(query, open) {
  const asked = splitThings(query);
  const given = asked.length
    ? await ask(`/api/shared?q=${encodeURIComponent(asked.join())}`) : null;
  const things = given?.things ?? [];
  const items = given?.items ?? [];
  const title = things.length > 1
    ? `${given.total ? full(given.total) : "Nothing"} in common` : "What do they share?";
  const hero = element("div", { className: "hero asn" },
    heading({ kind: "asn", title, lead: "Compare 2 to 10 things", line: things,
      about: things.length > 1 && !items.length &&
        "We know no network, server, company or service that belongs to both." }));
  const isComparable = things.length > 1 && items.length > 0;
  const named = items.filter(({ kind }) => kind !== "ip");
  const entries = (named.length ? named : items).slice(0, MAP_ENTRIES).map((item) => ({
    relation: relationText(item),
    link: item,
    from: item.shared_by.map(({ thing }) => thing),
  }));
  const drawing = isComparable && drawMap(things, entries);
  if (drawing) hero.append(drawing.figure);
  const groups = Object.entries(Object.groupBy(items, (item) =>
    relationText(item) || "Connected directly"));
  const lists = groups.map((group) => sharedList(group, things));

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
  const found = await ask(`/api/report?q=${encodeURIComponent(query)}`);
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
  const named = (isBlocked) => filters.filter((filter) =>
    filter.is_blocked === isBlocked).map(({ name }) => name).join(", ");
  const notes = [named(true) && `Blocked by ${named(true)}`,
    named(false) && `Not blocked by ${named(false)}`];
  return {
    roles: ["filters"],
    name: checked ? `${blocked} of ${checked} block it` : "No answer",
    note: notes.filter(Boolean).join(". "), isResult: true,
    ...(named(true).includes("Google") && {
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

export const reportAddress = (text) => `/report?q=${encodeURIComponent(text)}`;

export const compareAddress = (target) =>
  `/shared?q=${encodeURIComponent(identify(target))}`;
