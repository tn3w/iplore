// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

import { apiSection } from "./api.js";
import {
  ask, element, entity, full, link, path, withQuery,
} from "./dom.js";
import { hinted } from "./hints.js";
import { drawMap } from "./map.js";
import { describe, fieldText, labelOf, overviewList } from "./pages.js";
import { heading, listBlock } from "./sections.js";
import { dayOf } from "./values.js";

const FIRST_LIST = "networks_by_users";
const ROWS = 16;
const MAP_ENTRIES = 6;

const CHOICES = {
  Networks: ["networks_by_users", "networks_by_addresses", "networks_by_customers",
    "networks_by_websites", "networks_by_risk", "newest_networks", "latest_transfers"],
  Websites: ["services", "website_endings", "dns_operators", "mail_operators"],
  Places: ["countries", "cities"],
  Groups: ["categories", "providers"],
};
const NAMES = {
  networks_by_users: "Most users", networks_by_addresses: "Most addresses",
  networks_by_customers: "Most customers", networks_by_websites: "Most websites",
  networks_by_risk: "Most risky addresses", newest_networks: "Newest",
  latest_transfers: "Latest transfers", services: "Services they use",
  website_endings: "Endings", dns_operators: "Who runs their DNS",
  mail_operators: "Who runs their mail",
};

async function ownDossier() {
  const found = await ask("/lookup");
  const own = { kind: "ip", id: found.ip };
  return { own, page: describe(own, found) };
}

const listAddress = (name) => `/?list=${name}`;

function action(title, href, example) {
  return element("li", {}, link(title, href), example);
}

function actions({ lists }) {
  const [newest] = lists.newest_networks.items;
  const [transfer] = lists.latest_transfers.items;
  const shared = withQuery("/shared", "github.com", "gitlab.com");
  const batch = withQuery("/batch", "1.1.1.1", "github.com", "AS3320");

  return element("ul", { className: "actions-list" },
    action("Look up a list", "/batch", link("1.1.1.1, github.com, AS3320", batch)),
    action("Find what things share", "/shared",
      link("github.com and gitlab.com", shared)),
    action("Sum up a log", "/log", link("Who is in it", "/log")),
    action("Filter websites", "/websites",
      link("Government websites in Austria",
        "/websites?category=government&ending=at")),
    action("Filter networks", "/networks",
      link("Hosting in the Netherlands", "/networks?category=hosting&country=NL")),
    action("Filter companies", "/companies",
      link("Banks in Germany", "/companies?category=banking&country=DE")),
    action("Find a path", "/path",
      link("AS3320 to github.com", withQuery("/path", "AS3320", "github.com"))),
    action("Check an email domain", "/email",
      link("yopmail.com", withQuery("/email", "yopmail.com"))),
    action("Report a website", "/report", link("Who can take it down", "/report")),
    action("Put it on your website", "/snippets", link("Country of a visitor", "/snippets")),
    action("Make a badge", "/badges",
      link("github.com", withQuery("/badges", "github.com"))),
    action("Browse categories", listAddress("categories"),
      entity({ kind: "category", id: "government" })),
    action("Rank networks", listAddress("networks_by_users"),
      link("Most websites", listAddress("networks_by_websites"))),
    action("Newest networks", listAddress("newest_networks"), newest && entity(newest)),
    action("Latest transfers", listAddress("latest_transfers"),
      transfer && entity(transfer)),
    action("Websites by service", listAddress("services"),
      entity({ kind: "service", id: "openai", name: "OpenAI" })),
    action("Download the data", "/downloads/",
      link("abuse.json", "/downloads/abuse.json")));
}

function browser({ lists }, chosen) {
  const panel = element("div", { className: "panel" });
  const links = new Map();

  function choose(name) {
    panel.replaceChildren(listBlock(overviewList(name, lists[name]), ROWS));
    for (const [other, choice] of links) {
      if (other === name) choice.setAttribute("aria-current", "true");
      else choice.removeAttribute("aria-current");
    }
  }

  const groups = Object.entries(CHOICES).map(([title, names]) => element("div", {},
    element("h3", { textContent: title }),
    element("ul", {}, names.filter((name) => lists[name]).map((name) => {
      const choice = link(NAMES[name] ?? labelOf(name), listAddress(name));
      choice.onclick = (event) => {
        if (event.ctrlKey || event.metaKey || event.shiftKey) return;
        event.preventDefault();
        history.replaceState(null, "", choice.href);
        choose(name);
      };
      links.set(name, choice);
      return element("li", {}, choice);
    }))));
  choose(lists[chosen] ? chosen : FIRST_LIST);
  return element("section", { id: "browse", label: "Browse", className: "browse" },
    element("nav", { label: "Lists" }, groups), panel);
}

function counts({ facts }) {
  const { built, ...numbers } = facts;
  const entries = Object.entries(numbers).map(([key, count]) => element("li", {},
    element("b", { textContent: full(count) }),
    hinted(key === "website_endings" ? "Website endings" : labelOf(key),
      fieldText(key))));
  return element("section", { className: "counts", label: "Size of the data" },
    element("ul", {}, entries),
    element("p", { textContent: `Data of ${dayOf(built)}` }));
}

export async function homePage(chosen) {
  const [dossier, overview] = await Promise.all([
    ownDossier().catch(() => null), ask("/api/overview").catch(() => null),
  ]);
  const { own, page } = dossier ?? {};
  const hero = element("div", { className: "hero ip home" }, heading({
    kind: "ip",
    title: own?.id ?? "Look up any address",
    lead: own ? "Your address" : "iplore",
    line: page?.line,
    isAddress: Boolean(own),
    labels: own && element("p", { className: "open" }, link("Everything about it",
      path(own))),
  }));
  const drawing = page?.map.length > 0 && drawMap([own], page.map.slice(0, MAP_ENTRIES));
  if (drawing) hero.append(drawing.figure);

  return {
    stop: drawing?.stop,
    nodes: [
      hero,
      overview && actions(overview),
      apiSection(),
      overview && browser(overview, chosen),
      overview && counts(overview),
    ],
  };
}
