import { ask, copy, element, entity, full, path, source } from "./dom.js";
import { hinted } from "./hints.js";
import { drawMap } from "./map.js";
import { describe, fieldText, labelOf, overviewList } from "./pages.js";
import { heading, listBlock } from "./sections.js";
import { day } from "./values.js";

const FIRST_LIST = "networks_by_users";
const ROWS = 16;
const MAP_ENTRIES = 6;

const CHOICES = {
  Networks: ["networks_by_users", "networks_by_addresses", "networks_by_customers",
    "networks_by_websites", "networks_by_risk", "newest_networks", "latest_transfers"],
  Websites: ["services", "website_endings", "dns_operators", "mail_operators"],
  Places: ["countries", "cities", "exchanges", "facilities"],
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
  const id = (await (await fetch("/ip")).text()).trim();
  const own = { kind: "ip", id };
  return { own, page: describe(own, await ask(source(own))) };
}

const anchor = (textContent, href) => element("a", { textContent, href });
const listAddress = (name) => `/?list=${name}`;

const POSTMAN = "https://www.postman.com/tn3w-dev/tn3w/collection/"
  + "60993900-3bff541e-f669-4221-a410-90ee3b35fee1";
const POSTMAN_FILE = "https://github.com/tn3w/iplore/blob/master/postman.json";

function action(title, href, example) {
  return element("li", {}, anchor(title, href), example);
}

function actions({ lists }) {
  const [newest] = lists.newest_networks.items;
  const [transfer] = lists.latest_transfers.items;
  const mcp = `${location.origin}/mcp`;
  const copyButton = element("button", { type: "button", textContent: "Copy address" });
  copyButton.onclick = () => copy(mcp, "Address");
  const shared = `/shared?q=${encodeURIComponent("github.com,gitlab.com")}`;
  const batch = `/batch?q=${encodeURIComponent("1.1.1.1,github.com,AS3320")}`;

  return element("ul", { className: "actions-list" },
    action("Look up a list", "/batch", anchor("1.1.1.1, github.com, AS3320", batch)),
    action("Find what things share", "/shared",
      anchor("github.com and gitlab.com", shared)),
    action("Report a website", "/report", anchor("Who can take it down", "/report")),
    action("Browse categories", listAddress("categories"),
      entity({ kind: "category", id: "government" })),
    action("Rank networks", listAddress("networks_by_users"),
      anchor("Most websites", listAddress("networks_by_websites"))),
    action("Newest networks", listAddress("newest_networks"), newest && entity(newest)),
    action("Latest transfers", listAddress("latest_transfers"),
      transfer && entity(transfer)),
    action("Websites by service", listAddress("services"),
      entity({ kind: "service", id: "openai", name: "OpenAI" })),
    action("Download the data", "/downloads/",
      anchor("abuse.json", "/downloads/abuse.json")),
    action("Use the API", "/docs", anchor("/api/asn/13335", "/api/asn/13335")),
    action("Run in Postman", POSTMAN, anchor("postman.json", POSTMAN_FILE)),
    element("li", {}, element("b", { textContent: "Connect an agent by MCP" }),
      copyButton),
    action("Prompt for agents", "/llms.txt",
      anchor("SKILL.md", "/.well-known/agent-skills/internet-research/SKILL.md")));
}

function browser({ lists }, chosen) {
  const panel = element("div", { className: "panel" });
  const links = new Map();

  function choose(name) {
    const list = { ...overviewList(name, lists[name]) };
    panel.replaceChildren(listBlock(list, ROWS));
    for (const [other, link] of links) {
      if (other === name) link.setAttribute("aria-current", "true");
      else link.removeAttribute("aria-current");
    }
  }

  const groups = Object.entries(CHOICES).map(([title, names]) => element("div", {},
    element("h3", { textContent: title }),
    element("ul", {}, names.filter((name) => lists[name]).map((name) => {
      const link = anchor(NAMES[name] ?? labelOf(name), listAddress(name));
      link.onclick = (event) => {
        if (event.ctrlKey || event.metaKey || event.shiftKey) return;
        event.preventDefault();
        history.replaceState(null, "", link.href);
        choose(name);
      };
      links.set(name, link);
      return element("li", {}, link);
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
    element("p", { textContent: `Data of ${day(built)}` }));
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
    labels: own && element("p", { className: "open" }, anchor("Everything about it",
      path(own))),
  }));
  const drawing = page?.map.length > 0 && drawMap([own], page.map.slice(0, MAP_ENTRIES));
  if (drawing) hero.append(drawing.figure);

  return {
    stop: drawing?.stop,
    nodes: [
      hero,
      overview && actions(overview),
      overview && browser(overview, chosen),
      overview && counts(overview),
    ],
  };
}
