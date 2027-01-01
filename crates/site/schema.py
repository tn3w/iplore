# Copyright the iplore contributors
# SPDX-License-Identifier: MIT
# /// script
# dependencies = ["jsonschema==4.26.0"]
# ///
"""Asks a server the examples of its openapi.json and checks every answer against it."""

import json
import sys
from concurrent.futures import ThreadPoolExecutor
from itertools import chain
from urllib.error import HTTPError
from urllib.parse import quote
from urllib.request import Request, urlopen

from jsonschema import Draft202012Validator
from jsonschema.exceptions import best_match

SERVER = sys.argv[1] if len(sys.argv) > 1 else "https://ip.tn3w.dev"
THINGS = [
    "asn/3320",
    "company/deutsche-telekom-ag-de",
    "country/DE",
    "provider/nordvpn",
    "tld/de",
    "service/stripe",
    "category/hosting",
    "domain/google.com",
    "overview/all",
]
BATCH = "AS3320,1.1.1.1,8.8.8.0/24,google.com,country:DE,nonsense"


def ask(path, body=None):
    headers = {"User-Agent": "schema-check", "Content-Type": "text/plain"}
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


def lists_of(thing):
    page = ask(f"/api/{thing}" if thing != "overview/all" else "/api/overview")
    return [
        ("/api/{kind}/{id}/{list}", f"/api/{thing}/{name}") for name in page["lists"]
    ]


def check(path, asked, body=None):
    call = DOCUMENT["paths"][path]["post" if body else "get"]
    schema = {"components": COMPONENTS, **strict(answered(call))}
    try:
        answer = ask(asked, body)
    except HTTPError as error:
        # 502 means that a registry or name server of somebody else is silent
        return None if error.code == 502 else f"{asked}: {error}"
    error = best_match(Draft202012Validator(schema).iter_errors(answer))
    return error and f"{asked}: {error.json_path}: {error.message[:300]}"


DOCUMENT = ask("/openapi.json")
COMPONENTS = strict(DOCUMENT["components"])
if __name__ == "__main__":
    with ThreadPoolExecutor(8) as pool:
        lists = chain.from_iterable(pool.map(lists_of, THINGS))
        pages = [("/api/{kind}/{id}", f"/api/{thing}") for thing in THINGS[:7]]
        batch = ("/api/batch", f"/api/batch?q={quote(BATCH)}")
        calls = [*documented(), *pages, batch, *lists]
        problems = [it for it in pool.map(lambda call: check(*call), calls) if it]
    print(*problems, f"{len(calls)} answers, {len(problems)} wrong", sep="\n")
    sys.exit(bool(problems))
