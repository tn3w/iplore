// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

const RESOLVER = "https://cloudflare-dns.com/dns-query";
const BLOCKLISTS = [
  "all.s5h.net",
  "bl.blocklist.de",
  "bl.fmb.la",
  "bl.spamcop.net",
  "dnsbl-1.uceprotect.net",
  "dnsbl.dronebl.org",
  "rbl.interserver.net",
];

const ask = async (name, type) => {
  const response = await fetch(`${RESOLVER}?name=${name}&type=${type}`, {
    headers: { accept: "application/dns-json" },
    signal: AbortSignal.timeout(2000),
  });
  const { Answer: answers = [] } = await response.json();
  return answers.map(({ data }) => data.replaceAll('"', ""));
};

const fullIpv6 = (address) => {
  const [left, right = ""] = address.split("::");
  const [start, end] = [left, right].map((it) => (it ? it.split(":") : []));
  const zeros = Array(8 - start.length - end.length).fill("0");
  return [...start, ...zeros, ...end].map((it) => it.padStart(4, "0")).join("");
};

export const reversed = (address) => {
  const isIpv6 = address.includes(":");
  const parts = isIpv6 ? [...fullIpv6(address)] : address.split(".");
  return parts.reverse().join(".");
};

export const originAsn = async (address) => {
  const zone = address.includes(":") ? "origin6" : "origin";
  const [text] = await ask(`${reversed(address)}.${zone}.asn.cymru.com`, "TXT");
  return text ? parseInt(text) : null;
};

export const isTorExit = async (address) =>
  (await ask(`${reversed(address)}.dnsel.torproject.org`, "A")).includes("127.0.0.2");

export const blocklistVotes = async (address) => {
  const questions = BLOCKLISTS.map((zone) => ask(`${reversed(address)}.${zone}`, "A"));
  const answers = await Promise.allSettled(questions);
  const isListed = ({ value = [] }) => value.some((it) => it.startsWith("127.0.0."));
  return answers.filter(isListed).length;
};
