// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

import { element, entity, full, outside, short, words } from "./dom.js";

const regions = new Intl.DisplayNames("en", { type: "region" });
const currencies = new Intl.DisplayNames("en", { type: "currency" });
const languages = new Intl.DisplayNames("en", { type: "language" });
const dates = new Intl.DateTimeFormat("en", { dateStyle: "medium", timeZone: "UTC" });

export const filterNames = (filters, isBlocked) =>
  filters.filter((filter) => filter.is_blocked === isBlocked).map(({ name }) => name);

export const blocklistNames = (blocklists, isListed) =>
  blocklists.filter((it) => it.is_listed === isListed).map(({ name }) => name);

const CONTINENTS = {
  AF: "Africa", AN: "Antarctica", AS: "Asia", EU: "Europe", NA: "North America",
  OC: "Oceania", SA: "South America",
};
const REGISTRIES = {
  afrinic: "AFRINIC", apnic: "APNIC", arin: "ARIN", lacnic: "LACNIC",
  ripe: "RIPE NCC", ripencc: "RIPE NCC",
};
const WIKIDATA = "https://www.wikidata.org/wiki/";
const HOST = /^[\w-]+(\.[\w-]+)+$/;

const isLink = (value) => Boolean(value?.kind && value.id);
const percent = (value) => `${value.toFixed(value < 10 ? 1 : 0)}%`;
const rank = (value) => `#${full(value)}`;
const mono = (value) => element("span", { className: "mono", textContent: value });

const isHost = (text) => HOST.test(text);
export const bits = (bytes) => `${short((bytes * 8) / 1e6)} Mbit/s`;
const networksBehind = (cone) => cone > 0 && `${full(cone)} networks behind it`;

/** What a link tells besides its name. */
export function noteOf(link) {
  const { from, to, distance_km: distance, country_share_percent: share } = link;
  const moved = from && to ? `${from} to ${to}` : from ? `from ${from}` : to && `to ${to}`;
  const facts = [
    link.rank && `#${full(link.rank)}`, networksBehind(link.cone),
    link.rpki && `RPKI ${link.rpki}`, link.purpose, link.region, link.handle,
    distance != null && `${full(distance)} km`, share != null && `${share}% of the country`,
    [link.date, moved].filter(Boolean).join(" "),
    link.is_exit != null && (link.is_exit ? "exit" : "relay"),
    link.bytes_per_second && bits(link.bytes_per_second),
  ];
  return facts.filter(Boolean).join(", ");
}

export const megabytes = (bytes) => `${short(bytes / 1e6)} MB`;
export const day = (seconds) => dates.format(seconds * 1000);

export const dayOf = (date) =>
  date && dates.format(new Date(date)).replaceAll(" ", "\u00a0");

export const registryName = (id) => REGISTRIES[id.toLowerCase()] ?? id;

export const countryName = (code) => regions.of(code);

export function country(code) {
  if (!/^[A-Z]{2}$/i.test(code)) return String(code);
  const id = code.toUpperCase();
  return entity({ kind: "country", id, name: regions.of(id) });
}

function attempt(names, code) {
  try {
    return names.of(code);
  } catch {
    return code;
  }
}

function spoken(codes) {
  const known = String(codes).split(",").map((code) => attempt(languages, code.trim()));
  return known.join(", ");
}

function website(address) {
  const host = String(address).replace(/^https?:\/\//i, "").split("/")[0];
  const name = host.replace(/^www\./, "");
  if (!isHost(name)) return String(address);
  return entity({ kind: "domain", id: name });
}

function page(address) {
  return /^https?:\/\//i.test(address) ? outside("Open", address) : String(address);
}

export function mail(address) {
  if (!/^[^\s@?]+@[^\s@?]+$/.test(address)) return String(address);
  return element("a", { href: `mailto:${address}`, textContent: address });
}

const RISKS = [[0.7, "high"], [0.4, "raised"], [0.2, "moderate"], [0, "low"]];
const TIERS = {
  1: "1, reaches everyone without paying", 2: "2, buys some connections",
  3: "3, buys all connections",
};

function risk(value) {
  const [bar, number] = meter(value);
  const [, level] = RISKS.find(([least]) => value >= least);
  return [bar, `${number}, ${level}`];
}

function meter(value) {
  const bar = element("span", { className: "meter" });
  bar.style.setProperty("--share", value);
  return [bar, value.toFixed(2)];
}

function position({ latitude, longitude, accuracy }) {
  const marker = `mlat=${latitude}&mlon=${longitude}`;
  const place = `#map=10/${latitude}/${longitude}`;
  const point = `${latitude.toFixed(2)}, ${longitude.toFixed(2)}`;
  const link = outside(point, `https://www.openstreetmap.org/?${marker}${place}`);
  return [link, accuracy ? ` within ${full(accuracy)} km` : null];
}

function filterScore({ blocked, checked }) {
  const [bar] = meter(blocked / checked);
  return [bar, `${blocked} of ${checked} block it`];
}

function blocklistScore({ listed, checked }) {
  const [bar] = meter(listed / checked);
  return [bar, `${listed} of ${checked} list it`];
}

export function checksOf(host) {
  const query = encodeURIComponent(host);
  return [
    { name: "Google Safe Browsing", note: "What Chrome, Firefox and Safari use",
      url: `https://transparencyreport.google.com/safe-browsing/search?url=${query}` },
    { name: "VirusTotal", note: "Dozens of antivirus engines and blocklists",
      url: `https://www.virustotal.com/gui/domain/${query}` },
    { name: "urlscan.io", note: "Earlier scans with screenshots",
      url: `https://urlscan.io/domain/${query}` },
  ];
}

const checks = (host) => checksOf(host).flatMap(({ name, url }, index) =>
  [index > 0 && ", ", outside(name, url)]);

function duration(days) {
  if (Math.abs(days) < 730) return `${full(days)} ${days === 1 ? "day" : "days"}`;
  return `${Math.floor(Math.abs(days) / 365.25)} years`;
}

const FORMATS = {
  age_days: duration,
  expires_in_days: (value) => (value < 0 ? "Expired" : duration(value)),
  registrar_url: page,
  asn: (value) => (isLink(value) ? entity(value) : `AS${value}`),
  abuse_email: mail,
  accuracy: (value) => `${full(value)} km`,
  addresses_per_person: (value) => value.toFixed(2),
  built: dayOf,
  capacity_mbps: (value) => `${(value / 1e6).toFixed(1)} Tbit/s`,
  confidence: percent,
  country_confidence: percent,
  continent: (value) => CONTINENTS[value] ?? value,
  country: (value) => (isLink(value) ? entity(value) : country(value)),
  country_share_percent: percent,
  currency: (value) => attempt(currencies, value),
  employees: full,
  employees_year: String,
  founded: String,
  handle: mono,
  languages: spoken,
  last_seen_days: (value) => (value > 1 ? `within ${value} days` : "today"),
  live_blocklists: blocklistScore,
  look_up_at: checks,
  network_risk: risk,
  operator_country: country,
  position,
  prefix: (value) => `/${value}`,
  rank,
  rank_chrome: (value) => `top ${full(value)}`,
  rank_common_crawl: rank,
  rank_majestic: rank,
  rank_tranco: rank,
  rank_umbrella: rank,
  registered_country: country,
  registry: registryName,
  reverse_file: (value) => element("a", { href: value, textContent: "Text file" }),
  address_risk: risk,
  risk,
  security_filters: filterScore,
  sender_policy: mono,
  since: String,
  square_kilometers: (value) => full(Math.round(value)),
  tier: (value) => TIERS[value] ?? value,
  top_level_domain: (value) => entity({ kind: "tld", id: value, name: `.${value}` }),
  visibility: (value) => `${value}% of peers`,
  website,
  wikidata: (value) => outside(value, `${WIKIDATA}${encodeURIComponent(value)}`),
  world_share_percent: percent,
  year: String,
};
const WORDED = ["category", "evidence", "flags", "description",
  "industry", "operator_category", "purpose", "report_action", "anonymizer",
  "status", "threat", "type", "unanswered", "user_type"];

function plain(value) {
  if (isLink(value)) return entity(value);
  if (typeof value === "boolean") return value ? "Yes" : "No";
  return typeof value === "number" ? full(value) : String(value);
}

export function present(key, value) {
  if (Object.hasOwn(FORMATS, key)) return FORMATS[key](value);
  if (!Array.isArray(value)) return WORDED.includes(key) ? words(value) : plain(value);
  if (value.every(isLink)) return value.map(entity);
  return value.map(WORDED.includes(key) ? words : String).join(", ");
}
