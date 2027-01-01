// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

import assert from "node:assert/strict";
import { createServer } from "node:http";
import { test } from "node:test";

import { ApiError, Client, open } from "../dist/index.js";

async function serve(replies, action) {
  const requests = [];
  const server = createServer(async (request, response) => {
    const [status, body, link] = replies[Math.min(requests.length, replies.length - 1)];
    let text = "";
    for await (const part of request) text += part;
    requests.push(request.url + text);
    const headers = { "retry-after": "0", ...(link && { link }) };
    response.writeHead(status, headers).end(body);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const baseUrl = `http://127.0.0.1:${server.address().port}`;
  try {
    await action(new Client({ baseUrl }), requests, baseUrl);
  } finally {
    server.close();
  }
}

test("slashes at the end of the base URL are ignored", () =>
  serve([[200, "[]"]], async (_, requests, baseUrl) => {
    await new Client({ baseUrl: `${baseUrl}///` }).lookup("1.1.1.1");
    assert.deepEqual(requests, ["/lookup/1.1.1.1"]);
  }));

test("calls build the documented URL", () =>
  serve([[200, '{"items": []}']], async (client, requests) => {
    await client.lookup("2606:4700::1");
    await client.websites({ category: "ipv6", not: "no_mail", page: 2, limit: 9 });
    await client.batch(["1.1.1.1,8.8.8.8", "AS3320"]);
    await client.page("company", "a/b c");
    await client.entries("asn", "1", "peers", 1, 1000);
    await client.lookup("");
    await client.myLookup();
    await client.companies({ category: "banking", country: "DE" });
    await client.checkEmail("someone@example.org");
    await client.checkEmails(["someone@example.org", "", "a.com"]);
    assert.deepEqual(requests, [
      "/lookup/2606%3A4700%3A%3A1",
      "/api/websites?category=ipv6&not=no_mail&page=2&limit=9",
      '/api/batch["1.1.1.1,8.8.8.8","AS3320"]',
      "/api/company/a%2Fb%20c",
      "/api/asn/1/peers?page=1&limit=1000",
      "/lookup/%20",
      "/lookup",
      "/api/companies?category=banking&country=DE",
      "/api/email/example.org",
      '/api/email["example.org","","a.com"]',
    ]);
  }));

test("a program can name itself", async () => {
  const agents = [];
  const server = createServer((request, response) => {
    agents.push(request.headers["user-agent"]);
    response.end("{}");
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const baseUrl = `http://127.0.0.1:${server.address().port}`;
  await new Client({ baseUrl, userAgent: "shop/1.0" }).lookup("1.1.1.1");
  server.close();
  assert.deepEqual(agents, ["shop/1.0"]);
});

test("search gives the entries of the answer", () =>
  serve([[200, '{"total": 1, "items": [{"id": "1"}]}']], async (client) => {
    assert.deepEqual(await client.search("one"), [{ id: "1" }]);
  }));

test("large batches are split", () =>
  serve([[200, '{"items": [{"kind": "ip"}]}']], async (client, requests) => {
    const answers = await client.batch(Array(2500).fill("1.1.1.1"));
    assert.equal(answers.length, 3);
    const sizes = requests.map((request) => request.split(",").length);
    assert.deepEqual(sizes, [1000, 1000, 500]);
  }));

test("items go through all pages", () => {
  const first = '{"next": "/api/websites?page=1", "items": [{"id": "a"}]}';
  const last = '{"next": null, "items": [{"id": "b"}]}';
  return serve([[200, first], [200, last]], async (client, requests) => {
    const names = [];
    for await (const item of client.items(await client.websites({}))) names.push(item.id);
    assert.deepEqual(names, ["a", "b"]);
    assert.equal(requests[1], "/api/websites?page=1");
  });
});

test("entry ids follow the pages", () => {
  const first = [200, "a.com\nb.com\n", '</second?page=1>; rel="next"'];
  return serve([first, [200, "c.com\n"]], async (client, requests) => {
    const ids = await client.entryIds("network", "1.1.1.0/24", "websites");
    assert.deepEqual(ids, ["a.com", "b.com", "c.com"]);
    assert.deepEqual(requests, [
      "/api/network/1.1.1.0/24/websites?format=txt",
      "/second?page=1",
    ]);
  });
});

test("temporary failures are retried", () =>
  serve([[503, "busy"], [200, '{"ptr": ["one"]}']], async (client, requests) => {
    assert.deepEqual(await client.lookup("1.1.1.1"), { ptr: ["one"] });
    assert.equal(requests.length, 2);
  }));

test("errors tell the code", () => {
  const body = '{"error": "unknown", "message": "nothing known about this"}';
  return serve([[404, body]], async (client, requests) => {
    await assert.rejects(client.domain("example.invalid"), (error) => {
      assert.ok(error instanceof ApiError);
      assert.deepEqual([error.status, error.code], [404, "unknown"]);
      return true;
    });
    assert.equal(requests.length, 1);
  });
});

test("a failed download of a database is an error", () =>
  serve([[404, ""]], async (_, __, baseUrl) => {
    await assert.rejects(open(`${baseUrl}/missing.ipl`), /download failed: 404/);
  }));

const live = process.env.IPLORE_LIVE;

test("live answers", { skip: !live }, async () => {
  const client = new Client({ baseUrl: live });
  const answers = await Promise.all([
    client.lookup("185.220.101.1"),
    client.myLookup(),
    client.search("cloudflare"),
    client.batch(["1.1.1.1", "AS3320"]),
    client.shared(["github.com", "npmjs.com"]),
    client.websites({ category: "ipv6", ending: "de" }),
    client.networks({ category: "hosting", country: "DE" }),
    client.companies({ category: "banking" }),
    client.path("AS3320", "github.com"),
    client.summary("1.1.1.1 GET /\n8.8.8.8 GET /"),
    client.report("https://example.pages.dev/login"),
    client.overview(),
    client.sources(),
    client.address("185.220.101.1"),
    client.listings("1.1.1.1"),
    client.network("140.82.121.0", 24),
    client.domain("github.com"),
    client.entryIds("domain", "github.com", "addresses"),
    client.registration("github.com"),
    client.detection("github.com"),
    client.similar("paypal.com"),
    client.check("github.com"),
    client.dns("github.com"),
    client.entries("asn", "3320", "prefixes", 1),
    client.myAddress(),
  ]);
  assert.ok(answers.every((answer) => Object.keys(answer).length > 0));
  await assert.rejects(client.lookup(""), { status: 400, code: "invalid_address" });
  assert.equal((await client.checkEmail("someone@yopmail.com")).is_disposable, true);
  const emails = await client.checkEmails(["yopmail.com", "", "gmail.com"]);
  const types = emails.map((email) => email.type);
  assert.deepEqual(types, ["disposable", undefined, "mailbox"]);
  assert.equal(await client.country("8.8.8.8"), "US");
  assert.deepEqual(await client.ptr("8.8.8.8"), ["dns.google"]);

  const database = await open(`${live}/downloads/iplore-country.ipl`);
  assert.equal(database.lookup("8.8.8.8").place.country.code, "US");
});
