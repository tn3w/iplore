// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

import { code } from "./api.js";
import { ask, element, nameOf, path, source, words } from "./dom.js";

const SITE = "https://ip.tn3w.dev";
const FIELDS = {
  ip: { company: "Company", asn: "Network", name: "Name", provider: "Provider",
    websites: "Websites", block: "Block", country: "Country" },
  network: { company: "Company", addresses: "Addresses", asn: "Network",
    country: "Country", websites: "Websites" },
  asn: { name: "Name", websites: "Websites", addresses: "IPv4 addresses",
    country: "Country", customers: "Customers", upstreams: "Upstreams", peers: "Peers",
    prefixes: "Announced blocks", registered: "Registered" },
  company: { networks: "Networks", websites: "Websites", addresses: "IPv4 addresses",
    founded: "Founded", country: "Country", employees: "Employees" },
  domain: { rank: "Popularity", network: "Network", dns: "DNS", mail: "Mail",
    services: "Services", linked: "Linked from networks" },
  country: { networks: "Networks", websites: "Websites", addresses: "IPv4 addresses",
    users: "Internet users" },
  provider: { countries: "Countries", cities: "Cities", addresses: "Addresses",
    networks: "Networks", purpose: "Provides", company: "Company" },
  service: { websites: "Websites", purpose: "Purpose", company: "Company" },
};
const STYLES = ["node", "grain", "split", "solid", "line"];
const CAN_GRAIN = ["split", "solid"];
const CHOICES = {
  size: ["badge", "card", "banner"], style: STYLES, theme: ["auto", "light", "dark"],
  corner: [0, 4, 8, 12],
};
const HEIGHTS = [20, 24, 28];
const WIDTHS = { card: [320, 420, 520], banner: [800, 1000, 1200] };
const USUAL = {
  badge: { style: "node", corner: 4, height: 20 },
  card: { style: "grain", corner: 8, width: 420 },
  banner: { style: "grain", corner: 8, width: 1200 },
};
const FORMATS = ["Markdown", "HTML", "Light and dark", "Address"];
const SAMPLES = {
  ip: "1.1.1.1", asn: "24940", domain: "github.com",
  company: "hetzner-online-gmbh-de", network: "193.99.144.0/24", service: "openai",
  country: "DE",
};

const VISITOR = { kind: "ip", id: "me", name: "Your IP address" };

const $ = (id) => document.getElementById(id);
const sample = (kind) => ({ kind, id: SAMPLES[kind] });

function address(thing, options = {}) {
  const usual = { size: "badge", theme: "auto", ...USUAL[options.size ?? "badge"] };
  const changed = Object.entries(options).filter(([name, value]) =>
    value != null && value !== "" && value !== usual[name]);
  const query = new URLSearchParams(changed).toString().replaceAll("%2C", ",");
  const place = thing === VISITOR
    ? "/badge/me" : source(thing).replace("/api", "/badge");
  return `${place}.svg${query && "?"}${query}`;
}

function picture(thing, options) {
  return element("img", {
    loading: "lazy", src: address(thing, options), alt: nameOf(thing),
  });
}

const grounds = (draw) => ["light", "dark"].map((theme) =>
  element("div", { className: `ground ${theme}` }, draw(theme)));

const sheet = (title, ...nodes) =>
  element("figure", { className: "sheet" },
    element("figcaption", {}, element("code", { textContent: title })), nodes);

const state = { thing: sample("asn"), size: "banner", theme: "auto", format: "Markdown" };

function options(theme = state.theme) {
  const { size, style, show, label, color, corner, height, width, grain, dot } = state;
  const canGrain = CAN_GRAIN.includes(style ?? USUAL[size].style);
  return {
    size, style, theme, show, label, color, corner,
    height: size === "badge" ? height : null, width: size === "badge" ? null : width,
    grain: canGrain ? grain : null, dot,
  };
}

function embedded() {
  const page = SITE + (state.thing === VISITOR ? "/" : path(state.thing));
  const name = (state.label || nameOf(state.thing)).replace(/[[\]<>"&]/g, "");
  const picture = (theme) => SITE + address(state.thing, options(theme));
  const html = (theme) => picture(theme).replaceAll("&", "&amp;");
  return {
    Markdown: `[![${name}](${picture()})](${page})`,
    HTML: `<a href="${page}">\n  <img src="${html()}" alt="${name}">\n</a>`,
    "Light and dark": `<a href="${page}">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="${html("dark")}">
    <img src="${html("light")}" alt="${name}">
  </picture>
</a>`,
    Address: picture(),
  }[state.format];
}

function choice(type, name, value, checked, text = value) {
  return element("label", {},
    element("input", { type, name, value, checked }),
    element("span", { textContent: text }));
}

function group(title, ...choices) {
  return element("fieldset", {}, element("legend", { textContent: title }),
    element("div", { className: "choices" }, choices));
}

const oneOf = (title, name, values, current) =>
  group(title, values.map((it) => choice("radio", name, it, it === current)));

function shownFields() {
  return state.show?.split(",") ?? [];
}

function drawForm() {
  const { thing, size, style, show, label, color, grain, dot } = state;
  const usual = USUAL[size];
  const names = Object.entries(FIELDS[thing.kind]);
  const about = element("input", {
    name: "thing", type: "search", value: thing === VISITOR ? "me" : nameOf(thing),
    spellcheck: false, autocapitalize: "none", placeholder: "IP, domain, name, me",
  });
  const text = element("input", {
    name: "label", type: "text", value: label ?? "", maxLength: 40,
    placeholder: "Its name",
  });
  const picker = element("input", {
    name: "color", type: "color", value: `#${color ?? "2448e8"}`, label: "Colour",
  });
  $("options").replaceChildren(
    element("label", { className: "wide-field" }, "About", about),
    group("", choice("checkbox", "visitor", "me", thing === VISITOR, "Whoever sees it")),
    ...["size", "style", "theme"].map((name) =>
      oneOf(words(name), name, CHOICES[name], state[name] ?? usual[name])),
    group(show ? "Fields, in your order" : "Fields: chosen for you",
      names.map(([key, name]) =>
        choice("checkbox", "show", key, shownFields().includes(key), name))),
    element("label", { className: "wide-field" }, "Label", text),
    oneOf("Corners", "corner", CHOICES.corner, state.corner ?? usual.corner),
    size === "badge"
      ? oneOf("Height", "height", HEIGHTS, state.height ?? usual.height)
      : oneOf("Width", "width", WIDTHS[size], state.width ?? usual.width),
    group("More",
      choice("checkbox", "dot", "dot", dot !== "no", "Dot"),
      CAN_GRAIN.includes(style ?? usual.style) &&
        choice("checkbox", "grain", "grain", grain === "yes", "Grain"),
      choice("checkbox", "own", "own", Boolean(color), "Own colour"), color && picker));
}

function draw() {
  $("preview").replaceChildren(...grounds((theme) =>
    picture(state.thing, options(state.theme === "auto" ? theme : state.theme))));
  $("formats").replaceChildren(...FORMATS.map((it) =>
    choice("radio", "format", it, it === state.format)));
  $("code").replaceChildren(code(embedded()));
}

async function find(text) {
  if (text.trim().toLowerCase() === "me") return VISITOR;
  const kinds = Object.keys(FIELDS).join(",");
  const query = new URLSearchParams({ q: text, kind: kinds });
  return (await ask(`/api/search?${query}`).catch(() => null))?.items[0];
}

async function choose(text) {
  const thing = await find(text);
  if (thing) Object.assign(state, { thing, show: null });
  drawForm();
  draw();
}

function toggled(key) {
  const shown = shownFields();
  const next = shown.includes(key) ? shown.filter((it) => it !== key) : [...shown, key];
  const most = state.size === "card" ? 6 : 4;
  return next.slice(-most).join() || null;
}

function change({ target: { name, value, checked, type } }) {
  if (name === "thing") return;
  const isNumber = ["corner", "height", "width"].includes(name);
  if (name === "show") state.show = toggled(value);
  else if (name === "visitor") {
    Object.assign(state, { thing: checked ? VISITOR : sample("asn"), show: null });
  } else if (name === "dot") state.dot = checked ? null : "no";
  else if (name === "grain") state.grain = checked ? "yes" : null;
  else if (name === "own") state.color = checked ? "2448e8" : null;
  else if (name === "color") state.color = value.slice(1);
  else state[name] = isNumber ? Number(value) : value;
  if (name === "size") {
    Object.assign(state, {
      show: null, style: null, corner: null, width: null, grain: null,
    });
  }
  draw();
  if (["radio", "checkbox"].includes(type)) {
    drawForm();
    $("options").querySelector(`[name="${name}"][value="${value}"]`)?.focus();
  }
}

function examples() {
  const small = ["ip", "asn", "domain", "company", "network", "service"];
  $("badge").append(...STYLES.map((style) => sheet(style, grounds((theme) =>
    small.map((kind) => picture(sample(kind), { style, theme }))))));

  const large = { node: "ip", grain: "domain", split: "network", solid: "company",
    line: "country" };
  for (const size of ["card", "banner"]) {
    $(size).append(...STYLES.map((style) => sheet(style, grounds((theme) =>
      picture(sample(large[style]), { size, style, theme })))));
  }

  const other = (name, text, color) => element("span", { className: "other" },
    name, element("b", { className: color, textContent: text }));
  $("readme").append(...grounds((theme) => element("article", {},
    picture(sample("domain"), { size: "banner", theme, width: 800 }),
    element("strong", { textContent: "my-server" }),
    element("p", {}, other("build", "passing", "green"), other("license", "MIT", "blue"),
      picture(sample("domain"), { theme }),
      picture(sample("asn"), { theme, show: "name", label: "Hosted at" }),
      picture(sample("country"), { theme, show: "networks", style: "split" })),
    element("p", {}, "Runs at ",
      picture(sample("asn"), { theme, show: "name", style: "line" }), " with DNS by ",
      picture(sample("ip"), { theme, show: "company", style: "line" })))));

  const show = "company,country";
  $("visitor").append(
    sheet("/badge/me.svg?show=company,country", grounds((theme) =>
      ["node", "split", "solid"].map((style) =>
        picture(VISITOR, { show, style, theme, height: 28 })))),
    sheet("/badge/me.svg?size=card", grounds((theme) =>
      picture(VISITOR, { size: "card", theme }))));
  $("fields").append(...Object.entries(FIELDS).map(([kind, names]) =>
    element("tr", {}, element("td", {}, element("code", { textContent: kind })),
      element("td", { textContent: Object.keys(names).join(", ") }))));
}

$("options").addEventListener("input", change);
$("options").addEventListener("change", ({ target: { name, value } }) => {
  if (name === "thing" && value.trim()) choose(value);
});
$("options").addEventListener("submit", (event) => event.preventDefault());
$("formats").addEventListener("input", change);
const asked = new URLSearchParams(location.search).get("q");
if (asked) await choose(asked);
else {
  drawForm();
  draw();
}
examples();
