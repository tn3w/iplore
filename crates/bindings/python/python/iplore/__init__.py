# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

from iplore._iplore import Database, DatabaseError, __version__, open
from iplore.client import (
    ApiError,
    Client,
    InvalidParameterError,
    NetworkError,
    NotFoundError,
    RateLimitError,
    UnavailableError,
)

__all__ = [
    "ApiError",
    "Client",
    "Database",
    "DatabaseError",
    "InvalidParameterError",
    "NetworkError",
    "NotFoundError",
    "RateLimitError",
    "UnavailableError",
    "__version__",
    "address",
    "batch",
    "check",
    "check_email",
    "check_emails",
    "companies",
    "country",
    "detection",
    "dns",
    "domain",
    "download",
    "downloads",
    "entries",
    "entry_ids",
    "items",
    "listings",
    "lookup",
    "my_address",
    "my_lookup",
    "network",
    "networks",
    "open",
    "overview",
    "page",
    "path",
    "ptr",
    "registration",
    "report",
    "search",
    "shared",
    "similar",
    "sources",
    "summary",
    "websites",
]

default_client = Client()
address = default_client.address
batch = default_client.batch
check = default_client.check
check_email = default_client.check_email
check_emails = default_client.check_emails
companies = default_client.companies
country = default_client.country
detection = default_client.detection
dns = default_client.dns
domain = default_client.domain
download = default_client.download
downloads = default_client.downloads
entries = default_client.entries
entry_ids = default_client.entry_ids
items = default_client.items
listings = default_client.listings
lookup = default_client.lookup
my_address = default_client.my_address
my_lookup = default_client.my_lookup
network = default_client.network
networks = default_client.networks
overview = default_client.overview
page = default_client.page
path = default_client.path
ptr = default_client.ptr
registration = default_client.registration
report = default_client.report
search = default_client.search
shared = default_client.shared
similar = default_client.similar
sources = default_client.sources
summary = default_client.summary
websites = default_client.websites
