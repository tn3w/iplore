import { ask, copy, element, entity, full, nameOf, words } from "./dom.js";
import { drawMap } from "./map.js";
import { labelOf } from "./pages.js";
import { country } from "./values.js";
import { heading, row } from "./sections.js";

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
    name: "q", rows: 5, value: text, placeholder: EXAMPLES[address], spellcheck: false,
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
    ? `${full(given.total)} in common` : "What do they share?";
  const hero = element("div", { className: "hero asn" },
    heading({ kind: "asn", title, lead: "Compare 2 to 10 things", line: things }));
  const isComparable = things.length > 1 && items.length > 0;
  const entries = items.slice(0, MAP_ENTRIES).map((item) => ({
    relation: relationText(item),
    link: item,
    from: item.shared_by.map(({ thing }) => thing),
  }));
  const drawing = isComparable && drawMap(things, entries);
  if (drawing) hero.append(drawing.figure);
  const rows = items.map((item) => row({ ...item, lines: foundText(item, things) }));

  return {
    title,
    stop: drawing?.stop,
    nodes: [
      hero,
      rows.length > 0 && element("ul", { className: "rows columns" }, rows),
      given?.total > items.length && element("p", {
        className: "end",
        textContent: `The first ${items.length} of ${full(given.total)}`,
      }),
      listForm("shared", asked.join("\n"), "Compare", open),
    ],
  };
}

export const compareAddress = (target) =>
  `/shared?q=${encodeURIComponent(identify(target))}`;
