# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import json
import sys
from functools import cache
from ipaddress import ip_address, ip_network
from urllib.request import Request, urlopen

GOOGLE = "https://developers.google.com/static/crawling/ipranges/common-crawlers.json"
CRAWLERS = {
    "Googlebot": GOOGLE,
    "bingbot": "https://www.bing.com/toolbox/bingbot.json",
    "Applebot": "https://search.developer.apple.com/applebot.json",
    "DuckDuckBot": "https://duckduckgo.com/duckduckbot.json",
    "GPTBot": "https://openai.com/gptbot.json",
    "OAI-SearchBot": "https://openai.com/searchbot.json",
    "ChatGPT-User": "https://openai.com/chatgpt-user.json",
    "ClaudeBot": "https://claude.com/crawling/bots.json",
    "PerplexityBot": "https://www.perplexity.com/perplexitybot.json",
    "CCBot": "https://index.commoncrawl.org/ccbot.json",
}


@cache
def networks(crawler: str) -> list:
    request = Request(CRAWLERS[crawler], headers={"User-Agent": "claimed-crawler"})
    with urlopen(request, timeout=10) as response:
        prefixes = json.load(response)["prefixes"]
    return [ip_network(next(iter(prefix.values()))) for prefix in prefixes]


def is_genuine(user_agent: str, address: str) -> bool | None:
    claimed = [name for name in CRAWLERS if name.lower() in user_agent.lower()]
    if not claimed:
        return None
    parsed = ip_address(address)
    return any(parsed in network for name in claimed for network in networks(name))


if __name__ == "__main__":
    print(is_genuine(*sys.argv[1:3]))
