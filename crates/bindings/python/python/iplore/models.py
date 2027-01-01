# Copyright the iplore contributors
# SPDX-License-Identifier: MIT

from __future__ import annotations

from typing import TYPE_CHECKING, Any, TypedDict

if TYPE_CHECKING:
    from typing_extensions import NotRequired


class City(TypedDict):
    name: str | None
    geonames_id: int | None
    population: int | None
    district: str | None
    postal: str | None
    metro: str | None
    timezone: str | None


class Region(TypedDict):
    name: str | None
    iso: str | None
    geonames_id: int | None


class Country(TypedDict):
    code: str | None
    name: str | None
    continent: str | None
    currency: str | None
    calling_code: str | None
    languages: str | None
    eu: bool | None


class Place(TypedDict):
    lat: float | None
    lon: float | None
    accuracy: int | None
    confidence: int | None
    country_confidence: int | None
    city: City | None
    region: Region | None
    country: Country | None


class Operator(TypedDict):
    company: str | None
    category: str | None
    website: str | None
    address: str | None
    country: str | None
    abuse_email: str | None
    since: int | None
    tier: int | None
    cone: int | None


class Network(TypedDict):
    asn: int | None
    handle: str | None
    prefix: int | None
    rir: str | None
    country: str | None
    year: int | None
    rpki: str | None
    users: int | None
    mobile_code: str | None
    risk: float | None
    operator: Operator | None


class Abuse(TypedDict):
    risk: float | None
    threat: str | None
    reports: int | None
    last_seen_days: int | None
    anonymizer: str | None
    evidence: str | None
    provider: str | None
    cloud_region: str | None
    user_type: str | None
    flags: list[str] | None


class Answer(TypedDict):
    place: Place | None
    network: Network | None
    abuse: Abuse | None
    special: Special | None
    address_risk: float | None
    network_risk: float | None


class Lookup(Answer):
    ip: str
    ptr: list[str] | None


class Special(TypedDict):
    kind: str
    network: str
    reference: str
    reachable: bool


_From = TypedDict("_From", {"from": "NotRequired[str]"})


class Link(_From):
    kind: str
    id: str
    name: str | None
    country: str | None
    count: int | None
    rank: NotRequired[int]
    cone: NotRequired[int]
    rpki: NotRequired[str]
    purpose: NotRequired[str]
    handle: NotRequired[str]
    region: NotRequired[str]
    distance_km: NotRequired[int]
    date: NotRequired[str]
    to: NotRequired[str]
    country_share_percent: NotRequired[float]
    is_exit: NotRequired[bool]
    bytes_per_second: NotRequired[int]
    address: NotRequired[str]
    network: NotRequired[Link]
    position: NotRequired[list[float]]


class LinkList(TypedDict):
    total: int
    listed: int | None
    items: list[Link]


class ListPage(TypedDict):
    total: int
    unknown: list[str]
    listed: int | None
    page: int
    pages: int
    next: str | None
    items: list[Link]


class Page(TypedDict):
    kind: str
    id: str
    summary: str | None
    facts: dict[str, Any]
    lists: dict[str, LinkList]


class BatchEntry(TypedDict):
    query: str
    kind: str | None
    id: str | None
    error: str | None
    message: str | None
    facts: dict[str, Any] | None


class SharedThing(TypedDict):
    kind: str
    id: str
    name: str | None
    country: str | None
    shared_by: list[SharedBy]
    used_by: int | None
    strength: str


class SharedBy(TypedDict):
    thing: int
    found_in: list[str]


class Shared(TypedDict):
    things: list[Link]
    unknown: list[str]
    total: int
    items: list[SharedThing]


class Hop(TypedDict):
    network: Link
    relation: str | None


NetworkPath = TypedDict(
    "NetworkPath",
    {
        "from": "Link",
        "to": "Link",
        "hops": "list[Hop]",
    },
)


class Group(TypedDict):
    kind: str | None
    id: str
    name: str | None
    addresses: int
    mentions: int | None


class KnownAddress(TypedDict):
    kind: str
    id: str
    mentions: int | None
    risk: float | None
    asn: int | None
    company: str | None
    country: str | None
    anonymizer: str | None
    threat: str | None


class Summary(TypedDict):
    addresses: int
    mentions: int
    left_out: int
    special: int
    anycast: int
    risky: int
    countries: list[Group]
    networks: list[Group]
    user_types: list[Group]
    services: list[Group]
    threats: list[Group]
    providers: list[Group]
    riskiest: list[KnownAddress]
    most_mentioned: list[KnownAddress]


class NetworkContents(TypedDict):
    addresses: int
    special: int
    risky: int
    user_types: list[Group]
    services: list[Group]
    threats: list[Group]
    providers: list[Group]
    riskiest: list[KnownAddress]


class Contact(TypedDict):
    name: str
    url: str | None
    email: str | None
    note: str | None
    roles: list[str] | None
    country: str | None
    is_filled: bool | None
    is_standard_address: bool | None
    is_related: bool | None
    is_important: bool | None
    is_unknown: bool | None


class Report(TypedDict):
    address: str
    host: str
    domain: str | None
    addresses: list[Link]
    providers: list[Contact]
    blocklists: list[Contact]
    authorities: list[Contact]
    detection: Detection | None


class Filter(TypedDict):
    name: str
    is_blocked: bool


class Detection(TypedDict):
    kind: str
    id: str
    blocked: int
    checked: int
    filters: list[Filter]


class Blocklist(TypedDict):
    name: str
    is_listed: bool


class Listings(TypedDict):
    kind: str
    id: str
    listed: int
    checked: int
    blocklists: list[Blocklist]


class SimilarDomain(TypedDict):
    kind: str
    id: str
    change: str
    rank: int | None
    network: Link | None
    has_mail: bool
    is_same_operator: bool


class SimilarDomains(TypedDict):
    kind: str
    id: str
    checked: int
    total: int
    items: list[SimilarDomain]


class Check(TypedDict):
    id: str
    result: str
    found: str | None
    advice: str | None


class DomainCheck(TypedDict):
    kind: str
    id: str
    passed: int
    checked: int
    checks: list[Check]


class EmailDomain(TypedDict):
    id: str | None
    type: str | None
    is_disposable: bool | None
    evidence: str | None
    status: str | None
    service: str | None
    mail_server: str | None
    lists: int | None
    first_seen: str | None
    listed_as: str | None
    name: str | None
    cost: str | None
    query: str | None
    error: str | None
    message: str | None


class EmailCheck(EmailDomain):
    kind: str
    can_receive_mail: bool | None
    exists: bool | None
    mail_servers: list[MailServer]
    spf: MailPolicy | None
    dmarc: MailPolicy | None
    unanswered: list[str]
    summary: str


class MailServer(TypedDict):
    host: str
    operator: Link | None


class MailPolicy(TypedDict):
    result: str
    found: str | None


class DnsRecord(TypedDict):
    type: str
    value: str
    ttl: int


class DnsRecords(TypedDict):
    host: str
    is_signed: bool
    records: list[DnsRecord]


class Registration(TypedDict):
    kind: str
    id: str
    registrar: str | None
    registrar_id: str | None
    registrar_url: str | None
    holder: str | None
    abuse_email: str | None
    abuse_phone: str | None
    registered: str | None
    changed: str | None
    expires: str | None
    age_days: int | None
    expires_in_days: int | None
    is_new: bool | None
    status: list[str] | None
    name_servers: list[str] | None
    is_signed: bool | None


class Origin(TypedDict):
    network: Link
    rpki: str
    visibility: int


class RouteSummary(TypedDict):
    anycast_addresses: int
    risky_addresses: int
    user_types: dict[str, int]
    services: dict[str, int]
    threats: dict[str, int]


class Route(TypedDict):
    prefix: str
    first: str
    addresses: int
    named_addresses: int
    origins: list[Origin]
    summary: RouteSummary | None
    cities: list[Link]
    reverse_domains: list[Link]
    websites: LinkList | None


class Routes(TypedDict):
    total: int
    items: list[Route]


class RegisteredRange(TypedDict):
    range: str
    company: Link | None
    country: str | None
    registry: str | None
    status: str | None
    created: str | None


class RegisteredRanges(TypedDict):
    total: int
    items: list[RegisteredRange]


Transfer = TypedDict(
    "Transfer",
    {
        "date": "str | None",
        "from": "str | None",
        "to": "str | None",
        "from_registry": "str | None",
        "to_registry": "str | None",
        "is_merger": "bool | None",
    },
)


class TransferredRange(TypedDict):
    range: str
    facts: list[Transfer]


class TransferredRanges(TypedDict):
    total: int
    items: list[TransferredRange]


class Cloud(TypedDict):
    provider: str | None
    region: str | None
    services: list[str] | None


class CloudRange(TypedDict):
    range: str
    facts: list[Cloud]


class CloudRanges(TypedDict):
    total: int
    items: list[CloudRange]


class Relay(TypedDict):
    fingerprint: str | None
    nickname: str | None
    platform: str | None
    flags: list[str] | None
    first_seen: str | None
    bytes_per_second: int | None
    is_exit: bool | None
    is_guard: bool | None


class RelayRange(TypedDict):
    range: str
    facts: list[Relay]


class RelayRanges(TypedDict):
    total: int
    items: list[RelayRange]


class Observation(TypedDict):
    role: str | None
    categories: list[str] | None
    first_seen: int | None
    last_seen: int | None
    requests: int | None
    robots_txt: bool | None
    score: int | None
    user_agents: list[str] | None


class ObservedRange(TypedDict):
    range: str
    facts: list[Observation]


class ObservedRanges(TypedDict):
    total: int
    items: list[ObservedRange]


class ServerHost(TypedDict):
    host: str
    name_server_for: int | None
    mail_server_for: int | None


class Server(TypedDict):
    host_count: int | None
    name_server_for: int | None
    mail_server_for: int | None
    hosts: list[ServerHost] | None


class AddressPage(TypedDict):
    kind: str
    id: str
    ip: str
    summary: str | None
    place: Place | None
    network: Network | None
    abuse: Abuse | None
    ptr: list[str] | None
    special: Special | None
    address_risk: float | None
    network_risk: float | None
    categories: list[str]
    routes: list[Route]
    registered: list[RegisteredRange]
    transfers: list[TransferredRange]
    clouds: list[CloudRange]
    relays: list[RelayRange]
    observed: list[ObservedRange]
    server: Server | None
    websites: LinkList | None
    nearby_websites: LinkList | None


class NetworkPage(TypedDict):
    kind: str
    id: str
    summary: str | None
    prefix: str
    last: str
    addresses: int | None
    routes: list[Route]
    more_specific: Routes
    registered: list[RegisteredRange]
    registered_inside: RegisteredRanges
    transfers: list[TransferredRange]
    transfers_inside: TransferredRanges
    clouds: list[CloudRange]
    clouds_inside: CloudRanges
    relays: RelayRanges
    observed: ObservedRanges
    websites: LinkList
    first_address: Lookup
    names: list[list[str]] | None
    contents: NetworkContents | None


class Accuracy(TypedDict):
    tested_ranges: int
    right_country_percent: float | None
    right_city_percent: float | None
    within_50_km_percent: float | None
    with_coordinates_percent: float | None
    within_accuracy_percent: float | None
    median_error_km: float | None
    error_km_of_90_percent: float | None


class Download(TypedDict):
    name: str
    description: str
    url: str
    bytes: int
    modified: int
    sha256: str | None


class Source(TypedDict):
    name: str
    license: str
    license_url: str
    commercial_use: str
    terms: str | None
    published: str | None
    fetched: str | None


class Sources(TypedDict):
    built: str
    accuracy: dict[str, Any] | None
    sources: list[Source]
