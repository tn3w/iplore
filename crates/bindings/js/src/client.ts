// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

import type {
  AddressPage,
  BatchEntry,
  Detection,
  DnsRecords,
  DomainCheck,
  Download,
  EmailCheck,
  EmailDomain,
  Link,
  ListPage,
  Listings,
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
} from "./models.js";

const maxRetrySeconds = 30;
const mostAtOnce = 1000;

const domainOf = (address: string) => address.slice(address.lastIndexOf("@") + 1);

const isOutage = (status: number) => status === 0 || status === 429 || status >= 502;

export interface ClientOptions {
  baseUrl?: string;
  /** Milliseconds one attempt may take. */
  timeout?: number;
  /** Extra attempts after rate limits, outages and network failures. */
  retries?: number;
  /** Name and contact of your program, like `my-app/1.0 (+https://example.com/contact)`. */
  userAgent?: string;
}

/** Several values are separated by commas and all of them must match. */
export interface WebsiteFilters {
  /** Like `ipv6` or `strict_senders`. */
  category?: string;
  /** Services the website proved its domain to, like `openai`. */
  service?: string;
  /** Domain of the company that runs the name servers. */
  dns?: string;
  /** Domain of the company that receives the mail. */
  mail?: string;
  /** Domain of a company that may send mail for the website. */
  sender?: string;
  /** Domain of a certificate authority that may issue for the website. */
  issuer?: string;
  /** AS number of a network the website is in, like `13335`. */
  network?: string;
  /** Categories to leave out. */
  not?: string;
  /** Last part of the name, like `de`. */
  ending?: string;
  /** The first is 0. */
  page?: number;
  /** Entries of a page, 50 if it is not given and at most 1,000. */
  limit?: number;
}

export interface NetworkFilters {
  /** Like `hosting` or `tier_1`, separated by commas. All of them must match. */
  category?: string;
  /** Two-letter codes, separated by commas. One of them must match. */
  country?: string;
  /** Categories to leave out. */
  not?: string;
  /** The first is 0. */
  page?: number;
  /** Entries of a page, 50 if it is not given and at most 1,000. */
  limit?: number;
}

export type CompanyFilters = NetworkFilters;

export class ApiError extends Error {
  override name = "ApiError";

  constructor(
    /** HTTP status, 0 when the server could not be reached. */
    readonly status: number,
    /** Like `unknown` or `invalid_address`. */
    readonly code: string,
    message: string,
    /** Seconds the server asked to wait. */
    readonly retryAfter?: number,
    options?: ErrorOptions,
  ) {
    super(message, options);
  }
}

interface Items<Entry> {
  items: Entry[];
}

interface Answered {
  body: string;
  next?: string;
}

const sleep = (seconds: number) =>
  new Promise((resolve) => setTimeout(resolve, seconds * 1000));

const lines = (text: string) => text.split("\n").filter(Boolean);

function withoutTrailingSlashes(url: string): string {
  let end = url.length;
  while (url[end - 1] === "/") end -= 1;
  return url.slice(0, end);
}

function errorOf(response: Response, body: string): ApiError {
  const { status, headers } = response;
  const seconds = Number.parseFloat(headers.get("retry-after") ?? "");
  const retryAfter = Number.isNaN(seconds) ? undefined : Math.max(seconds, 0);
  try {
    const { error, message } = JSON.parse(body);
    return new ApiError(status, error, message, retryAfter);
  } catch {
    return new ApiError(status, "http_error", `HTTP ${status}`, retryAfter);
  }
}

/** Asks the free API of ip.tn3w.dev, which needs no key. */
export class Client {
  readonly #baseUrl: string;
  readonly #timeout: number;
  readonly #retries: number;
  readonly #headers: Record<string, string>;

  constructor(options: ClientOptions = {}) {
    this.#baseUrl = withoutTrailingSlashes(options.baseUrl ?? "https://ip.tn3w.dev");
    this.#timeout = options.timeout ?? 10_000;
    this.#retries = options.retries ?? 2;
    this.#headers = options.userAgent ? { "user-agent": options.userAgent } : {};
  }

  /** Place, network, abuse and reverse DNS names of an address. */
  lookup(address: string): Promise<Lookup> {
    return this.#get(["lookup", address]);
  }

  /** What `lookup` tells about the address this client connects from. */
  myLookup(): Promise<Lookup> {
    return this.#get(["lookup"]);
  }

  /** Two-letter country code of an address, empty if it is unknown. */
  async country(address: string): Promise<string> {
    return (await this.#text(["country", address])).trim();
  }

  /** Reverse DNS names of an address. */
  async ptr(address: string): Promise<string[]> {
    return lines(await this.#text(["ptr", address]));
  }

  /** The address this client connects from. */
  async myAddress(): Promise<string> {
    return (await this.#text(["ip"])).trim();
  }

  /**
   * Finds networks, companies, places, services and websites by their name. An address,
   * AS number, domain, URL or email address is recognized and comes first.
   */
  async search(name: string): Promise<Link[]> {
    const found = await this.#get<Items<Link>>(["api", "search"], { q: name });
    return found.items;
  }

  /** Main facts of any number of things, in the same order, sent 1,000 at a time. */
  async batch(things: string[]): Promise<BatchEntry[]> {
    const answers: BatchEntry[] = [];
    for (let start = 0; start < things.length; start += mostAtOnce) {
      const part = things.slice(start, start + mostAtOnce);
      const text = JSON.stringify(part);
      const { items } = await this.#post<Items<BatchEntry>>(["api", "batch"], text);
      answers.push(...items);
    }
    return answers;
  }

  /** What 2 to 10 things have in common. */
  shared(things: string[]): Promise<Shared> {
    return this.#get(["api", "shared"], { q: things.join(",") });
  }

  /** Websites that match all filters, the most popular first. */
  websites(filters: WebsiteFilters): Promise<ListPage> {
    return this.#get(["api", "websites"], filters);
  }

  /** Networks that match all filters, the largest first. */
  networks(filters: NetworkFilters): Promise<ListPage> {
    return this.#get(["api", "networks"], filters);
  }

  /** Companies that match all filters, those with the most addresses first. */
  companies(filters: CompanyFilters): Promise<ListPage> {
    return this.#get(["api", "companies"], filters);
  }

  /** Estimates how data gets from one network to another. */
  path(from: string, to: string): Promise<NetworkPath> {
    return this.#get(["api", "path"], { q: `${from},${to}` });
  }

  /** Sums up who the addresses in a text of up to 1 MB are, such as a server log. */
  summary(text: string): Promise<Summary> {
    return this.#post(["api", "summary"], text);
  }

  /** Where to report a phishing, scam or malware website. */
  report(website: string): Promise<Report> {
    return this.#get(["api", "report"], { q: website });
  }

  /** Counts and rankings of all data. */
  overview(): Promise<Page> {
    return this.#get(["api", "overview"]);
  }

  /** Age, license and accuracy of the data. */
  sources(): Promise<Sources> {
    return this.#get(["api", "sources"]);
  }

  /** Databases and lists for offline use. `open` reads `.ipl` files by their `url`. */
  async downloads(): Promise<Download[]> {
    return (await this.#get<Items<Download>>(["api", "downloads"])).items;
  }

  /** An address with its routes, registrations, clouds, relays and websites. */
  address(address: string): Promise<AddressPage> {
    return this.#get(["api", "ip", address]);
  }

  /** Which public blocklists list an IPv4 address right now. */
  listings(address: string): Promise<Listings> {
    return this.#get(["api", "ip", address, "detection"]);
  }

  /** A block of addresses, such as `1.1.1.0` with the length 24. */
  network(address: string, length: number): Promise<NetworkPage> {
    return this.#get(["api", "network", address, String(length)]);
  }

  /** Hosting, DNS, mail, services and popularity of a domain. */
  domain(name: string): Promise<Page> {
    return this.page("domain", name);
  }

  /** Who registered a domain, asked right now. */
  registration(name: string): Promise<Registration> {
    return this.#get(["api", "domain", name, "registration"]);
  }

  /** How many security filters block a domain right now. */
  detection(name: string): Promise<Detection> {
    return this.#get(["api", "domain", name, "detection"]);
  }

  /** Existing names that can be mistaken for a domain. */
  similar(name: string): Promise<SimilarDomains> {
    return this.#get(["api", "domain", name, "similar"]);
  }

  /** Checks the DNS and mail settings of a domain right now. */
  check(name: string): Promise<DomainCheck> {
    return this.#get(["api", "domain", name, "check"]);
  }

  /**
   * Whether an email domain is disposable, with its mail servers, SPF and DMARC asked right
   * now. Of an address only the part after the @ is sent.
   */
  checkEmail(address: string): Promise<EmailCheck> {
    return this.#get(["api", "email", domainOf(address)]);
  }

  /**
   * Whether any number of email domains or addresses are disposable, in the same order and
   * without asking DNS. Only the parts after the @ are sent, 1,000 at a time.
   */
  async checkEmails(addresses: string[]): Promise<EmailDomain[]> {
    const answers: EmailDomain[] = [];
    for (let start = 0; start < addresses.length; start += mostAtOnce) {
      const domains = addresses.slice(start, start + mostAtOnce).map(domainOf);
      const body = JSON.stringify(domains);
      const { items } = await this.#post<Items<EmailDomain>>(["api", "email"], body);
      answers.push(...items);
    }
    return answers;
  }

  /** DNS records of a host name, asked right now. */
  dns(host: string): Promise<DnsRecords> {
    return this.#get(["api", "dns", host]);
  }

  /** Anything a link leads to, by its `kind` and `id`. */
  page(kind: string, id: string): Promise<Page> {
    return this.#get(["api", kind, id]);
  }

  /** Up to 1,000 entries of a list of a page. The first page is 0. */
  entries(
    kind: string,
    id: string,
    list: string,
    page = 0,
    limit = 50,
  ): Promise<ListPage> {
    return this.#get(["api", kind, id, list], { page, limit });
  }

  /**
   * Ids of all entries of a list, such as all `prefixes` of the kind `asn`, all
   * `addresses` of a `domain` or all `websites` of a `network` like `1.1.1.0/24`.
   */
  async entryIds(kind: string, id: string, list: string): Promise<string[]> {
    const ids: string[] = [];
    const parts = kind === "network" ? id.split("/") : [id];
    let next: string | undefined = this.#url(["api", kind, ...parts, list], {
      format: "txt",
    });
    while (next) {
      const page: Answered = await this.#retried(next);
      ids.push(...lines(page.body));
      next = page.next && this.#baseUrl + page.next;
    }
    return ids;
  }

  /** Every entry of a list, asking for its next pages when they are needed. */
  async *items(first: ListPage): AsyncGenerator<Link, void, void> {
    yield* first.items;
    for (let { next } = first; next; ) {
      const { body } = await this.#retried(this.#baseUrl + next);
      const page: ListPage = this.#parse(body);
      yield* page.items;
      next = page.next;
    }
  }

  async #get<Answer>(path: string[], query: object = {}): Promise<Answer> {
    return this.#parse(await this.#text(path, query));
  }

  async #post<Answer>(path: string[], body: string): Promise<Answer> {
    return this.#parse(await this.#text(path, {}, { method: "POST", body }));
  }

  #parse<Answer>(body: string): Answer {
    try {
      return JSON.parse(body);
    } catch (cause) {
      const message = String(cause);
      throw new ApiError(200, "invalid_response", message, undefined, { cause });
    }
  }

  async #text(
    path: string[],
    query: object = {},
    request?: RequestInit,
  ): Promise<string> {
    return (await this.#retried(this.#url(path, query), request)).body;
  }

  #url(path: string[], query: object): string {
    const given = Object.entries(query).filter(([, value]) => value !== undefined);
    const parameters = new URLSearchParams(given);
    const parts = path.map((part) => encodeURIComponent(part || " "));
    const address = [this.#baseUrl, ...parts].join("/");
    return given.length ? `${address}?${parameters}` : address;
  }

  async #retried(url: string, request?: RequestInit): Promise<Answered> {
    for (let attempt = 0; ; attempt++) {
      try {
        return await this.#send(url, request);
      } catch (error) {
        const isTemporary = error instanceof ApiError && isOutage(error.status);
        if (!isTemporary || attempt >= this.#retries) throw error;
        await sleep(Math.min(error.retryAfter ?? 2 ** attempt, maxRetrySeconds));
      }
    }
  }

  async #send(url: string, request?: RequestInit): Promise<Answered> {
    const signal = AbortSignal.timeout(this.#timeout);
    let response: Response;
    let body: string;
    try {
      response = await fetch(url, { ...request, headers: this.#headers, signal });
      body = await response.text();
    } catch (cause) {
      throw new ApiError(0, "network_error", String(cause), undefined, { cause });
    }
    if (!response.ok) throw errorOf(response, body);
    const link = response.headers.get("link") ?? "";
    return { body, next: /^<(.+)>; rel="next"$/.exec(link)?.[1] };
  }
}
