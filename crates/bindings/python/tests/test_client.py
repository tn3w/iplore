# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

import io
import json
import os
from email.message import Message
from urllib.error import HTTPError, URLError

import iplore
import pytest
from iplore import client as client_module


def http_error(status, body, retry_after=None):
    headers = Message()
    if retry_after is not None:
        headers["Retry-After"] = retry_after
    return HTTPError("url", status, "Bad Gateway", headers, io.BytesIO(body))


class FakeServer:
    def __init__(self):
        self.requests = []
        self.replies = [{}]

    def __call__(self, request, timeout):
        self.requests.append(request)
        reply = self.replies.pop(0) if len(self.replies) > 1 else self.replies[0]
        if isinstance(reply, Exception):
            raise reply
        if isinstance(reply, io.BytesIO):
            return reply
        return io.BytesIO(json.dumps(reply).encode())


@pytest.fixture
def server(monkeypatch):
    fake = FakeServer()
    monkeypatch.setattr(client_module, "urlopen", fake)
    return fake


@pytest.fixture
def delays(monkeypatch):
    recorded = []
    monkeypatch.setattr(client_module, "sleep", recorded.append)
    return recorded


@pytest.mark.parametrize(
    ("call", "path"),
    [
        (lambda: iplore.lookup("2606:4700::1"), "/lookup/2606%3A4700%3A%3A1"),
        (iplore.my_lookup, "/lookup"),
        (
            lambda: iplore.companies(category="banking", country="DE"),
            "/api/companies?category=banking&country=DE",
        ),
        (lambda: iplore.check_email("someone@a.com"), "/api/email/a.com"),
        (lambda: iplore.page("company", "a/b c"), "/api/company/a%2Fb%20c"),
        (
            lambda: iplore.entries("asn", "1", "peers", 1, 1000),
            "/api/asn/1/peers?page=1&limit=1000",
        ),
        (lambda: iplore.path("AS3320", "x.org"), "/api/path?q=AS3320%2Cx.org"),
        (
            lambda: iplore.websites(category="ipv6", page=2, limit=9, exclude="no_mail"),
            "/api/websites?category=ipv6&page=2&limit=9&not=no_mail",
        ),
    ],
)
def test_calls_build_the_documented_url(server, call, path):
    call()
    assert server.requests[0].full_url == "https://ip.tn3w.dev" + path
    assert server.requests[0].get_method() == "GET"


def test_empty_values_are_sent_as_a_blank(server):
    iplore.lookup("")
    iplore.check("")
    urls = [request.full_url for request in server.requests]
    assert urls == [
        "https://ip.tn3w.dev/lookup/%20",
        "https://ip.tn3w.dev/api/domain/%20/check",
    ]


def test_a_program_can_name_itself(server):
    iplore.Client(user_agent="shop/1.0").lookup("1.1.1.1")
    iplore.lookup("1.1.1.1")
    agents = [request.get_header("User-agent") for request in server.requests]
    assert agents[0] == "shop/1.0"
    assert agents[1].startswith("iplore-python/")


def test_batch_sends_a_list_so_that_every_thing_has_one_answer(server):
    server.replies = [{"items": []}]
    iplore.batch(["1.1.1.1,8.8.8.8", "AS3320"])
    assert server.requests[0].get_method() == "POST"
    assert json.loads(server.requests[0].data) == ["1.1.1.1,8.8.8.8", "AS3320"]


def test_only_the_domains_of_emails_are_sent(server):
    server.replies = [{"items": []}]
    iplore.check_emails(["someone@a.com", "", "b.org"])
    assert server.requests[0].full_url == "https://ip.tn3w.dev/api/email"
    assert json.loads(server.requests[0].data) == ["a.com", "", "b.org"]


def test_large_batches_are_split(server):
    server.replies = [{"items": [{"kind": "ip"}]}]
    assert len(iplore.batch(f"1.1.{i // 250}.{i % 250}" for i in range(2500))) == 3
    assert [len(json.loads(it.data)) for it in server.requests] == [1000, 1000, 500]


def test_search_gives_the_entries_of_the_answer(server):
    server.replies = [{"total": 1, "items": [{"id": "1"}]}]
    assert iplore.search("one") == [{"id": "1"}]


def test_items_go_through_all_pages(server):
    first = {"next": "/api/websites?page=1", "items": [{"id": "a"}]}
    server.replies = [first, {"next": None, "items": [{"id": "b"}]}]
    names = [item["id"] for item in iplore.items(iplore.websites(category="ipv6"))]
    assert names == ["a", "b"]
    assert server.requests[1].full_url == "https://ip.tn3w.dev/api/websites?page=1"


def test_entry_ids_follow_the_pages(server):
    server.replies = [file(b"a.com\nb.com\n"), file(b"c.com\n")]
    server.replies[0].headers["Link"] = '</second?page=1>; rel="next"'
    ids = iplore.entry_ids("network", "1.1.1.0/24", "websites")
    assert ids == ["a.com", "b.com", "c.com"]
    assert [request.full_url for request in server.requests] == [
        "https://ip.tn3w.dev/api/network/1.1.1.0/24/websites?format=txt",
        "https://ip.tn3w.dev/second?page=1",
    ]


def file(content, length=None):
    response = io.BytesIO(content)
    response.headers = Message()
    response.headers["Content-Length"] = str(length or len(content))
    response.headers["Last-Modified"] = "Tue, 14 Nov 2023 22:13:20 GMT"
    return response


def test_files_are_downloaded_only_when_they_are_new(server, tmp_path):
    server.replies = [file(b"1.2.3.4"), http_error(304, b"")]
    target = tmp_path / "tor.netset"

    assert iplore.download("tor.netset", target)
    assert not iplore.download("tor.netset", target)

    assert target.read_bytes() == b"1.2.3.4"
    assert [path.name for path in tmp_path.iterdir()] == ["tor.netset"]
    first, second = server.requests
    assert first.full_url == "https://ip.tn3w.dev/downloads/tor.netset"
    assert second.get_header("If-modified-since") == "Tue, 14 Nov 2023 22:13:20 GMT"


def test_files_come_from_github_if_the_server_fails(server, tmp_path):
    client = iplore.Client(retries=0)
    server.replies = [http_error(521, b""), file(b"1.2.3.4")]
    assert client.download("tor.netset", tmp_path / "tor.netset")
    assert server.requests[1].full_url == (
        "https://github.com/tn3w/iplore/releases/latest/download/tor.netset"
    )


def test_files_cut_short_are_not_kept(server, tmp_path):
    client = iplore.Client(retries=0)
    server.replies = [file(b"1.2", 7), http_error(404, b"")]
    with pytest.raises(iplore.NetworkError, match="ended early"):
        client.download("tor.netset", tmp_path / "tor.netset")
    assert not list(tmp_path.iterdir())


def test_temporary_failures_are_retried(server, delays):
    server.replies = [http_error(503, b"", "7"), URLError("down"), {"ptr": ["one"]}]
    assert iplore.lookup("1.1.1.1") == {"ptr": ["one"]}
    assert delays == [7, 2]


@pytest.mark.parametrize(
    ("status", "error"),
    [
        (400, iplore.InvalidParameterError),
        (404, iplore.NotFoundError),
        (429, iplore.RateLimitError),
        (500, iplore.ApiError),
    ],
)
def test_errors_tell_the_code(server, delays, status, error):
    body = b'{"error": "unknown", "message": "nothing known about this"}'
    server.replies = [http_error(status, body) for _ in range(3)]
    with pytest.raises(error, match="unknown: nothing known") as caught:
        iplore.domain("example.invalid")
    assert (caught.value.status, caught.value.code) == (status, "unknown")


def test_every_call_of_the_client_is_exported():
    calls = {name for name in vars(iplore.Client) if not name.startswith("_")}
    assert calls <= set(iplore.__all__)


@pytest.mark.skipif("IPLORE_LIVE" not in os.environ, reason="IPLORE_LIVE is not set")
def test_live_answers_have_the_documented_keys():
    client = iplore.Client(os.environ["IPLORE_LIVE"])
    answers = {
        "Lookup": client.lookup("185.220.101.1"),
        "Shared": client.shared(["github.com", "npmjs.com"]),
        "NetworkPath": client.path("AS3320", "github.com"),
        "Summary": client.summary("1.1.1.1 GET /\n8.8.8.8 GET /"),
        "Report": client.report("https://example.pages.dev/login"),
        "Sources": client.sources(),
        "AddressPage": client.address("185.220.101.1"),
        "Listings": client.listings("1.1.1.1"),
        "NetworkPage": client.network("140.82.121.0", 24),
        "Registration": client.registration("github.com"),
        "Detection": client.detection("github.com"),
        "SimilarDomains": client.similar("paypal.com"),
        "DomainCheck": client.check("github.com"),
        "DnsRecords": client.dns("github.com"),
    }
    for name, answer in answers.items():
        model = getattr(iplore.models, name)
        assert {*answer, "unknown"} == {*model.__annotations__, "unknown"}, name

    email = client.check_email("someone@yopmail.com")
    assert {*email} <= {*iplore.models.EmailCheck.__annotations__}
    assert email["is_disposable"]
    emails = client.check_emails(["yopmail.com", "", "gmail.com"])
    assert [found.get("type") for found in emails] == ["disposable", None, "mailbox"]

    with pytest.raises(ValueError, match="invalid_address"):
        client.lookup("")
    with pytest.raises(ValueError, match="invalid_domain"):
        client.domain("")
    assert client.country("8.8.8.8") == "US"
    assert client.ptr("8.8.8.8") == ["dns.google"]
    assert client.my_lookup()["ip"] == client.my_address()
    assert client.networks(category="hosting", country="DE")["items"]
    assert client.companies(category="banking")["items"]
    assert client.search("cloudflare")
    assert len(client.batch(["1.1.1.1", "AS3320"])) == 2
    assert len(client.websites(category="ipv6", ending="de")["items"]) == 50
    assert client.overview()["lists"]
    assert client.domain("github.com")["lists"]
    assert client.entry_ids("domain", "github.com", "addresses")
    assert client.entries("asn", "3320", "prefixes", 1)["page"] == 1
