# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

from __future__ import annotations

import json
import os
import re
from collections.abc import Callable, Iterable, Iterator
from contextlib import suppress
from email.utils import formatdate, parsedate_to_datetime
from functools import partial
from http.client import HTTPException, HTTPResponse
from importlib.metadata import version
from ipaddress import IPv4Address, IPv6Address
from itertools import chain, islice
from pathlib import Path
from shutil import copyfileobj
from time import sleep
from typing import TYPE_CHECKING, Any, TypedDict, TypeVar
from urllib.error import HTTPError
from urllib.parse import quote, urlencode
from urllib.request import Request, urlopen

from iplore.models import (
    AddressPage,
    BatchEntry,
    Detection,
    DnsRecords,
    DomainCheck,
    Download,
    EmailCheck,
    EmailDomain,
    Link,
    Listings,
    ListPage,
    Lookup,
    NetworkPage,
    NetworkPath,
    Page,
    Registration,
    Report,
    Shared,
    SimilarDomains,
    Sources,
    Summary,
)

if TYPE_CHECKING:
    from typing_extensions import Unpack

BASE_URL = "https://ip.tn3w.dev"
MIRROR_URL = "https://github.com/tn3w/iplore/releases/latest/download"
USER_AGENT = f"iplore-python/{version('iplore')}"
NOT_MODIFIED = 304
MAX_RETRY_DELAY = 30
MOST_AT_ONCE = 1000
Result = TypeVar("Result")


class NetworkFilters(TypedDict, total=False):
    category: str
    country: str
    page: int
    limit: int


CompanyFilters = NetworkFilters


class WebsiteFilters(TypedDict, total=False):
    category: str
    service: str
    dns: str
    mail: str
    sender: str
    issuer: str
    network: str
    ending: str
    page: int
    limit: int


class ApiError(Exception):
    def __init__(
        self, status: int, code: str, message: str, retry_after: float | None = None
    ):
        super().__init__(status, code, message, retry_after)
        self.status = status
        self.code = code
        self.message = message
        self.retry_after = retry_after

    def __str__(self) -> str:
        return f"{self.code}: {self.message}"


class NotFoundError(ApiError):
    pass


class InvalidParameterError(ApiError, ValueError):
    pass


class RateLimitError(ApiError):
    pass


class UnavailableError(ApiError):
    pass


class NetworkError(ApiError):
    pass


ERRORS = {
    400: InvalidParameterError,
    404: NotFoundError,
    429: RateLimitError,
}
FIRST_OUTAGE_STATUS = 502
TEMPORARY_ERRORS = (RateLimitError, UnavailableError, NetworkError)


def _seconds(value: str) -> float | None:
    try:
        return max(0, float(value))
    except ValueError:
        return None


def _http_error(error: HTTPError) -> ApiError:
    retry_after = _seconds(error.headers.get("Retry-After", ""))
    is_outage = error.code >= FIRST_OUTAGE_STATUS
    kind = UnavailableError if is_outage else ERRORS.get(error.code, ApiError)
    try:
        details = json.loads(error.read())
        return kind(error.code, details["error"], details["message"], retry_after)
    except (OSError, HTTPException, ValueError, LookupError, TypeError):
        return kind(error.code, "http_error", str(error.reason), retry_after)


def _send(
    request: Request, timeout: float, read: Callable[[HTTPResponse], Result]
) -> Result:
    try:
        with urlopen(request, timeout=timeout) as response:
            return read(response)
    except HTTPError as error:
        raise _http_error(error) from error
    except (OSError, HTTPException) as error:
        raise NetworkError(0, "network_error", str(error) or repr(error)) from error


class Client:
    def __init__(
        self,
        base_url: str = BASE_URL,
        *,
        mirror_url: str = MIRROR_URL,
        timeout: float = 10,
        retries: int = 2,
        user_agent: str = USER_AGENT,
    ):
        """Name your program and a contact in `user_agent`, such as
        my-app/1.0 (+https://example.com/contact)."""
        self.base_url = base_url.rstrip("/")
        self.mirror_url = mirror_url.rstrip("/")
        self.timeout = timeout
        self.retries = retries
        self.headers = {"User-Agent": user_agent, "Content-Type": "text/plain"}

    def _request(self, *path: object, text: str | None = None, **query: Any) -> Request:
        url = "/".join(
            [self.base_url, *(quote(str(part) or " ", safe="") for part in path)]
        )
        if query:
            url += f"?{urlencode(query)}"
        body = None if text is None else text.encode()
        return Request(url, body, self.headers)

    def _text(self, *path: str, text: str | None = None, **query: Any) -> str:
        request = self._request(*path, text=text, **query)
        return self._retried(request, lambda response: response.read().decode())

    def _retried(
        self, request: Request, read: Callable[[HTTPResponse], Result]
    ) -> Result:
        for attempt in range(self.retries):
            try:
                return _send(request, self.timeout, read)
            except TEMPORARY_ERRORS as error:
                delay = 2**attempt if error.retry_after is None else error.retry_after
                sleep(min(delay, MAX_RETRY_DELAY))

        return _send(request, self.timeout, read)

    def _json(self, *path: str, text: str | None = None, **query: Any) -> Any:
        body = self._text(*path, text=text, **query)
        try:
            return json.loads(body)
        except ValueError as error:
            raise ApiError(200, "invalid_response", str(error)) from error

    def lookup(self, address: str | IPv4Address | IPv6Address) -> Lookup:
        return self._json("lookup", address)

    def my_lookup(self) -> Lookup:
        """What lookup tells about the address this client connects from."""
        return self._json("lookup")

    def country(self, address: str) -> str:
        return self._text("country", address).strip()

    def ptr(self, address: str) -> list[str]:
        return self._text("ptr", address).split()

    def my_address(self) -> str:
        return self._text("ip").strip()

    def search(self, name: str) -> list[Link]:
        return self._json("api", "search", q=name)["items"]

    def batch(self, things: Iterable[str]) -> list[BatchEntry]:
        """Main facts of any number of things, in the same order, sent 1,000 at a time."""
        waiting = iter(things)
        parts = iter(lambda: list(islice(waiting, MOST_AT_ONCE)), [])
        answers = (
            self._json("api", "batch", text=json.dumps(part))["items"] for part in parts
        )
        return list(chain.from_iterable(answers))

    def shared(self, things: Iterable[str]) -> Shared:
        return self._json("api", "shared", q=",".join(things))

    def websites(
        self, *, exclude: str = "", **filters: Unpack[WebsiteFilters]
    ) -> ListPage:
        return self._json("api", "websites", **filters, **_without(exclude))

    def networks(
        self, *, exclude: str = "", **filters: Unpack[NetworkFilters]
    ) -> ListPage:
        return self._json("api", "networks", **filters, **_without(exclude))

    def companies(
        self, *, exclude: str = "", **filters: Unpack[CompanyFilters]
    ) -> ListPage:
        return self._json("api", "companies", **filters, **_without(exclude))

    def path(self, start: str, end: str) -> NetworkPath:
        return self._json("api", "path", q=f"{start},{end}")

    def summary(self, text: str) -> Summary:
        return self._json("api", "summary", text=text)

    def report(self, website: str) -> Report:
        return self._json("api", "report", q=website)

    def overview(self) -> Page:
        return self._json("api", "overview")

    def sources(self) -> Sources:
        return self._json("api", "sources")

    def downloads(self) -> list[Download]:
        return self._json("api", "downloads")["items"]

    def download(self, name: str, path: str | os.PathLike[str] | None = None) -> bool:
        """Fetches a file if it is missing or older, and tells whether it did.

        If the server fails, the file comes from the releases on GitHub."""
        target = Path(path or name)
        try:
            return self._fetch(f"{self.base_url}/downloads", name, target)
        except ApiError:
            with suppress(ApiError):
                return self._fetch(self.mirror_url, name, target)
            raise

    def _fetch(self, source: str, name: str, target: Path) -> bool:
        headers = dict(self.headers)
        if target.exists():
            modified = target.stat().st_mtime
            headers["If-Modified-Since"] = formatdate(modified, usegmt=True)
        request = Request(f"{source}/{quote(name, safe='')}", headers=headers)
        part = target.with_name(f"{target.name}.part")
        try:
            self._retried(request, partial(_save, part))
            part.replace(target)
        except ApiError as error:
            if error.status == NOT_MODIFIED:
                return False
            raise
        finally:
            part.unlink(missing_ok=True)
        return True

    def address(self, address: str) -> AddressPage:
        return self._json("api", "ip", address)

    def listings(self, address: str) -> Listings:
        return self._json("api", "ip", address, "detection")

    def network(self, address: str, length: int) -> NetworkPage:
        return self._json("api", "network", address, str(length))

    def domain(self, name: str) -> Page:
        return self.page("domain", name)

    def registration(self, name: str) -> Registration:
        return self._json("api", "domain", name, "registration")

    def detection(self, name: str) -> Detection:
        return self._json("api", "domain", name, "detection")

    def similar(self, name: str) -> SimilarDomains:
        return self._json("api", "domain", name, "similar")

    def check(self, name: str) -> DomainCheck:
        return self._json("api", "domain", name, "check")

    def check_email(self, address: str) -> EmailCheck:
        """Whether an email domain is disposable. Only the part after the @ is sent."""
        return self._json("api", "email", _domain_of(address))

    def check_emails(self, addresses: Iterable[str]) -> list[EmailDomain]:
        """The same for any number, in the same order, without asking DNS."""
        waiting = map(_domain_of, addresses)
        parts = iter(lambda: list(islice(waiting, MOST_AT_ONCE)), [])
        answers = (
            self._json("api", "email", text=json.dumps(part))["items"] for part in parts
        )
        return list(chain.from_iterable(answers))

    def dns(self, host: str) -> DnsRecords:
        return self._json("api", "dns", host)

    def page(self, kind: str, entry_id: str) -> Page:
        return self._json("api", kind, entry_id)

    def entries(
        self, kind: str, entry_id: str, name: str, page: int = 0, limit: int = 50
    ) -> ListPage:
        """Up to 1,000 entries of a list of a page. The first page is 0."""
        return self._json("api", kind, entry_id, name, page=page, limit=limit)

    def entry_ids(self, kind: str, entry_id: str, name: str) -> list[str]:
        """Ids of all entries of a list, such as the prefixes of an asn, the addresses
        of a domain or the websites of a network like 1.1.1.0/24."""
        parts = entry_id.split("/") if kind == "network" else [entry_id]
        request = self._request("api", kind, *parts, name, format="txt")
        ids, following = self._retried(request, _id_page)
        while following:
            request = Request(self.base_url + following, headers=self.headers)
            more, following = self._retried(request, _id_page)
            ids += more
        return ids

    def items(self, page: ListPage) -> Iterator[Link]:
        """Every entry of a list, asking for its next pages when they are needed."""
        yield from page["items"]
        while page["next"]:
            page = self._page_at(page["next"])
            yield from page["items"]

    def _page_at(self, address: str) -> ListPage:
        request = Request(self.base_url + address, headers=self.headers)
        return self._retried(request, json.load)


def _id_page(response: HTTPResponse) -> tuple[list[str], str | None]:
    following = re.fullmatch('<(.+)>; rel="next"', response.headers.get("Link", ""))
    return response.read().decode().split(), following and following[1]


def _save(target: Path, response: HTTPResponse) -> None:
    with target.open("wb") as file:
        copyfileobj(response, file)

    size = target.stat().st_size
    if size != int(response.headers.get("Content-Length", size)):
        raise OSError("the file ended early")
    if modified := response.headers.get("Last-Modified"):
        timestamp = parsedate_to_datetime(modified).timestamp()
        os.utime(target, (timestamp, timestamp))


def _domain_of(address: str) -> str:
    return address.rpartition("@")[2]


def _without(categories: str) -> dict[str, str]:
    return {"not": categories} if categories else {}
