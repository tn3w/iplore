# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import re

TOOLS = re.compile(
    r"curl|wget|python|aiohttp|httpx|go-http|okhttp|java|libwww|scrapy|node|axios"
    r"|headless|phantom|selenium|^$",
    re.IGNORECASE,
)


def suspicions(headers: dict[str, str]) -> list[str]:
    fields = {name.lower(): value for name, value in headers.items()}
    user_agent = fields.get("user-agent", "")
    is_browser = user_agent.startswith("Mozilla/") and "bot" not in user_agent.lower()
    is_chrome = is_browser and "Chrome/" in user_agent
    checks = {
        "tool": TOOLS.search(user_agent),
        "no language": is_browser and "accept-language" not in fields,
        "no fetch metadata": is_browser and "sec-fetch-mode" not in fields,
        "no client hints": is_chrome and "sec-ch-ua" not in fields,
        "accepts anything": is_browser and fields.get("accept") in (None, "*/*"),
    }
    return [name for name, is_found in checks.items() if is_found]
