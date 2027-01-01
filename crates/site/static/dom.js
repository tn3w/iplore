// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

const PATHS = { country: "place" };
const SPELLINGS = {
  asn: "ASN", caa: "CAA", cdn: "CDN", dns: "DNS", dnssec: "DNSSEC", dmarc: "DMARC",
  vpn: "VPN", rpki: "RPKI", ipv4: "IPv4", ipv6: "IPv6", "mta sts": "MTA-STS",
  spf: "SPF", tls: "TLS", tor: "Tor",
};
const SPELLED = new RegExp(`\\b(${Object.keys(SPELLINGS).join("|")})\\b`, "g");

const numbers = new Intl.NumberFormat("en");
const shortNumbers = new Intl.NumberFormat("en", {
  notation: "compact",
  maximumFractionDigits: 1,
});

export const full = (number) => numbers.format(number);
export const short = (number) => shortNumbers.format(number);

const isKnown = (_, value) => value ?? undefined;

/** Leaves out every null: the pages only show what is known. */
export async function ask(address, options) {
  const response = await fetch(address, options);
  const text = await response.text();
  try {
    const answer = JSON.parse(text, isKnown);
    if (response.ok) return answer;
    throw new Error(answer.message);
  } catch (error) {
    throw error instanceof SyntaxError ? new Error("No answer") : error;
  }
}

export function element(tag, properties = {}, ...children) {
  const { role, label, ...rest } = properties;
  const node = Object.assign(document.createElement(tag), rest);
  if (role) node.setAttribute("role", role);
  if (label) node.setAttribute("aria-label", label);
  node.append(...children.flat(2).filter(Boolean));
  return node;
}

export function path({ kind, id }) {
  const parts = kind === "network" ? id.split("/") : [id];
  const encoded = parts.map((part) => encodeURIComponent(part).replaceAll("%3A", ":"));
  return `/${[PATHS[kind] ?? kind, ...encoded].join("/")}`;
}

export function source({ kind, id }) {
  return `/api/${kind}/${id.split("/").map(encodeURIComponent).join("/")}`;
}

export const withQuery = (address, ...things) =>
  `${address}?q=${encodeURIComponent(things.join())}`;

export const withFormat = (address, format = "csv") =>
  `${address}${address.includes("?") ? "&" : "?"}format=${format}`;

export function words(text) {
  const spaced = String(text ?? "").replaceAll("_", " ");
  const spelled = spaced.replace(SPELLED, (word) => SPELLINGS[word]);
  return spelled.charAt(0).toUpperCase() + spelled.slice(1);
}

export const dot = (kind) => element("i", { className: `dot ${kind}` });

export function nameOf({ kind, id, name }) {
  if (kind === "category") return words(name || id);
  if (name) return name;
  return { tld: `.${id}`, asn: `AS${id}` }[kind] ?? id;
}

export const isNumeric = ({ kind }) => kind === "ip" || kind === "network";

export const link = (textContent, href) => element("a", { textContent, href });

export function entity(link) {
  const name = element("span", {
    className: isNumeric(link) ? "name mono" : "name",
    textContent: nameOf(link),
  });
  const number = link.kind === "asn" && link.name &&
    element("span", { className: "mono id", textContent: `AS${link.id}` });
  const label = element("span", {}, name, number && [" ", number]);
  return element("a", { className: "entity", href: path(link) }, dot(link.kind), label);
}

export function outside(text, href) {
  return element("a", { href, rel: "noopener nofollow", textContent: text });
}

export function notify(message) {
  const status = document.querySelector("#status");
  status.className = "toast";
  status.textContent = message;
  clearTimeout(notify.timer);
  notify.timer = setTimeout(() => {
    status.className = "hidden";
    status.textContent = "";
  }, 4000);
}

export async function copy(text, what) {
  const copied = await navigator.clipboard.writeText(text).then(() => true, () => false);
  notify(copied ? `${what} copied` : "The browser did not allow copying");
}
