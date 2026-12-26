// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

const HOSTING_ASNS =
  "https://raw.githubusercontent.com/tn3w/iplore/master/snippets/data/hosting_asns.txt";
const DAY = 86400;

const isHosting = async (asn) => {
  const response = await fetch(HOSTING_ASNS, { cf: { cacheTtl: DAY } });
  return response.ok && (await response.text()).split("\n").includes(String(asn));
};

const suspicions = async ({ headers, cf }) => {
  const isBrowser = headers.get("user-agent")?.startsWith("Mozilla/") ?? false;
  const checks = {
    "hosting": await isHosting(cf.asn),
    "tor": cf.country === "T1",
    "no browser": !isBrowser,
    "no language": isBrowser && !headers.has("accept-language"),
    "no fetch metadata": isBrowser && !headers.has("sec-fetch-mode"),
    "old protocol": isBrowser && cf.httpProtocol === "HTTP/1.1",
  };
  return Object.keys(checks).filter((name) => checks[name]);
};

export default {
  async fetch(request) {
    const found = await suspicions(request);
    if (found.length > 2) return new Response("Forbidden", { status: 403 });

    const headers = new Headers(request.headers);
    headers.set("x-suspicions", found.join(", "));
    return fetch(new Request(request, { headers }));
  },
};
