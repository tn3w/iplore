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

export interface Link {
  kind: string;
  id: string;
  name?: string;
  country?: string;
  count?: number;
  rank?: number;
  cone?: number;
  rpki?: string;
  purpose?: string;
  handle?: string;
  region?: string;
  distance_km?: number;
  date?: string;
  from?: string;
  to?: string;
  country_share_percent?: number;
  is_exit?: boolean;
  bytes_per_second?: number;
  address?: string;
  network?: Link;
  position?: number[];
}

export interface LinkList {
  total: number;
  listed?: number;
  items: Link[];
}

export interface ListPage {
  total: number;
  /** Domains and AS numbers that no website uses. */
  unknown?: string[];
  listed?: number;
  page: number;
  pages: number;
  next: string | null;
  items: Link[];
}

export interface Page {
  kind: string;
  id: string;
  summary?: string;
  facts: Record<string, unknown>;
  lists: Record<string, LinkList | null>;
}

export interface BatchEntry {
  query: string;
  kind?: string;
  id?: string;
  error?: string;
  /** What `error` means, in words. */
  message?: string;
  facts?: Record<string, unknown>;
}

export interface SharedThing {
  kind: string;
  id: string;
  name?: string;
  country?: string;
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
  unknown?: string[];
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
  kind?: string;
  id: string;
  name?: string;
  addresses: number;
  mentions?: number;
}

export interface KnownAddress {
  kind: string;
  id: string;
  mentions?: number;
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
  roles?: string[];
  country?: string;
  is_filled?: boolean;
  is_standard_address?: boolean;
  is_related?: boolean;
  is_important?: boolean;
  is_unknown?: boolean;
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
  id?: string;
  type?: "disposable" | "forwarding" | "mailbox" | "isp" | "hosting" | "other";
  is_disposable?: boolean;
  /** From sure to unsure, only of disposable domains. */
  evidence?: "mail_server" | "careful_list" | "checked_list" | "collected_list";
  status?: "active" | "other_mail_server" | "no_mail_server" | "gone" | "unknown";
  service?: string | null;
  mail_server?: string;
  lists?: number;
  first_seen?: string;
  listed_as?: string;
  name?: string;
  cost?: "free" | "freemium" | "paid";
  /** What was asked, only if it holds no domain. */
  query?: string;
  error?: string;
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
  company?: Link;
  country?: string;
  registry?: string;
  status?: string;
  created?: string;
}

export interface RegisteredRanges {
  total: number;
  items: RegisteredRange[];
}

export interface Transfer {
  date?: string;
  from?: string;
  to?: string;
  from_registry?: string;
  to_registry?: string;
  is_merger?: boolean;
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
  provider?: string;
  region?: string;
  services?: string[];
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
  fingerprint?: string;
  nickname?: string;
  platform?: string;
  flags?: string[];
  first_seen?: string;
  bytes_per_second?: number;
  is_exit?: boolean;
  is_guard?: boolean;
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
  role?: string;
  categories?: string[];
  first_seen?: number;
  last_seen?: number;
  requests?: number;
  robots_txt?: boolean;
  score?: number;
  user_agents?: string[];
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
  name_server_for?: number;
  mail_server_for?: number;
}

export interface Server {
  host_count?: number;
  name_server_for?: number;
  mail_server_for?: number;
  hosts?: ServerHost[];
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
  names: [string, string][];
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
  terms?: string | null;
  published: string | null;
  fetched: string | null;
}

export interface Sources {
  built: string;
  accuracy: Record<string, unknown> | null;
  sources: Source[];
}
