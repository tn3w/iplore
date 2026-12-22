import { decide, isHosting } from "./decide.js";

export default {
  async fetch(request) {
    const address = request.headers.get("cf-connecting-ip");
    if (!address.includes(".")) return fetch(request);

    const [verdict, hosting] = await Promise.all([
      decide(address),
      isHosting(address).catch(() => false),
    ]);
    if (verdict === "block") return new Response("Forbidden", { status: 403 });

    const headers = new Headers(request.headers);
    headers.set("x-ip-verdict", verdict);
    headers.set("x-ip-hosting", String(hosting));
    return fetch(new Request(request, { headers }));
  },
};
