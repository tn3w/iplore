// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

import { code } from "./api.js";
import { ask, element, link, words } from "./dom.js";

const PARTS = /^(.+)\n+(?:(?!```)(.+)\n+)?```\w+\n([\s\S]+?)\n```/;
const LINK = /`([^`]+)`|\[(.+?)\]\((.+?)\)/g;
const RESULTS = {
  "IP address": ({ ip }) => ip,
  Country: ({ place }) => {
    const names = new Intl.DisplayNames(navigator.language, { type: "region" });
    return names.of(place.country.code);
  },
  Flag: ({ place }) => [...place.country.code].map((letter) =>
    String.fromCodePoint(letter.charCodeAt() + 127397)).join(""),
  "Country in a form": ({ place }) => place.country.name,
  "Phone prefix": ({ place }) => place.country.calling_code,
  Currency: ({ place }) => place.country.currency,
  "City and provider": ({ place, network }) =>
    [place.city?.name, place.country.name, network.operator.company]
      .map((fact) => fact ?? "unknown").join(", "),
  "Only in the EU": ({ place }) => (place.country.eu ? "Shown" : "Hidden"),
  "VPN, proxy or Tor": ({ abuse }) =>
    (abuse.anonymizer ? words(abuse.anonymizer) : "Hidden"),
  "Ask once per visit": ({ place }) => place.country.name,
  React: ({ place }) => place.country.name,
  "Without JavaScript": () => element("img", {
    src: "/badge/me.svg?show=company,country", alt: "Your IP address",
  }),
};

function sentence(text) {
  const parts = [];
  let end = 0;
  for (const { 0: found, index, 1: name, 2: title, 3: address } of text.matchAll(LINK)) {
    parts.push(text.slice(end, index),
      name ? element("code", { textContent: name }) : link(title, address));
    end = index + found.length;
  }
  return element("p", { className: "about" }, [...parts, text.slice(end)]);
}

function resultOf(title, facts) {
  try {
    return RESULTS[title](facts) ?? "Unknown";
  } catch {
    return "Unknown";
  }
}

function snippet(text, index) {
  const [, title, about, source] = PARTS.exec(text);
  const result = element("output", { textContent: "…" });
  facts.then((found) => result.replaceChildren(resultOf(title, found)));
  const id = `snippet-${index}`;
  const node = element("section", {},
    element("h2", { id, textContent: title }),
    element("div", { className: "snippet" }, about && sentence(about),
      element("p", { className: "result" }, "For you: ", result), code(source)));
  node.setAttribute("aria-labelledby", id);
  return node;
}

const facts = ask("/lookup").catch(() => ({}));
const page = await fetch("/snippets.md");
const [, ...texts] = (await page.text()).split("\n## ");
document.querySelector("main").append(...texts.map(snippet));
