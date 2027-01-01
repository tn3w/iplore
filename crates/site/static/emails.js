// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

import { ask, element, withQuery, words } from "./dom.js";
import { explain } from "./hints.js";
import { factList, heading, inColumns, listBlock } from "./sections.js";

const FACTS = {
  type: "Type", name: "Provider", service: "Service", evidence: "How we know",
  status: "Mail goes to", lists: "Lists that name it", first_seen: "First listed",
  listed_as: "Listed as", cost: "Cost", can_receive_mail: "Can receive mail",
};
const NAMES = {
  isp: "Internet provider", active: "Throwaway service",
  other_mail_server: "Another server", no_mail_server: "Nowhere",
  gone: "Nowhere, the domain is gone", unknown: "Not answered",
};
const TYPES = ["disposable", "forwarding", "mailbox", "isp", "hosting", "other"];
const NAMED = ["type", "status", "evidence", "cost"];
const EVIDENCE = ["mail_server", "careful_list", "checked_list", "collected_list"];
const FILES = {
  "disposable-domains-strict.txt": "Block these at a signup",
  "disposable-domains.txt": "Every domain ever listed",
  "disposable-domains.csv.gz": "With evidence, status and service",
  "disposable-mail-servers.csv": "Recognizes new domains by their mail server",
  "mail-providers.csv": "Mailboxes, forwarding and internet providers",
};

export const domainOf = (address) => address.trim().split("@").at(-1).toLowerCase();

export const emailAddress = (address) => withQuery("/email", domainOf(address));

const named = (id) => NAMES[id] ?? words(id);

export function emailText({ type, service }) {
  return [named(type), service].filter(Boolean).join(", ");
}

function emailForm(domain, open) {
  const input = element("input", {
    name: "q", value: domain, placeholder: "someone@example.com", spellcheck: false,
    autocapitalize: "none", autocomplete: "off", label: "Email address or domain",
  });
  const form = element("form", { className: "paste", action: "/email" }, input,
    element("button", { textContent: "Check" }));
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    if (input.value.trim()) open(emailAddress(input.value));
  });
  return form;
}

function foundSection(found) {
  const known = Object.entries(FACTS).filter(([key]) => found[key] != null);
  const facts = known.map(([key, label]) => (
    { key, label, text: explain("emails", key),
      value: NAMED.includes(key) ? named(found[key]) : found[key] }));
  const servers = found.mail_servers.map(({ host, operator }) => ({
    kind: "domain", id: host, via: [operator],
  }));
  // null where DNS did not answer
  const policies = ["spf", "dmarc"].map((id) => ({
    label: words(id), hint: explain("checks", id),
    note: words(found[id]?.result ?? "no answer"), text: found[id]?.found,
  }));
  const lists = [["Mail servers", servers], ["Protection against forgery", policies]];
  const blocks = lists.map(([title, items]) => listBlock({
    title, items, total: items.length, reachable: items.length,
  }));
  return [element("section", {}, factList(facts)),
    element("div", { className: "lists" }, inColumns(blocks))];
}

function meaningSection(title, ids) {
  return element("section", {}, element("h2", { textContent: title }),
    element("dl", {}, ids.map((id) =>
      element("div", {}, element("dt", { textContent: named(id) }),
        element("dd", { textContent: explain("emails", id) })))));
}

function filesSection(files) {
  const listed = files.filter(({ name }) => FILES[name]);
  if (!listed.length) return null;
  return element("section", {},
    element("h2", { textContent: "The whole list" }),
    element("p", { textContent: "Free, new every day and without an account." }),
    element("ul", { className: "rows" }, listed.map(({ name, url }) =>
      element("li", {}, element("a", { href: url, textContent: name }),
        element("span", { className: "note", textContent: FILES[name] })))));
}

export async function emailPage(query, open) {
  const domain = domainOf(query);
  const [found, { items: files }] = await Promise.all([
    domain && ask(`/api/email/${encodeURIComponent(domain)}`).catch((error) => (
      { summary: `${words(error.message)}.` })),
    ask("/api/downloads").catch(() => ({ items: [] })),
  ]);
  const title = domain || "Is this email address disposable?";
  const hosting = { kind: "domain", id: domain, name: "Hosting and DNS" };
  const about = found?.summary ?? "Finds throwaway addresses, forwarding services and " +
    "mailbox providers. Only the part after the @ is sent.";
  return {
    title,
    nodes: [
      element("div", { className: "hero domain" }, heading({
        kind: "domain", title, lead: "Email domain", about,
        line: found?.type ? [hosting] : [],
      })),
      emailForm(domain, open),
      found?.type && foundSection(found),
      filesSection(files),
      meaningSection("What the types mean", TYPES),
      meaningSection("How sure the list is", EVIDENCE),
    ],
  };
}
