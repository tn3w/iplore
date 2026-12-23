from __future__ import annotations

import json
from collections.abc import Iterable
from http.client import HTTPException
from importlib.metadata import version
from time import sleep
from typing import TYPE_CHECKING, Any, TypedDict
from urllib.error import HTTPError
from urllib.parse import quote, urlencode
from urllib.request import Request, urlopen

from iplore.models import (
    AddressPage,
    BatchEntry,
    Detection,
    DnsRecords,
    DomainCheck,
    Link,
    Listings,
    ListPage,
    Lookup,
    Match,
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
HEADERS = {
    "User-Agent": f"iplore-python/{version('iplore')}",
    "Content-Type": "text/plain",
}
MAX_RETRY_DELAY = 30


class NetworkFilters(TypedDict, total=False):
    category: str
    country: str
    page: int


class WebsiteFilters(TypedDict, total=False):
    category: str
    service: str
    dns: str
    mail: str
    sender: str
    issuer: str
    ending: str
    page: int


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
    502: UnavailableError,
    503: UnavailableError,
    504: UnavailableError,
}
TEMPORARY_ERRORS = (RateLimitError, UnavailableError, NetworkError)


def _seconds(value: str) -> float | None:
    try:
        return max(0, float(value))
    except ValueError:
        return None


def _http_error(error: HTTPError) -> ApiError:
    retry_after = _seconds(error.headers.get("Retry-After", ""))
    kind = ERRORS.get(error.code, ApiError)
    try:
        details = json.loads(error.read())
        return kind(error.code, details["error"], details["message"], retry_after)
    except (OSError, HTTPException, ValueError, LookupError, TypeError):
        return kind(error.code, "http_error", str(error.reason), retry_after)


def _send(request: Request, timeout: float) -> str:
    try:
        with urlopen(request, timeout=timeout) as response:
            return response.read().decode()
    except HTTPError as error:
        raise _http_error(error) from error
    except (OSError, HTTPException) as error:
        raise NetworkError(0, "network_error", str(error) or repr(error)) from error


class Client:
    def __init__(
        self, base_url: str = BASE_URL, *, timeout: float = 10, retries: int = 2
    ):
        self.base_url = base_url.rstrip("/")
        self.timeout = timeout
        self.retries = retries

    def _text(self, *path: str, text: str | None = None, **query: Any) -> str:
        url = "/".join([self.base_url, *(quote(part, safe="") for part in path)])
        if query:
            url += f"?{urlencode(query)}"
        body = None if text is None else text.encode()
        request = Request(url, body, HEADERS)

        for attempt in range(self.retries):
            try:
                return _send(request, self.timeout)
            except TEMPORARY_ERRORS as error:
                delay = 2**attempt if error.retry_after is None else error.retry_after
                sleep(min(delay, MAX_RETRY_DELAY))

        return _send(request, self.timeout)

    def _json(self, *path: str, text: str | None = None, **query: Any) -> Any:
        body = self._text(*path, text=text, **query)
        try:
            return json.loads(body)
        except ValueError as error:
            raise ApiError(200, "invalid_response", str(error)) from error

    def lookup(self, address: str) -> Lookup:
        return self._json("lookup", address)

    def country(self, address: str) -> str:
        return self._text("country", address).strip()

    def ptr(self, address: str) -> list[str]:
        return self._text("ptr", address).split()

    def my_address(self) -> str:
        return self._text("ip").strip()

    def resolve(self, thing: str) -> Match:
        return self._json("api", "resolve", q=thing)

    def search(self, name: str) -> list[Link]:
        return self._json("api", "search", q=name)

    def batch(self, things: Iterable[str]) -> list[BatchEntry]:
        return self._json("api", "batch", text="\n".join(things))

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

    def address(self, address: str) -> AddressPage:
        return self._json("api", "ip", address)

    def listings(self, address: str) -> Listings:
        return self._json("api", "ip", address, "detection")

    def network(self, address: str, length: int) -> NetworkPage:
        return self._json("api", "network", address, str(length))

    def domain(self, name: str) -> Page:
        return self.page("domain", name)

    def domain_addresses(self, name: str) -> list[str]:
        return self._text("api", "domain", name, "addresses.txt").split()

    def registration(self, name: str) -> Registration:
        return self._json("api", "domain", name, "registration")

    def detection(self, name: str) -> Detection:
        return self._json("api", "domain", name, "detection")

    def similar(self, name: str) -> SimilarDomains:
        return self._json("api", "domain", name, "similar")

    def check(self, name: str) -> DomainCheck:
        return self._json("api", "domain", name, "check")

    def dns(self, host: str) -> DnsRecords:
        return self._json("api", "dns", host)

    def page(self, kind: str, entry_id: str) -> Page:
        return self._json("api", kind, entry_id)

    def entries(self, kind: str, entry_id: str, name: str, page: int = 0) -> ListPage:
        return self._json("api", kind, entry_id, name, page=page)


def _without(categories: str) -> dict[str, str]:
    return {"not": categories} if categories else {}
