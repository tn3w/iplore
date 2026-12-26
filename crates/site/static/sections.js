// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

import {
  ask, dot, element, entity, full, link, outside, short, withFormat, words,
} from "./dom.js";
import { explain, hinted } from "./hints.js";
import { present } from "./values.js";

const ROWS = 6;
const MOST_IN_FILE = 50_000;
const LINKS_AT_ONCE = 14;
const SHORT_NOTE = 14;

function secondary(links) {
  const given = links.flat().filter((link) => link?.kind).map(entity);
  const rest = given.slice(LINKS_AT_ONCE);
  const more = element("button", {
    type: "button", textContent: `and ${rest.length} more`,
  });
  more.onclick = () => {
    more.replaceWith(...rest);
    rest[0].focus();
  };
  return given.length > 0 && element("span", { className: "via" },
    given.slice(0, LINKS_AT_ONCE), rest.length > 0 && more);
}

function amount(count, whole) {
  if (count == null) return null;
  const share = whole ? `${((count / whole) * 100).toFixed(1)}%` : short(count);
  return element("data", { value: count, title: full(count), textContent: share });
}

export function row(item, { largest = 0, whole = 0, isBrief = false } = {}) {
  const { note, count, via = [], lines = [], text } = item;
  const name = item.kind ? entity(item)
    : item.label && element("b", {}, hinted(item.label, item.hint));
  if (item.kind && item.country && item.kind !== "country") {
    name.lastChild.append(" ", element("span", {
      className: "mono id", textContent: item.country,
    }));
  }
  const node = element("li", {},
    name,
    text && element("span", { className: "mono text", textContent: text }),
    amount(count, whole),
    note && element("span", {
      className: isBrief ? "brief note" : "note",
      textContent: note,
    }),
    secondary(via),
    lines.filter(Boolean).map((line) =>
      element("span", { className: "note", textContent: line })));
  if (count != null && largest) {
    node.classList.add("measured");
    node.style.setProperty("--share", Math.sqrt(count / largest));
  }
  return node;
}

export function listBlock(list, rows = list.rows ?? ROWS) {
  const { title, text, total, reachable, items, source, convert, whole } = list;
  const counts = items.map((item) => item.count ?? 0);
  const largest = items.length > 1 ? counts.reduce((left, right) =>
    Math.max(left, right), 0) : 0;
  const isBrief = items.every(({ note = "", count }) =>
    count == null && note.length <= SHORT_NOTE);
  const format = { largest, whole, isBrief };
  const node = element("ul", { className: "rows" });
  const more = element("button", {
    type: "button", className: "more", label: `Show more: ${title}`,
    textContent: "Show more",
  });
  const end = element("p", {
    className: "end", textContent: `The first ${full(reachable)} of ${full(total)}`,
  });
  let next = 1;
  let shown = 0;
  let waiting = items;
  let hasPages = Boolean(source) && reachable > items.length;

  function show(count) {
    node.append(...waiting.slice(0, count).map((item) => row(item, format)));
    waiting = waiting.slice(count);
    more.hidden = !waiting.length && !hasPages;
    end.hidden = !more.hidden || total <= reachable;
  }

  async function load() {
    more.disabled = true;
    const separator = source.includes("?") ? "&" : "?";
    const page = await ask(`${source}${separator}page=${next}`).catch(() => null);
    more.disabled = false;
    next += 1;
    waiting = page?.items?.flatMap(convert) ?? [];
    hasPages = waiting.length > 0 && next * items.length < reachable;
  }

  more.onclick = async () => {
    shown = node.children.length;
    if (!waiting.length) await load();
    show(waiting.length);
    node.children[shown]?.querySelector("a")?.focus();
  };

  show(rows);
  return element("div", { className: "list" },
    element("h3", {}, hinted(title, text),
      element("small", { textContent: full(total) })),
    node, more, source && downloads(list), end);
}

function downloads({ title, total, source }) {
  const files = ["csv", "txt"].map((format) => Object.assign(
    link(format.toUpperCase(), withFormat(source, format)),
    { download: `${title}.${format}`, ariaLabel: `${title} as ${format}` },
  ));
  const [csv, txt] = files;
  const parts = total > MOST_IN_FILE
    ? ["All of them as ", txt, `, the first ${full(MOST_IN_FILE)} as `, csv]
    : ["All of them as ", csv, " or ", txt];
  return element("p", { className: "csv" }, ...parts);
}

function shareBlock({ title, text, counts }) {
  const entries = Object.entries(counts).filter(([, count]) => count > 0);
  entries.sort(([, left], [, right]) => right - left);
  const total = entries.reduce((sum, [, count]) => sum + count, 0);
  if (!total) return null;

  const bar = element("div", { className: "bar-of-shares" });
  bar.setAttribute("aria-hidden", "true");
  const legend = entries.map(([name, count], index) => {
    const part = element("i");
    part.style.setProperty("--share", count / total);
    part.style.setProperty("--tone", index / entries.length);
    bar.append(part);
    const mark = element("i", { className: "mark" });
    mark.style.setProperty("--tone", index / entries.length);
    const share = (count / total) * 100;
    const percent = share < 0.1 ? "<0.1%" : `${share.toFixed(1)}%`;
    return element("li", {}, mark,
      hinted(words(name), explain("categories", name)),
      element("data", { value: count, title: full(count), textContent: percent }),
      element("small", { textContent: short(count) }));
  });
  return element("div", { className: "shares" },
    element("h3", {}, hinted(title, text)), bar,
    element("ul", {}, legend));
}

export function factList(facts, className = "") {
  if (!facts.length) return null;
  return element("dl", { className }, facts.map(({ key, label, text, value }) =>
    element("div", { className: key === "sender_policy" ? "wide" : "" },
      element("dt", {}, hinted(label, text)),
      element("dd", {}, [present(key, value)].flat()))));
}

function heightOf(block) {
  return 3 + block.querySelectorAll("li").length * 1.6 +
    block.querySelectorAll(".rows .note:not(.brief), .via").length;
}

function splitEvenly(blocks) {
  const heights = blocks.map(heightOf);
  const sum = (part) => part.reduce((total, height) => total + height, 0);
  const splits = blocks.map((_, index) => {
    const [left, right] = [heights.slice(0, index + 1), heights.slice(index + 1)];
    return { count: index + 1, hole: Math.abs(sum(left) - sum(right)) };
  });
  return splits.reduce((best, split) => (split.hole < best.hole ? split : best));
}

export function inColumns(blocks) {
  const last = blocks.at(-1);
  const rest = blocks.slice(0, -1);
  const isWide = blocks.length > 2 && last.matches(".list") &&
    splitEvenly(rest).hole + ROWS < splitEvenly(blocks).hole;
  const paired = isWide ? rest : blocks;
  const { count } = splitEvenly(paired);
  const parts = [paired.slice(0, count), paired.slice(count)];
  const columns = parts.filter((part) => part.length)
    .map((part) => element("div", { className: "column" }, part));
  return [...columns, isWide && element("div", { className: "wide column" }, last)];
}

function minorFacts(facts) {
  return facts.length > 0 && element("details", { className: "minor" },
    element("summary", { textContent: "About the country" }), factList(facts));
}

export function section({ id, title, facts, minor = [], shares, lists }, extra) {
  const blocks = [...shares.map(shareBlock).filter(Boolean),
    ...lists.map((list) => listBlock(list))];
  if (!facts.length && !blocks.length && !extra) return null;
  const { main = [], other = [] } =
    Object.groupBy(facts, ({ isKey }) => (isKey ? "main" : "other"));
  const heading = element("h2", { id: `${id}-title`, textContent: title });
  const node = element("section", { id }, heading,
    element("div", { className: "content" },
      factList(main, "key"), factList(other), extra, minorFacts(minor),
      blocks.length > 0 && element("div", { className: "lists" }, inColumns(blocks))));
  node.setAttribute("aria-labelledby", heading.id);
  return node;
}

export function sectionLinks(sections, actions) {
  const links = sections.map((node) => element("a", {
    href: `#${node.id}`, textContent: node.querySelector("h2").textContent,
  }));
  const nav = element("nav", { className: "sections", label: "Sections" }, links,
    element("span", { className: "actions" }, actions.map(([textContent, href]) =>
      element("a", { href, textContent }))));
  const visible = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      const link = links.find(({ hash }) => hash === `#${target.id}`);
      if (isIntersecting) link.setAttribute("aria-current", "true");
      else link.removeAttribute("aria-current");
    }
  }, { rootMargin: "-20% 0px -79%" });
  sections.forEach((node) => visible.observe(node));
  return nav;
}

export function addressGrid({ start, names }) {
  const known = new Map(names);
  const network = start.split(".").slice(0, 3).join(".");
  const cells = Array.from({ length: 256 }, (_, last) => {
    const address = `${network}.${last}`;
    const name = known.get(address);
    return element("a", {
      href: `/ip/${address}`,
      title: name ? `${address} ${name}` : address,
      className: name ? "named" : "",
      tabIndex: -1,
    });
  });
  const grid = element("div", { className: "grid" }, cells);
  grid.setAttribute("aria-hidden", "true");
  return element("figure", {}, grid, element("figcaption", {
    textContent: `${known.size} of 256 addresses have a name`,
  }));
}

export function screenshot(host) {
  const query = new URLSearchParams({
    url: `https://${host}`, screenshot: true, meta: false, embed: "screenshot.url",
    "screenshot.type": "jpeg", "viewport.deviceScaleFactor": 1,
  });
  const image = element("img", {
    alt: `Screenshot of ${host}`, width: 1280, height: 800, loading: "lazy",
    src: `https://api.microlink.io/?${query}`,
  });
  const figure = element("figure", { className: "screenshot" }, image,
    element("figcaption", {}, "Screenshot by ",
      outside("Microlink", "https://microlink.io/")));
  image.onerror = () => figure.remove();
  return figure;
}

export function heading(page) {
  const { kind, title, lead, line = [], labels, about, news, isAddress } = page;
  const { length } = title;
  const size = length > 26 ? "long" : length > 15 ? "medium" : "short";
  const name = element("h1", { tabIndex: -1, textContent: title });
  name.classList.add(size);
  if (isAddress) name.classList.add("address");
  return element("div", { className: "title" },
    element("p", { className: "kind" }, dot(kind), lead),
    name,
    line.length > 0 && element("p", { className: "line" }, line.map(entity)),
    about && element("p", { className: "about", textContent: about }),
    news && element("p", { className: "news", role: "note", textContent: news }),
    labels);
}

