// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

import type { Abuse, Answer, Network, Place } from "./index.js";

export interface Lookup extends Answer {
  ip: string;
  /** Null if the names are not known yet, ask again a few minutes later. */
  ptr: string[] | null;
}

export interface Special {
  kind: string;
  network: string;
  reference: string;
  /** Whether the internet can reach it. */
  reachable: boolean;
}

/** Which facts a link has besides the first five depends on its list. */
export interface Link {
  kind: string;
  id: string;
  name: string | null;
  country: string | null;
  count: number | null;
  rank?: number | null;
  cone?: number | null;
  rpki?: string | null;
  purpose?: string | null;
  handle?: string | null;
  region?: string | null;
  distance_km?: number | null;
  date?: string | null;
  from?: string | null;
  to?: string | null;
  country_share_percent?: number | null;
  is_exit?: boolean | null;
  bytes_per_second?: number | null;
  address?: string | null;
  network?: Link | null;
  position?: number[] | null;
}

export interface LinkList {
  total: number;
  listed: number | null;
  items: Link[];
}

export interface ListPage {
  total: number;
  /** Domains and AS numbers that no website uses. */
  unknown: string[];
  listed: number | null;
  page: number;
  pages: number;
  next: string | null;
  items: Link[];
}

export interface Page {
  kind: string;
  id: string;
  summary: string | null;
  facts: Record<string, unknown>;
  /** Only lists that have entries. */
  lists: Record<string, LinkList>;
}

export interface BatchEntry {
  query: string;
  kind: string | null;
  id: string | null;
  error: string | null;
  /** What `error` means, in words. */
  message: string | null;
  facts: Record<string, unknown> | null;
}

export interface SharedThing {
  kind: string;
  id: string;
  name: string | null;
  country: string | null;
  shared_by: SharedBy[];
  used_by: number | null;
  strength: string;
}

export interface SharedBy {
  thing: number;
  found_in: string[];
}

export interface Shared {
  things: Link[];
  /** What nothing is known about. */
  unknown: string[];
  total: number;
  items: SharedThing[];
}

export interface Hop {
  network: Link;
  relation: string | null;
}

export interface NetworkPath {
  from: Link;
  to: Link;
  hops: Hop[];
}

export interface Group {
  kind: string | null;
  id: string;
  name: string | null;
  addresses: number;
  mentions: number | null;
}

export interface KnownAddress {
  kind: string;
  id: string;
  mentions: number | null;
  risk: number | null;
  asn: number | null;
  company: string | null;
  country: string | null;
  anonymizer: string | null;
  threat: string | null;
}

export interface Summary {
  addresses: number;
  mentions: number;
  left_out: number;
  special: number;
  anycast: number;
  risky: number;
  countries: Group[];
  networks: Group[];
  user_types: Group[];
  services: Group[];
  threats: Group[];
  providers: Group[];
  riskiest: KnownAddress[];
  most_mentioned: KnownAddress[];
}

export interface NetworkContents {
  addresses: number;
  special: number;
  risky: number;
  user_types: Group[];
  services: Group[];
  threats: Group[];
  providers: Group[];
  riskiest: KnownAddress[];
}

export interface Contact {
  name: string;
  url: string | null;
  email: string | null;
  note: string | null;
  roles: string[] | null;
  country: string | null;
  is_filled: boolean | null;
  is_standard_address: boolean | null;
  is_related: boolean | null;
  is_important: boolean | null;
  is_unknown: boolean | null;
}

export interface Report {
  address: string;
  host: string;
  domain: string | null;
  addresses: Link[];
  providers: Contact[];
  blocklists: Contact[];
  authorities: Contact[];
  detection: Detection | null;
}

export interface Filter {
  name: string;
  is_blocked: boolean;
}

export interface Detection {
  kind: string;
  id: string;
  blocked: number;
  checked: number;
  filters: Filter[];
}

export interface Blocklist {
  name: string;
  is_listed: boolean;
}

export interface Listings {
  kind: string;
  id: string;
  listed: number;
  checked: number;
  blocklists: Blocklist[];
}

export interface SimilarDomain {
  kind: string;
  id: string;
  change: string;
  rank: number | null;
  network: Link | null;
  has_mail: boolean;
  is_same_operator: boolean;
}

export interface SimilarDomains {
  kind: string;
  id: string;
  checked: number;
  total: number;
  items: SimilarDomain[];
}

export interface Check {
  id: string;
  result: string;
  found: string | null;
  advice: string | null;
}

export interface DomainCheck {
  kind: string;
  id: string;
  passed: number;
  checked: number;
  checks: Check[];
}

export interface EmailDomain {
  id: string | null;
  type: "disposable" | "forwarding" | "mailbox" | "isp" | "hosting" | "other" | null;
  is_disposable: boolean | null;
  /** From sure to unsure, only of disposable domains. */
  evidence: "mail_server" | "careful_list" | "checked_list" | "collected_list" | null;
  status: "active" | "other_mail_server" | "no_mail_server" | "gone" | "unknown" | null;
  service: string | null;
  mail_server: string | null;
  lists: number | null;
  first_seen: string | null;
  listed_as: string | null;
  name: string | null;
  cost: "free" | "freemium" | "paid" | null;
  /** What was asked, only if it holds no domain. */
  query: string | null;
  error: string | null;
  message: string | null;
}

export interface EmailCheck extends EmailDomain {
  kind: string;
  id: string;
  is_disposable: boolean;
  can_receive_mail: boolean | null;
  /** Null if DNS did not answer. */
  exists: boolean | null;
  mail_servers: MailServer[];
  spf: MailPolicy | null;
  dmarc: MailPolicy | null;
  unanswered: string[];
  summary: string;
}

export interface MailServer {
  host: string;
  operator: Link | null;
}

export interface MailPolicy {
  result: "passed" | "warning" | "failed";
  found: string | null;
}

export interface DnsRecord {
  type: string;
  value: string;
  ttl: number;
}

export interface DnsRecords {
  host: string;
  is_signed: boolean;
  records: DnsRecord[];
}

export interface Registration {
  kind: string;
  id: string;
  registrar: string | null;
  registrar_id: string | null;
  registrar_url: string | null;
  holder: string | null;
  abuse_email: string | null;
  abuse_phone: string | null;
  registered: string | null;
  changed: string | null;
  expires: string | null;
  age_days: number | null;
  expires_in_days: number | null;
  is_new: boolean | null;
  status: string[] | null;
  name_servers: string[] | null;
  is_signed: boolean | null;
}

export interface Origin {
  network: Link;
  rpki: string;
  visibility: number;
}

export interface RouteSummary {
  anycast_addresses: number;
  risky_addresses: number;
  user_types: Record<string, number>;
  services: Record<string, number>;
  threats: Record<string, number>;
}

export interface Route {
  prefix: string;
  first: string;
  addresses: number;
  named_addresses: number;
  origins: Origin[];
  summary: RouteSummary | null;
  cities: Link[];
  reverse_domains: Link[];
  websites: LinkList | null;
}

export interface Routes {
  total: number;
  items: Route[];
}

export interface RegisteredRange {
  range: string;
  company: Link | null;
  country: string | null;
  registry: string | null;
  status: string | null;
  created: string | null;
}

export interface RegisteredRanges {
  total: number;
  items: RegisteredRange[];
}

export interface Transfer {
  date: string | null;
  from: string | null;
  to: string | null;
  from_registry: string | null;
  to_registry: string | null;
  is_merger: boolean | null;
}

export interface TransferredRange {
  range: string;
  facts: Transfer[];
}

export interface TransferredRanges {
  total: number;
  items: TransferredRange[];
}

export interface Cloud {
  provider: string | null;
  region: string | null;
  services: string[] | null;
}

export interface CloudRange {
  range: string;
  facts: Cloud[];
}

export interface CloudRanges {
  total: number;
  items: CloudRange[];
}

export interface Relay {
  fingerprint: string | null;
  nickname: string | null;
  platform: string | null;
  flags: string[] | null;
  first_seen: string | null;
  bytes_per_second: number | null;
  is_exit: boolean | null;
  is_guard: boolean | null;
}

export interface RelayRange {
  range: string;
  facts: Relay[];
}

export interface RelayRanges {
  total: number;
  items: RelayRange[];
}

export interface Observation {
  role: string | null;
  categories: string[] | null;
  first_seen: number | null;
  last_seen: number | null;
  requests: number | null;
  robots_txt: boolean | null;
  score: number | null;
  user_agents: string[] | null;
}

export interface ObservedRange {
  range: string;
  facts: Observation[];
}

export interface ObservedRanges {
  total: number;
  items: ObservedRange[];
}

export interface ServerHost {
  host: string;
  name_server_for: number | null;
  mail_server_for: number | null;
}

export interface Server {
  host_count: number | null;
  name_server_for: number | null;
  mail_server_for: number | null;
  hosts: ServerHost[] | null;
}

export interface AddressPage {
  kind: "ip";
  id: string;
  ip: string;
  summary: string | null;
  place: Place | null;
  network: Network | null;
  abuse: Abuse | null;
  /** Null if the names are not known yet, ask again a few minutes later. */
  ptr: string[] | null;
  special: Special | null;
  address_risk: number | null;
  network_risk: number | null;
  categories: string[];
  routes: Route[];
  registered: RegisteredRange[];
  transfers: TransferredRange[];
  clouds: CloudRange[];
  relays: RelayRange[];
  observed: ObservedRange[];
  server: Server | null;
  websites: LinkList | null;
  nearby_websites: LinkList | null;
}

export interface NetworkPage {
  kind: "network";
  id: string;
  summary: string | null;
  prefix: string;
  last: string;
  addresses: number | null;
  routes: Route[];
  more_specific: Routes;
  registered: RegisteredRange[];
  registered_inside: RegisteredRanges;
  transfers: TransferredRange[];
  transfers_inside: TransferredRanges;
  clouds: CloudRange[];
  clouds_inside: CloudRanges;
  relays: RelayRanges;
  observed: ObservedRanges;
  websites: LinkList;
  first_address: Lookup;
  names: [string, string][] | null;
  contents: NetworkContents | null;
}

export interface Accuracy {
  tested_ranges: number;
  right_country_percent: number | null;
  right_city_percent: number | null;
  within_50_km_percent: number | null;
  with_coordinates_percent: number | null;
  within_accuracy_percent: number | null;
  median_error_km: number | null;
  error_km_of_90_percent: number | null;
}

export interface Download {
  name: string;
  description: string;
  url: string;
  bytes: number;
  /** Seconds since 1970. */
  modified: number;
  sha256: string | null;
}

export interface Source {
  name: string;
  license: string;
  license_url: string;
  commercial_use: string;
  terms: string | null;
  published: string | null;
  fetched: string | null;
}

export interface Sources {
  built: string;
  accuracy: Record<string, unknown> | null;
  sources: Source[];
}
