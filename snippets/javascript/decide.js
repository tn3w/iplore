const RESOLVER = "https://cloudflare-dns.com/dns-query";
const HOSTING_ASNS =
  "https://raw.githubusercontent.com/tn3w/iplore/master/snippets/data/hosting_asns.txt";
const BLOCKLISTS = [
  "all.s5h.net",
  "bl.blocklist.de",
  "bl.fmb.la",
  "bl.spamcop.net",
  "dnsbl-1.uceprotect.net",
  "dnsbl.dronebl.org",
  "dnsbl.justspam.org",
];

let hostingAsns;

const loadHostingAsns = async () => {
  const response = await fetch(HOSTING_ASNS);
  if (!response.ok) throw new Error(`hosting list: ${response.status}`);
  return new Set((await response.text()).trim().split("\n").map(Number));
};

const ask = async (name, type) => {
  const response = await fetch(`${RESOLVER}?name=${name}&type=${type}`, {
    headers: { accept: "application/dns-json" },
    signal: AbortSignal.timeout(2000),
  });
  const { Answer: answers = [] } = await response.json();
  return answers.map(({ data }) => data.replaceAll('"', ""));
};

const reversed = (address) => address.split(".").reverse().join(".");

export const originAsn = async (address) => {
  const [text] = await ask(`${reversed(address)}.origin.asn.cymru.com`, "TXT");
  return text ? parseInt(text) : null;
};

export const isHosting = async (address) => {
  hostingAsns ??= await loadHostingAsns();
  return hostingAsns.has(await originAsn(address));
};

export const isTorExit = async (address) =>
  (await ask(`${reversed(address)}.dnsel.torproject.org`, "A")).includes("127.0.0.2");

export const decide = async (address) => {
  const questions = BLOCKLISTS.map((zone) => ask(`${reversed(address)}.${zone}`, "A"));
  const answers = await Promise.allSettled(questions);
  const isListed = ({ value = [] }) => value.some((it) => it.startsWith("127.0.0."));
  const votes = answers.filter(isListed).length;
  return ["allow", "challenge", "block"][Math.min(votes, 2)];
};
