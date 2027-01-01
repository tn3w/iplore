// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

import { ask, copy, element, link } from "./dom.js";

const ADDRESS = "https://ip.tn3w.dev/lookup/1.1.1.1";
const MCP = "https://ip.tn3w.dev/mcp";
const POSTMAN = "https://www.postman.com/tn3w-dev/tn3w/collection/"
  + "60993900-3bff541e-f669-4221-a410-90ee3b35fee1";
const CURSOR = `https://cursor.com/en/install-mcp?name=ip&config=${
  btoa(JSON.stringify({ url: MCP }))}`;
const VS_CODE = `https://vscode.dev/redirect/mcp/install?name=ip&config=${
  encodeURIComponent(JSON.stringify({ type: "http", url: MCP }))}`;

const EXAMPLES = {
  curl: [`curl ${ADDRESS}`],
  Python: ["pip install iplore", `import iplore

answer = iplore.lookup("1.1.1.1")
print(answer["network"]["operator"]["company"])`],
  JavaScript: ["npm install iplore-js", `import { Client } from "iplore-js";

const client = new Client();
const { network } = await client.lookup("1.1.1.1");
console.log(network.operator.company);`],
  "Web page": [`<script type="module">
  import { Client } from "https://cdn.jsdelivr.net/npm/iplore-js/dist/index.js";

  const client = new Client();
  const answer = await client.lookup(await client.myAddress());
  console.log(answer.place?.country?.name);
</script>`],
  Go: ["go get github.com/tn3w/iplore/go", `package main

import (
	"context"
	"fmt"
	"log"

	iplore "github.com/tn3w/iplore/go"
)

func main() {
	client := iplore.New()
	answer, err := client.Lookup(context.Background(), "1.1.1.1")
	if err != nil {
		log.Fatal(err)
	}
	fmt.Println(answer.Network.Operator.Company)
}`],
  Rust: ["cargo add iplore", `use iplore::Client;

fn main() -> iplore::api::Result<()> {
    let answer = Client::new().lookup("1.1.1.1")?;
    let network = answer.network.unwrap_or_default();
    let operator = network.operator.unwrap_or_default();
    println!("{:?}", operator.company);
    Ok(())
}`],
};

const KEYWORDS =
  "await|const|false|fn|from|func|if|import|let|new|nil|null|package|true|use";
const TOKENS = new RegExp([
  /(?<key>"(?:[^"\\]|\\.)*"(?=:))/,
  /(?<string>"(?:[^"\\]|\\.)*")/,
  /(?<number>(?<![\w./:-])-?\d+(?:\.\d+)?(?:e[+-]?\d+)?(?![\w.]))/,
  new RegExp(`(?<keyword>\\b(?:${KEYWORDS})\\b(?!\\())`),
  /(?<call><\/?[a-z]+|^(?:cargo|claude|curl|go|npm|pip)\b|\b\w+!?(?=\())/,
].map(({ source }) => source).join("|"), "gm");

function highlight(text) {
  const parts = [];
  let end = 0;
  for (const { 0: token, index, groups } of text.matchAll(TOKENS)) {
    const className = Object.keys(groups).find((name) => groups[name]);
    parts.push(text.slice(end, index),
      element("span", { className, textContent: token }));
    end = index + token.length;
  }
  return [...parts, text.slice(end)];
}

export function code(text) {
  const button = element("button", { type: "button", textContent: "Copy" });
  button.onclick = () => copy(text, "Code");
  return element("div", { className: "code" },
    element("pre", { tabIndex: 0 }, element("code", {}, highlight(text))), button);
}

function example([language, texts]) {
  return element("details", { name: "example", open: language === "curl" },
    element("summary", { textContent: language }), texts.map(code));
}

function liveAnswer() {
  const answer = element("details", { open: true },
    element("summary", { textContent: "Answer" }));
  answer.addEventListener("toggle", async () => {
    const response = await fetch("/lookup/1.1.1.1");
    const found = await response.json().catch(() => ({ message: "No answer" }));
    answer.append(code(JSON.stringify(found, null, 2)));
  }, { once: true });
  return answer;
}

export function apiSection() {
  return element("section", { id: "api", label: "API", className: "api" },
    element("div", {},
      element("h3", { textContent: "Use the API" }),
      element("p", { textContent: "Free, no key, JSON, open to every website." }),
      Object.entries(EXAMPLES).map(example), liveAnswer(),
      element("p", { className: "links" }, link("Documentation", "/docs"),
        link("Snippets", "/snippets"), link("Badges", "/badges"),
        link("Run in Postman", POSTMAN), link("OpenAPI", "/openapi.json"))),
    element("div", {},
      element("h3", { textContent: "Connect an agent by MCP" }),
      element("p", { textContent: "Nineteen reading tools, no login." }),
      element("p", { className: "links" }, link("Add to Cursor", CURSOR),
        link("Add to VS Code", VS_CODE)),
      element("p", { textContent: "Claude Code:" }),
      code(`claude mcp add --transport http ip ${MCP}`),
      element("p", { textContent: "Any other client:" }), code(MCP),
      element("p", { className: "links" }, link("Prompt for agents", "/llms.txt"),
        link("SKILL.md", "/.well-known/agent-skills/internet-research/SKILL.md"))));
}
