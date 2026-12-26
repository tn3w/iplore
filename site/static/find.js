// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

import { ask, element, full, nameOf, notify, withQuery, words } from "./dom.js";
import { explain, hinted } from "./hints.js";
import { countsOf, fieldText, labelOf, seenAddress } from "./pages.js";
import { heading, listBlock, row, section } from "./sections.js";
import { splitThings } from "./tools.js";

const PAGE_SIZE = 50;
const MOST_BYTES = 1_000_000;

const FILTERS = {
  category: { label: "Categories", list: "categories", space: "_" },
  service: { label: "Services", list: "services", space: "-" },
  dns: { label: "DNS run by", list: "dns_operators" },
  mail: { label: "Mail run by", list: "mail_operators" },
  network: { label: "Hosted in network", list: "networks_by_websites" },
  country: { label: "Countries", list: "countries" },
  ending: { label: "Ending", list: "website_endings" },
  not: { label: "Without categories", list: "categories", space: "_" },
};
const SUMMED = ["addresses", "mentions", "risky", "special", "left_out"];
const SHARES = ["user_types", "services", "threats"];

let pasted = { text: "", parts: [] };

const failed = ({ message }) => ({ about: `${words(message)}.` });

function hero(kind, title, lead, about, line) {
  return element("div", { className: `hero ${kind}` },
    heading({ kind, title, lead, about, line }));
}

function field({ name, label, value, placeholder = "", known = [] }) {
  const input = element("input", {
    name, value, label, placeholder, spellcheck: false, autocapitalize: "none",
  });
  const suggestions = element("datalist", { id: `known-${name}` });
  input.setAttribute("list", suggestions.id);

  function suggest() {
    const before = input.value.slice(0, input.value.lastIndexOf(",") + 1);
    suggestions.replaceChildren(...known.map((link) =>
      element("option", { value: before + link.id, textContent: words(link.name) })));
  }

  suggest();
  input.addEventListener("input", suggest);
  return element("div", {}, hinted(label, explain("filters", name)), input, suggestions);
}

function fieldForm(action, fields, submit) {
  const form = element("form", { className: "paste" },
    element("div", { className: "fields" }, fields.map(field)),
    element("button", { textContent: action }));
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    submit(new FormData(form));
  });
  return form;
}

function idOf(text, filter, known) {
  const isSame = (name) => name?.toLowerCase() === text.toLowerCase();
  const found = known.find(({ id, name }) => isSame(id) || isSame(name));
  if (found) return found.id;
  if (filter === "country") return text.toUpperCase();
  return text.toLowerCase().replaceAll(" ", FILTERS[filter].space ?? "");
}

async function filterPage({ name, kind, title, about, filters }, query, open) {
  const asked = new URLSearchParams(filters.map((filter) =>
    [filter, query.get(filter)?.trim()]).filter(([, value]) => value));
  const source = `/api/${name}?${asked}`;
  const [overview, found] = await Promise.all([
    ask("/api/overview").catch(() => null),
    asked.size > 0 && ask(source).catch(failed),
  ]);
  const knownTo = (filter) => overview?.lists[FILTERS[filter].list]?.items ?? [];
  const { total, items = [], unknown } = found || {};
  const missing = unknown && `Nothing known has: ${unknown.join(", ")}.`;
  const shown = total == null ? title : `${total ? full(total) : "Nothing"} found`;
  const fields = filters.map((filter) => ({
    name: filter, label: FILTERS[filter].label, value: asked.get(filter) ?? "",
    known: knownTo(filter),
  }));

  function submit(values) {
    const chosen = filters.map((filter) => [filter, splitThings(values.get(filter))
      .map((text) => idOf(text, filter, knownTo(filter))).join()]);
    open(`/${name}?${new URLSearchParams(chosen.filter(([, value]) => value))}`);
  }

  return {
    title: shown,
    nodes: [
      hero(kind, shown, title, missing ?? found?.about ?? about),
      fieldForm("Find", fields, submit),
      items.length > 0 && element("section", { className: "panel", label: "Found" },
        listBlock({
          title: words(name), text: "", total, reachable: total,
          items, source, convert: (item) => item,
        }, PAGE_SIZE)),
    ],
  };
}

export const websitesPage = (_, open, query) => filterPage({
  name: "websites", kind: "domain", title: "Filter websites",
  about: "Websites that match everything you fill in, the most popular first.",
  filters: ["category", "service", "dns", "mail", "network", "ending", "not"],
}, query, open);

export const networksPage = (_, open, query) => filterPage({
  name: "networks", kind: "asn", title: "Filter networks",
  about: "Networks that match everything you fill in, the largest first.",
  filters: ["category", "country", "not"],
}, query, open);

export const companiesPage = (_, open, query) => filterPage({
  name: "companies", kind: "company", title: "Filter companies",
  about: "Companies that match everything you fill in, the largest first.",
  filters: ["category", "country", "not"],
}, query, open);

function mentioned({ addresses, mentions, ...group }) {
  const note = addresses === 1 ? "1 address" : `${full(addresses)} addresses`;
  return { ...group, count: mentions, note };
}

function summarySection(found) {
  const providers = found.providers.map((group) => ({ ...group, kind: "provider" }));
  const lists = {
    riskiest: found.riskiest.map(seenAddress),
    most_mentioned: found.most_mentioned.map(seenAddress),
    networks: found.networks.map(mentioned),
    countries: found.countries.map(mentioned),
    providers: providers.map(mentioned),
  };
  return section({
    id: "summary",
    title: "Summary",
    facts: SUMMED.map((key) => (
      { key, label: labelOf(key), text: fieldText(key), value: found[key] })),
    shares: SHARES.map((key) => ({
      title: labelOf(key), text: fieldText(key),
      counts: countsOf(found[key]),
    })),
    lists: Object.entries(lists).filter(([, items]) => items.length)
      .map(([key, items]) => ({
        title: labelOf(key), text: explain("lists", key) || fieldText(key),
        total: items.length, reachable: items.length, items,
      })),
  });
}

export async function logPage() {
  const input = element("textarea", {
    rows: 10, value: pasted.text, spellcheck: false, autocapitalize: "none",
    label: "Server log, mail headers or other text",
    placeholder: "203.0.113.7 - - [23/Dec/2026:10:00:00 +0000] \"GET / HTTP/1.1\" 200",
  });
  const button = element("button", { textContent: "Sum up" });
  const form = element("form", { className: "paste" }, input, button);

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const text = input.value;
    if (!text.trim()) return;
    if (new Blob([text]).size > MOST_BYTES) return notify("At most 1 MB of text");
    button.disabled = true;
    const found = await ask("/api/summary", { method: "POST", body: text })
      .catch(({ message }) => notify(words(message)));
    button.disabled = false;
    if (!found) return;

    const summary = summarySection(found);
    pasted.parts.forEach((part) => part.remove());
    pasted = { text, parts: [summary] };
    form.after(summary);
    summary.scrollIntoView();
  });

  const title = "Who is in this log?";
  return {
    title,
    nodes: [
      hero("ip", title, "Up to 1 MB of text",
        "Paste a server log, mail headers or any other text with IP addresses. It is " +
        "sent to our server, summed up and forgotten: nothing is stored."),
      form,
      pasted.parts,
    ],
  };
}

function chain(hops) {
  return element("ol", { className: "rows chain", label: "Networks on the way" },
    hops.map(({ network, relation }, index) => row({
      ...network,
      note: relation && `${words(relation)} of ${nameOf(hops[index - 1].network)}`,
    })));
}

export async function pathPage(query, open) {
  const [from = "", to = ""] = splitThings(query);
  const found = from && to && await ask(withQuery("/api/path", from, to)).catch(failed);
  const { hops = [] } = found || {};
  const title = hops.length ? `${nameOf(found.from)} to ${nameOf(found.to)}`
    : "How are they connected?";
  const fields = [
    { name: "from", label: "From", value: from, placeholder: "AS3320" },
    { name: "to", label: "To", value: to, placeholder: "github.com" },
  ];

  return {
    title,
    nodes: [
      hero("network", title, "Path between two networks", found?.about ?? "An estimate " +
        "from public routing tables, not a measured route.",
        hops.length > 0 ? [found.from, found.to] : []),
      fieldForm("Find path", fields, (values) =>
        open(withQuery("/path", values.get("from").trim(), values.get("to").trim()))),
      hops.length > 0 && element("section", {},
        element("h2", {}, hinted("Networks on the way", fieldText("relation")),
          element("small", { textContent: full(hops.length) })),
        chain(hops)),
    ],
  };
}

export const pathAddress = ({ kind, id }) =>
  withQuery("/path", kind === "asn" ? `AS${id}` : id);
