import { ask, copy, element } from "./dom.js";

const ADDRESS = "https://ip.tn3w.dev/lookup/1.1.1.1";
const MCP = "https://ip.tn3w.dev/mcp";
const POSTMAN = "https://www.postman.com/tn3w-dev/tn3w/collection/"
  + "60993900-3bff541e-f669-4221-a410-90ee3b35fee1";
const CURSOR = `https://cursor.com/en/install-mcp?name=ip&config=${
  btoa(JSON.stringify({ url: MCP }))}`;
const VS_CODE = `https://vscode.dev/redirect/mcp/install?name=ip&config=${
  encodeURIComponent(JSON.stringify({ type: "http", url: MCP }))}`;

const EXAMPLES = {
  curl: `curl ${ADDRESS}`,
  Python: `import requests

answer = requests.get("${ADDRESS}").json()
print(answer["network"]["operator"]["company"])`,
  JavaScript: `const response = await fetch("${ADDRESS}");
const answer = await response.json();
console.log(answer.network.operator.company);`,
  Go: `package main

import (
	"encoding/json"
	"fmt"
	"log"
	"net/http"
)

func main() {
	response, err := http.Get("${ADDRESS}")
	if err != nil {
		log.Fatal(err)
	}
	defer response.Body.Close()

	var answer struct {
		Network struct {
			Operator struct{ Company string }
		}
	}
	if err := json.NewDecoder(response.Body).Decode(&answer); err != nil {
		log.Fatal(err)
	}
	fmt.Println(answer.Network.Operator.Company)
}`,
};

const link = (textContent, href) => element("a", { textContent, href });

function code(text) {
  const button = element("button", { type: "button", textContent: "Copy" });
  button.onclick = () => copy(text, "Code");
  return element("div", { className: "code" },
    element("pre", { tabIndex: 0 }, element("code", { textContent: text })), button);
}

function example([language, text]) {
  return element("details", { name: "example", open: language === "curl" },
    element("summary", { textContent: language }), code(text));
}

function liveAnswer() {
  const answer = element("details", { open: true },
    element("summary", { textContent: "Answer" }));
  answer.addEventListener("toggle", async () => {
    const found = await ask("/lookup/1.1.1.1").catch(({ message }) => ({ message }));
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
        link("Run in Postman", POSTMAN), link("OpenAPI", "/openapi.json"))),
    element("div", {},
      element("h3", { textContent: "Connect an agent by MCP" }),
      element("p", { textContent: "Ten reading tools, no login." }),
      element("p", { className: "links" }, link("Add to Cursor", CURSOR),
        link("Add to VS Code", VS_CODE)),
      element("p", { textContent: "Claude Code:" }),
      code(`claude mcp add --transport http ip ${MCP}`),
      element("p", { textContent: "Any other client:" }), code(MCP),
      element("p", { className: "links" }, link("Prompt for agents", "/llms.txt"),
        link("SKILL.md", "/.well-known/agent-skills/internet-research/SKILL.md"))));
}
