# Copyright the iplore contributors
# SPDX-License-Identifier: MIT
# /// script
# dependencies = ["jsonschema==4.26.0"]
# ///
"""Checks the answers of a server against its openapi.json: [address] [seed]

Asks the examples and filters of the file, then random things that the answers link to,
others every day. The same seed asks the same things again."""

import json
import random
import sys
from concurrent.futures import ThreadPoolExecutor
from datetime import date
from urllib.error import HTTPError
from urllib.parse import quote, unquote
from urllib.request import Request, urlopen

from jsonschema import Draft202012Validator
from jsonschema.exceptions import best_match

SERVER = sys.argv[1] if len(sys.argv) > 1 else "https://ip.tn3w.dev"
PAGES = {
    "ip": "/api/ip/{address}",
    "domain": "/api/domain/{name}",
    "email": "/api/email/{address}",
    "network": "/api/network/{address}/{length}",
}
PAGE, LIST = "/api/{kind}/{id}", "/api/{kind}/{id}/{list}"
OF_EACH_KIND = 40
LISTS = 150
SILENT = ("no_answer", "too_many_live_questions")


def ask(path, body=None):
    headers = {"User-Agent": "schema-check", "Content-Type": "text/plain"}
    # other addresses for the same, or Cloudflare answers as before the last deploy
    path += ("&" if "?" in path else "?") + "&" * random.randint(1, 120)
    request = Request(SERVER + path, body and body.encode(), headers)
    with urlopen(request, timeout=60) as response:
        return json.load(response)


def strict(schema, is_whole=True):
    """Refuses fields without a description, which the published schema allows."""
    if isinstance(schema, list):
        return [strict(part) for part in schema]
    if not isinstance(schema, dict):
        return schema
    found = {name: strict(part) for name, part in schema.items()}
    if "allOf" in schema:
        # each part alone would refuse the fields of the others
        found["allOf"] = [strict(resolve(part), False) for part in schema["allOf"]]
    has_fields = "type" in schema and isinstance(schema.get("properties"), dict)
    if is_whole and (has_fields or "allOf" in schema):
        found.setdefault("unevaluatedProperties", False)
    return found


def resolve(part):
    found = DOCUMENT if "$ref" in part else part
    for name in part.get("$ref", "").split("/")[1:]:
        found = found[name]
    return found


def examples(parameter):
    several = parameter.get("examples", {}).values()
    values = [example["value"] for example in several] or [parameter.get("example")]
    texts = [",".join(it) if isinstance(it, list) else str(it) for it in values]
    return parameter, [quote(text, safe="") for text in texts]


def requests(path, call):
    """One request for each example, with all parameters that are needed."""
    parameters = map(resolve, call.get("parameters", []))
    # lists of websites, networks and companies need any one filter
    needed = [
        examples(parameter)
        for parameter in parameters
        if parameter.get("required") or parameter["name"] == "category"
    ]
    for index in range(max((len(values) for _, values in needed), default=1)):
        asked = path
        for parameter, values in needed:
            value = values[min(index, len(values) - 1)]
            if parameter["in"] == "path":
                asked = asked.replace(f"{{{parameter['name']}}}", value)
            else:
                asked += f"?{parameter['name']}={value}"
        yield asked


def answered(call):
    content = call["responses"].get("200", {}).get("content", {})
    return content.get("application/json", {}).get("schema")


def documented():
    for path, calls in DOCUMENT["paths"].items():
        for call in calls.values():
            # without an address /lookup is about whoever runs this
            if not isinstance(call, dict) or not answered(call) or path == "/lookup":
                continue
            body = call.get("requestBody", {}).get("content", {}).get("text/plain", {})
            for asked in requests(path, call):
                yield path, asked, body.get("example")


def filtered():
    """Every value of the filters that the file names."""
    for path, calls in DOCUMENT["paths"].items():
        for parameter in map(resolve, calls.get("get", {}).get("parameters", [])):
            schema = resolve(parameter.get("schema", {}))
            values = resolve(schema.get("items", {})).get("enum", [])
            if parameter["name"] == "category":
                yield from ((path, f"{path}?category={value}") for value in values)


def links(value):
    parts = value.values() if isinstance(value, dict) else value
    if isinstance(value, dict) and value.get("kind") and value.get("id"):
        yield value["kind"], value["id"]
    if isinstance(value, dict | list):
        for part in parts:
            yield from links(part)


def sampled(answers):
    """Random pages of every kind that the answers link to, and a batch of them all."""
    found = {}
    for kind, thing in set(links(answers)):
        found.setdefault(kind, []).append(quote(thing, safe="/:"))
    found.pop("overview", None)
    everything = []
    for kind, things in sorted(found.items()):
        for thing in RANDOM.sample(sorted(things), min(len(things), OF_EACH_KIND)):
            everything.append(f"{kind}:{unquote(thing)}")
            yield PAGES.get(kind, PAGE), f"/api/{kind}/{thing}"
    yield "/api/batch", "/api/batch", json.dumps(everything)


def lists(answers):
    found = [
        (LIST, f"/api/{page['kind']}/{quote(page['id'])}/{name}")
        for page in answers
        if page and isinstance(page.get("lists"), dict)
        for name in page["lists"]
    ]
    return RANDOM.sample(found, min(len(found), LISTS))


def check(path, asked, body=None):
    call = DOCUMENT["paths"][path]["post" if body else "get"]
    schema = {"components": COMPONENTS, **strict(answered(call))}
    try:
        answer = ask(asked, body)
    except HTTPError as error:
        reason = error.read().decode()
        # a registry or name server of somebody else did not answer
        is_silent = error.code == 502 or any(code in reason for code in SILENT)
        return None, None if is_silent else f"{asked}: {error.code} {reason[:200]}"
    error = best_match(Draft202012Validator(schema).iter_errors(answer))
    return answer, error and f"{asked}: {error.json_path}: {error.message[:300]}"


def check_all(calls):
    with ThreadPoolExecutor(8) as pool:
        results = list(pool.map(lambda call: check(*call), calls))
    PROBLEMS.extend(problem for _, problem in results if problem)
    print(len(results), "answers checked")
    return [answer for answer, _ in results]


DOCUMENT = ask("/openapi.json")
COMPONENTS = strict(DOCUMENT["components"])
PROBLEMS = []
SEED = sys.argv[2] if len(sys.argv) > 2 else str(date.today())
RANDOM = random.Random(SEED)

pages = check_all(sampled(check_all([*documented(), *filtered()])))
check_all(lists(pages))
print(*PROBLEMS, f"{len(PROBLEMS)} wrong, seed {SEED}", sep="\n")
sys.exit(bool(PROBLEMS))
