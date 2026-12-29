// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

import {
  ask, element, isNumeric, notify, path, source, withQuery, words,
} from "./dom.js";
import { emailPage } from "./emails.js";
import { explain, hinted, loadHints, startHints, withHint } from "./hints.js";
import {
  companiesPage, logPage, networksPage, pathAddress, pathPage, websitesPage,
} from "./find.js";
import { homePage } from "./home.js";
import { drawMap } from "./map.js";
import { describe } from "./pages.js";
import { placeMap } from "./places.js";
import { batchAddress, findBest, listedWords, startSearch } from "./search.js";
import { addressGrid, heading, screenshot, section, sectionLinks } from "./sections.js";
import {
  batchPage, compareAddress, identify, reportAddress, reportPage, sharedPage,
  sourcesPage, splitThings,
} from "./tools.js";

const MAP_ENTRIES = 9;
const KINDS = ["ip", "network", "asn", "company", "domain", "place", "city",
  "provider", "tld", "service", "category"];
const TOOLS = {
  "/batch": batchPage, "/report": reportPage, "/shared": sharedPage,
  "/sources": sourcesPage, "/websites": websitesPage, "/networks": networksPage,
  "/companies": companiesPage, "/log": logPage, "/path": pathPage,
  "/email": emailPage,
};
const ISSUES = "https://github.com/tn3w/iplore/issues/new";
const LEADS = {
  asn: "Autonomous system", ip: "IP address", tld: "Ending",
};
const ASKED_LATER = {
  domain: {
    registration: "registration", detection: "reputation", check: "settings",
    similar: "similar",
  },
  ip: { detection: "reputation" },
};
const REPORTABLE = ["ip", "domain"];
const HAS_PATH = ["ip", "network", "asn", "domain"];
const HAS_BADGE = ["ip", "network", "asn", "company", "domain", "country", "provider",
  "service"];
const ONLY_ADDRESSES = ["exchange", "tor_exit_node", "anonymous_vpn", "public_proxy",
  "residential_proxy", "private_relay", "cloud", "tor_relay", "crawler",
  "search_engine_spider", "user_triggered_fetcher", "name_server", "mail_server",
  "hosts_websites", "has_reverse_name", "botnet", "malware", "phishing", "bruteforce",
  "web_attack", "abuse", "spam", "scanner", "private", "loopback", "link_local",
  "carrier_nat", "documentation", "benchmarking", "multicast", "reserved", "broadcast",
  "this_network", "protocol", "discard", "service_continuity", "dummy", "port_control",
  "turn_relay", "service_registration", "nat64", "nat64_discovery", "as112",
  "multicast_tunnel", "6to4", "6to4_relay", "teredo", "orchid", "drone_id"];
const CATEGORY_LABELS = {
  hosts_websites: "Websites point here", mail_server: "Named as mail server",
  name_server: "Named as name server",
};
const HOME_TITLE = "What is my IP address, and what is it connected to?";

const page = document.querySelector("#page");
const canonical = document.querySelector("link[rel=canonical]");
let stopMap = () => {};
let visit = 0;
let shownAddress = "";

function parse({ pathname }) {
  const [kind, ...rest] = pathname.split("/").slice(1);
  if (!KINDS.includes(kind) || !rest[0]) return null;
  try {
    const id = rest.map(decodeURIComponent).join("/");
    return { kind: kind === "place" ? "country" : kind, id };
  } catch {
    return null;
  }
}

function categoryLabels(ids = []) {
  if (!ids.length) return null;
  return element("ul", { className: "categories" }, ids.map((id) => {
    const text = explain("categories", id);
    const label = CATEGORY_LABELS[id] ?? words(id);
    if (ONLY_ADDRESSES.includes(id)) return element("li", {}, hinted(label, text));
    const link = element("a", {
      href: path({ kind: "category", id }), textContent: words(id),
    });
    return element("li", {}, withHint(link, text));
  }));
}

function newWarning({ age_days: days }) {
  const age = days ? `${days} ${days === 1 ? "day" : "days"} ago` : "today";
  return element("p", { className: "warning", role: "note" },
    element("b", { textContent: "Warning: new name. " }),
    `Registered ${age}. New names are often used for phishing and scams.`);
}

async function addLater(target, data, nav, key) {
  const found = await ask(`${source(target)}/${key}`).catch(() => null);
  if (!nav.isConnected || !found) return;
  data[key] = found;
  if (found.is_new) page.querySelector(".title").append(newWarning(found));
  const { sections } = describe(target, data);
  const position = sections.findIndex(({ id }) =>
    id === ASKED_LATER[target.kind][key]);
  const { id, title } = sections[position];
  const node = section(sections[position]);
  const shown = document.getElementById(id);
  if (shown) return shown.replaceChildren(...node.children);

  if (!node) return;
  const next = sections.slice(position + 1).find((part) =>
    document.getElementById(part.id));
  const following = next ? `#${next.id}` : ".json";
  const nextLink = next ? `[href="#${next.id}"]` : ".actions";
  page.querySelector(following).before(node);
  nav.querySelector(nextLink).before(element("a", {
    href: `#${id}`, textContent: title,
  }));
}

const isAskedLater = ({ kind, id }, { special }) =>
  kind === "domain" || kind === "ip" && !special && !id.includes(":");

function entityPage(target, data) {
  const description = describe(target, data);
  const { map, grid, points, title, line, about, categories, news } = description;
  const lead = hinted(LEADS[target.kind] ?? words(target.kind),
    explain("kinds", target.kind));
  const hero = element("div", { className: `hero ${target.kind}` }, heading({
    kind: target.kind, title, lead, line, about, news, isAddress: isNumeric(target),
    labels: categoryLabels(categories),
  }));
  const drawing = map.length > 0 && drawMap([target], map.slice(0, MAP_ENTRIES));
  if (drawing) hero.append(drawing.figure);

  const world = points.length > 0 && placeMap(points, open);
  const extras = {
    dns: grid && addressGrid(grid),
    location: world?.figure,
    overview: target.kind === "domain" && screenshot(target.id),
  };
  const parts = description.sections.map((part) => section(part, extras[part.id]));
  const sections = parts.filter(Boolean);
  const isReportable = REPORTABLE.includes(target.kind) && !data.special;
  const nav = sectionLinks(sections, [
    isReportable && ["Report abuse", reportAddress(target.id)],
    ["Compare", compareAddress(target)],
    HAS_BADGE.includes(target.kind) && ["Badge", withQuery("/badges", identify(target))],
    HAS_PATH.includes(target.kind) && !data.special && ["Path", pathAddress(target)],
  ].filter(Boolean));
  return {
    title,
    stop: () => {
      drawing?.stop?.();
      world?.stop?.();
    },
    nodes: [
      hero,
      nav,
      sections.length || data.special ? sections : element("p", {
        className: "empty", textContent: "Nothing more is known.",
      }),
      element("p", { className: "json" }, element("a", {
        href: source(target), textContent: "This page as JSON",
      }), correction(target)),
    ],
    after: () => isAskedLater(target, data) &&
      Object.keys(ASKED_LATER[target.kind]).forEach((key) =>
        addLater(target, data, nav, key)),
  };
}

function correction({ kind, id }) {
  const query = new URLSearchParams({
    title: `Wrong data: ${kind} ${id}`,
    body: `${location.origin}${path({ kind, id })}\n\nWhat is wrong:\n\n` +
      "What is right, and how you know:\n",
  });
  return element("a", { href: `${ISSUES}?${query}`, textContent: "Report wrong data" });
}

function failurePage(title, reason) {
  const about = `${words(reason)}.`;
  const hero = heading({ kind: "ip", title, lead: "No result", about });
  return { title, nodes: [element("div", { className: "hero" }, hero)] };
}

async function oldAddress() {
  const text = new URLSearchParams(location.search).get("q")?.trim();
  if (!text) return;
  const listed = listedWords(text);
  const known = listed ? null : await findBest(text);
  const address = known ? path(known) : batchAddress(listed ?? splitThings(text));
  history.replaceState(null, "", address);
}

async function load() {
  if (location.pathname === "/") await oldAddress();
  const query = new URLSearchParams(location.search);
  const tool = TOOLS[location.pathname];
  if (tool) return tool(query.get("q") ?? "", open, query);

  const target = parse(location);
  if (!target) return homePage(query.get("list"));
  try {
    return entityPage(target, await ask(source(target)));
  } catch (error) {
    return failurePage(target.id, error.message);
  }
}

async function show(isNavigation) {
  const current = ++visit;
  page.setAttribute("aria-busy", "true");
  await hints;
  const built = await load().catch(() =>
    failurePage("Offline", "The database did not answer"));
  if (current !== visit) return;

  stopMap();
  stopMap = built.stop ?? (() => {});
  page.replaceChildren(...built.nodes.flat().filter(Boolean));
  page.setAttribute("aria-busy", "false");
  document.body.classList.toggle("at-home", !built.title);
  if (shownAddress || document.title === HOME_TITLE) {
    document.title = built.title ? `${built.title} · iplore` : HOME_TITLE;
  }
  canonical.href = location.origin + location.pathname;
  shownAddress = location.pathname + location.search;
  built.after?.();

  const isHome = !built.title;
  const part = location.hash.slice(1) || (isHome && location.search ? "browse" : "");
  if (isNavigation) scrollTo(0, 0);
  if (isHome && !part) document.querySelector("#query").focus({ preventScroll: true });
  else if (isNavigation) page.querySelector("h1")?.focus({ preventScroll: true });
  if (part) document.getElementById(part)?.scrollIntoView();
}

function open(target) {
  history.pushState(null, "", target);
  show(true);
}

const isOurs = (link) =>
  link.pathname === "/" || Object.hasOwn(TOOLS, link.pathname) || parse(link);

document.addEventListener("click", (event) => {
  const link = event.target.closest("a");
  const isPlain = !event.ctrlKey && !event.metaKey && !event.shiftKey && !event.altKey;
  if (event.defaultPrevented || !link || !isPlain) return;
  if (link.origin !== location.origin || !isOurs(link)) return;
  if (link.hash && link.pathname + link.search === shownAddress) return;
  event.preventDefault();
  open(link.href);
});
addEventListener("popstate", () => {
  if (location.pathname + location.search !== shownAddress) show(false);
});

const hints = loadHints();
startHints();
startSearch(open, notify);
show(false);
