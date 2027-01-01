// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

// Package iplore looks up IP addresses, offline from one file with [Open] or online by
// the free API of ip.tn3w.dev with [New].
package iplore

import (
	"cmp"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"iter"
	"net/http"
	"net/url"
	"slices"
	"strconv"
	"strings"
	"time"
)

const (
	mostAtOnce     = 1000
	defaultBaseURL = "https://ip.tn3w.dev"
	mirrorURL      = "https://github.com/tn3w/iplore/releases/latest/download"
	userAgent      = "iplore-go/0.9.0"
)

// Client asks the free API of ip.tn3w.dev, which needs no key. [New] creates one with
// good defaults. It is safe for concurrent use.
type Client struct {
	BaseURL   string       // https://ip.tn3w.dev if empty
	MirrorURL string       // where Download finds the files if the server fails
	HTTP      *http.Client // one with a timeout of 10 seconds if nil
	Retries   int          // extra attempts after rate limits, outages and network failures
	UserAgent string       // name and contact of your program, the package if empty
}

var defaultHTTP = &http.Client{Timeout: 10 * time.Second}

// New returns a client with a timeout of 10 seconds and 2 retries.
func New() *Client {
	return &Client{
		BaseURL:   defaultBaseURL,
		MirrorURL: mirrorURL,
		HTTP:      defaultHTTP,
		Retries:   2,
	}
}

// Websites says what the websites of [Client.Websites] must have. Several values are
// separated by commas and all of them must match.
type Websites struct {
	Category string // like "ipv6" or "strict_senders"
	Service  string // services the website proved its domain to, like "openai"
	DNS      string // domain of the company that runs the name servers
	Mail     string // domain of the company that receives the mail
	Sender   string // domain of a company that may send mail for the website
	Issuer   string // domain of a certificate authority that may issue for it
	Network  string // AS number of a network the website is in, like "13335"
	Not      string // categories to leave out
	Ending   string // last part of the name, like "de"
	Page     int    // the first is 0
	Limit    int    // entries of a page, at most 1,000, 0 means 50
}

// Networks says what the networks of [Client.Networks] must have, separated by commas.
type Networks struct {
	Category string // like "hosting" or "tier_1", all of them must match
	Country  string // two-letter codes, one of them must match
	Not      string // categories to leave out
	Page     int    // the first is 0
	Limit    int    // entries of a page, at most 1,000, 0 means 50
}

// Companies says what the companies of [Client.Companies] must have.
type Companies = Networks

// Lookup returns place, network, abuse and reverse DNS names of an address. With fields
// like "network.asn" it returns only these, which is faster without "ptr".
func (c *Client) Lookup(
	ctx context.Context, address string, fields ...string,
) (Lookup, error) {
	return get[Lookup](ctx, c, only(fields), "lookup", address)
}

// MyLookup returns what [Client.Lookup] tells about the address this client connects
// from.
func (c *Client) MyLookup(ctx context.Context) (Lookup, error) {
	return get[Lookup](ctx, c, nil, "lookup")
}

// Country returns the two-letter country code of an address, or "" if it is unknown.
func (c *Client) Country(ctx context.Context, address string) (string, error) {
	return c.text(ctx, "country", address)
}

// PTR returns the reverse DNS names of an address.
func (c *Client) PTR(ctx context.Context, address string) ([]string, error) {
	return c.lines(ctx, "ptr", address)
}

// MyAddress returns the address this client connects from.
func (c *Client) MyAddress(ctx context.Context) (string, error) {
	return c.text(ctx, "ip")
}

// Search finds networks, companies, places, services and websites by their name. An
// address, AS number, domain, URL or email address is recognized and comes first. With
// kinds like "company" it returns only these.
func (c *Client) Search(
	ctx context.Context, name string, kinds ...string,
) ([]Link, error) {
	query := given(map[string]string{"q": name, "kind": strings.Join(kinds, ",")})
	found, err := get[items[Link]](ctx, c, query, "api", "search")
	return found.Items, err
}

// Batch returns the main facts of any number of things of any kind, in the same order.
// It sends 1,000 at a time and stops at the first error. A thing must not be empty or
// hold a comma or line break, which separate things.
func (c *Client) Batch(ctx context.Context, things []string) ([]BatchEntry, error) {
	isList := func(thing string) bool {
		return strings.TrimSpace(thing) == "" || strings.ContainsAny(thing, ",\r\n")
	}
	if at := slices.IndexFunc(things, isList); at >= 0 {
		message := fmt.Sprintf("%q is not one thing", things[at])
		return nil, &Error{Status: 400, Code: "invalid_entry", Message: message}
	}

	var answers []BatchEntry
	for part := range slices.Chunk(things, mostAtOnce) {
		text := strings.Join(part, "\n")
		found, err := post[items[BatchEntry]](ctx, c, text, "api", "batch")
		if err != nil {
			return answers, err
		}
		answer := found.Items
		if len(answer) != len(part) {
			message := fmt.Sprintf("%d answers for %d things", len(answer), len(part))
			return answers, &Error{Status: 200, Code: "invalid_response", Message: message}
		}
		answers = append(answers, answer...)
	}
	return answers, nil
}

// Shared returns what 2 to 10 things have in common.
func (c *Client) Shared(ctx context.Context, things []string) (Shared, error) {
	query := url.Values{"q": {strings.Join(things, ",")}}
	return get[Shared](ctx, c, query, "api", "shared")
}

// Websites returns websites that match all filters, the most popular first.
func (c *Client) Websites(ctx context.Context, filters Websites) (ListPage, error) {
	query := given(map[string]string{
		"category": filters.Category,
		"service":  filters.Service,
		"dns":      filters.DNS,
		"mail":     filters.Mail,
		"sender":   filters.Sender,
		"issuer":   filters.Issuer,
		"network":  filters.Network,
		"not":      filters.Not,
		"ending":   filters.Ending,
		"page":     strconv.Itoa(filters.Page),
		"limit":    limit(filters.Limit),
	})
	return get[ListPage](ctx, c, query, "api", "websites")
}

// Networks returns networks that match all filters, the largest first.
func (c *Client) Networks(ctx context.Context, filters Networks) (ListPage, error) {
	return c.members(ctx, "networks", filters)
}

// Companies returns companies that match all filters, those with the most addresses
// first.
func (c *Client) Companies(ctx context.Context, filters Companies) (ListPage, error) {
	return c.members(ctx, "companies", filters)
}

func (c *Client) members(
	ctx context.Context, kind string, filters Networks,
) (ListPage, error) {
	query := given(map[string]string{
		"category": filters.Category,
		"country":  filters.Country,
		"not":      filters.Not,
		"page":     strconv.Itoa(filters.Page),
		"limit":    limit(filters.Limit),
	})
	return get[ListPage](ctx, c, query, "api", kind)
}

// Path estimates how data gets from one network to another.
func (c *Client) Path(ctx context.Context, from, to string) (NetworkPath, error) {
	return get[NetworkPath](ctx, c, url.Values{"q": {from + "," + to}}, "api", "path")
}

// Summary sums up who the addresses in a text of up to 1 MB are, such as a server log.
func (c *Client) Summary(ctx context.Context, text string) (Summary, error) {
	return post[Summary](ctx, c, text, "api", "summary")
}

// Report returns where to report a phishing, scam or malware website.
func (c *Client) Report(ctx context.Context, website string) (Report, error) {
	return get[Report](ctx, c, url.Values{"q": {website}}, "api", "report")
}

// Overview returns counts and rankings of all data.
func (c *Client) Overview(ctx context.Context) (Page, error) {
	return get[Page](ctx, c, nil, "api", "overview")
}

// Sources returns age, license and accuracy of the data.
func (c *Client) Sources(ctx context.Context) (Sources, error) {
	return get[Sources](ctx, c, nil, "api", "sources")
}

// Downloads returns the databases and lists for offline use.
func (c *Client) Downloads(ctx context.Context) ([]Download, error) {
	found, err := get[items[Download]](ctx, c, nil, "api", "downloads")
	return found.Items, err
}

// Address returns an address with its routes, registrations, clouds and websites, or
// only the given fields.
func (c *Client) Address(
	ctx context.Context, address string, fields ...string,
) (AddressPage, error) {
	return get[AddressPage](ctx, c, only(fields), "api", "ip", address)
}

// Listings returns which public blocklists list an IPv4 address right now.
func (c *Client) Listings(ctx context.Context, address string) (Listings, error) {
	return get[Listings](ctx, c, nil, "api", "ip", address, "detection")
}

// Network returns a block of addresses, such as "1.1.1.0" with the length 24.
func (c *Client) Network(
	ctx context.Context, address string, length int,
) (NetworkPage, error) {
	return get[NetworkPage](ctx, c, nil, "api", "network", address, strconv.Itoa(length))
}

// Domain returns hosting, DNS, mail, services and popularity of a domain.
func (c *Client) Domain(ctx context.Context, name string) (Page, error) {
	return c.Page(ctx, "domain", name)
}

// Registration returns who registered a domain, asked right now.
func (c *Client) Registration(ctx context.Context, name string) (Registration, error) {
	return get[Registration](ctx, c, nil, "api", "domain", name, "registration")
}

// Detection returns how many security filters block a domain right now.
func (c *Client) Detection(ctx context.Context, name string) (Detection, error) {
	return get[Detection](ctx, c, nil, "api", "domain", name, "detection")
}

// Similar returns existing names that can be mistaken for a domain.
func (c *Client) Similar(ctx context.Context, name string) (SimilarDomains, error) {
	return get[SimilarDomains](ctx, c, nil, "api", "domain", name, "similar")
}

// Check checks the DNS and mail settings of a domain right now.
func (c *Client) Check(ctx context.Context, name string) (DomainCheck, error) {
	return get[DomainCheck](ctx, c, nil, "api", "domain", name, "check")
}

// CheckEmail tells whether an email domain is disposable, and asks DNS right now for its
// mail servers, SPF and DMARC. Of an address only the part after the @ is sent.
func (c *Client) CheckEmail(ctx context.Context, address string) (EmailCheck, error) {
	return get[EmailCheck](ctx, c, nil, "api", "email", domainOf(address))
}

// CheckEmails tells for any number of email domains or addresses whether they are
// disposable, in the same order and without asking DNS. Only the parts after the @ are
// sent, 1,000 at a time. It stops at the first error.
func (c *Client) CheckEmails(
	ctx context.Context, addresses []string,
) ([]EmailDomain, error) {
	var answers []EmailDomain
	for part := range slices.Chunk(addresses, mostAtOnce) {
		domains := make([]string, len(part))
		for i, address := range part {
			domains[i] = domainOf(address)
		}
		body, err := json.Marshal(domains)
		if err != nil {
			return answers, err
		}
		found, err := post[items[EmailDomain]](ctx, c, string(body), "api", "email")
		if err != nil {
			return answers, err
		}
		answers = append(answers, found.Items...)
	}
	return answers, nil
}

func domainOf(address string) string {
	return address[strings.LastIndex(address, "@")+1:]
}

// DNS returns the DNS records of a host name, asked right now.
func (c *Client) DNS(ctx context.Context, host string) (DNSRecords, error) {
	return get[DNSRecords](ctx, c, nil, "api", "dns", host)
}

// Page returns anything a [Link] leads to, by its Kind and ID, or only the given fields.
func (c *Client) Page(
	ctx context.Context, kind, id string, fields ...string,
) (Page, error) {
	path := pathOf(kind, id)
	answer, err := c.retry(ctx, http.MethodGet, c.address(only(fields), path), "")
	page, err := decode[Page](answer.body, err)
	if err != nil || kind != "ip" && kind != "network" {
		return page, err
	}
	page.Kind, page.ID = kind, id
	page.Facts, err = decode[map[string]any](answer.body, nil)
	return page, err
}

// a block of addresses such as 1.1.1.0/24 is two parts of the path
func pathOf(kind, id string) []string {
	if address, length, found := strings.Cut(id, "/"); found && kind == "network" {
		return []string{"api", kind, address, length}
	}
	return []string{"api", kind, id}
}

func only(fields []string) url.Values {
	return given(map[string]string{"fields": strings.Join(fields, ",")})
}

// Entries returns entries of a list of a [Page], at most 1,000. The first page is 0, and
// a size of 0 means 50.
func (c *Client) Entries(
	ctx context.Context, kind, id, list string, page, size int,
) (ListPage, error) {
	query := given(map[string]string{"page": strconv.Itoa(page), "limit": limit(size)})
	return get[ListPage](ctx, c, query, append(pathOf(kind, id), list)...)
}

// EntryIDs returns the ids of all entries of a list, such as all "prefixes" of the kind
// "asn", all "addresses" of a "domain" or all "websites" of a "network" like
// "1.1.1.0/24".
func (c *Client) EntryIDs(ctx context.Context, kind, id, list string) ([]string, error) {
	var ids []string
	next := c.address(url.Values{"format": {"txt"}}, append(pathOf(kind, id), list))
	for next != "" {
		page, err := c.retry(ctx, http.MethodGet, next, "")
		if err != nil {
			return ids, err
		}
		for line := range strings.Lines(string(page.body)) {
			ids = append(ids, strings.TrimSpace(line))
		}
		next = page.next
	}
	return ids, nil
}

// Items goes through every entry of a list and asks for its next pages when they are
// needed. It stops after the first error.
func (c *Client) Items(ctx context.Context, page ListPage) iter.Seq2[Link, error] {
	return func(yield func(Link, error) bool) {
		for {
			for _, item := range page.Items {
				if !yield(item, nil) {
					return
				}
			}
			if page.Next == "" {
				return
			}
			answer, err := c.retry(ctx, http.MethodGet, c.base()+page.Next, "")
			if page, err = decode[ListPage](answer.body, err); err != nil {
				yield(Link{}, err)
				return
			}
		}
	}
}

func limit(size int) string {
	if size == 0 {
		return ""
	}
	return strconv.Itoa(size)
}

func given(values map[string]string) url.Values {
	query := url.Values{}
	for name, value := range values {
		if value != "" {
			query.Set(name, value)
		}
	}
	return query
}

func get[T any](
	ctx context.Context, c *Client, query url.Values, path ...string,
) (T, error) {
	answer, err := c.retry(ctx, http.MethodGet, c.address(query, path), "")
	return decode[T](answer.body, err)
}

func post[T any](ctx context.Context, c *Client, text string, path ...string) (T, error) {
	answer, err := c.retry(ctx, http.MethodPost, c.address(nil, path), text)
	return decode[T](answer.body, err)
}

func decode[T any](body []byte, err error) (T, error) {
	var answer T
	if err != nil {
		return answer, err
	}
	if err := json.Unmarshal(body, &answer); err != nil {
		return answer, &Error{
			Status: 200, Code: "invalid_response", Message: err.Error(), cause: err,
		}
	}
	return answer, nil
}

func (c *Client) text(ctx context.Context, path ...string) (string, error) {
	answer, err := c.retry(ctx, http.MethodGet, c.address(nil, path), "")
	return strings.TrimSpace(string(answer.body)), err
}

func (c *Client) lines(ctx context.Context, path ...string) ([]string, error) {
	text, err := c.text(ctx, path...)
	return strings.Fields(text), err
}

func (c *Client) base() string {
	return strings.TrimRight(cmp.Or(c.BaseURL, defaultBaseURL), "/")
}

func (c *Client) address(query url.Values, path []string) string {
	var address strings.Builder
	address.WriteString(c.base())
	for _, part := range path {
		address.WriteString("/" + url.PathEscape(cmp.Or(part, " ")))
	}
	if len(query) > 0 {
		address.WriteString("?" + query.Encode())
	}
	return address.String()
}

type items[T any] struct{ Items []T }

type answer struct {
	body []byte
	next string
}

func (c *Client) retry(ctx context.Context, method, address, text string) (answer, error) {
	var received answer
	err := c.retried(ctx, func() (err error) {
		received, err = c.send(ctx, method, address, text)
		return err
	})
	return received, err
}

func (c *Client) retried(ctx context.Context, attempt func() error) error {
	for failures := 0; ; failures++ {
		err := attempt()

		var failure *Error
		if !errors.As(err, &failure) || !failure.isTemporary() || failures >= c.Retries {
			return err
		}

		select {
		case <-ctx.Done():
			return ctx.Err()
		case <-time.After(failure.delay(failures)):
		}
	}
}

func (c *Client) send(ctx context.Context, method, address, text string) (answer, error) {
	request, err := http.NewRequestWithContext(ctx, method, address, strings.NewReader(text))
	if err != nil {
		return answer{}, err
	}
	request.Header.Set("User-Agent", cmp.Or(c.UserAgent, userAgent))
	if method == http.MethodPost {
		request.Header.Set("Content-Type", "text/plain")
	}

	response, err := cmp.Or(c.HTTP, defaultHTTP).Do(request)
	if err != nil {
		return answer{}, networkError(ctx, err)
	}
	defer response.Body.Close()

	body, err := io.ReadAll(response.Body)
	if err != nil {
		return answer{}, networkError(ctx, err)
	}
	if response.StatusCode != http.StatusOK {
		return answer{}, apiError(response, body)
	}
	return answer{body, c.nextPage(response.Header.Get("Link"))}, nil
}

func (c *Client) nextPage(link string) string {
	path, isNext := strings.CutSuffix(link, `>; rel="next"`)
	if !isNext {
		return ""
	}
	return c.base() + strings.TrimPrefix(path, "<")
}

func networkError(ctx context.Context, err error) error {
	if ctx.Err() != nil {
		return ctx.Err()
	}
	return &Error{Code: "network_error", Message: err.Error(), cause: err}
}

func apiError(response *http.Response, body []byte) error {
	failure := &Error{
		Status:     response.StatusCode,
		Code:       "http_error",
		Message:    response.Status,
		retryAfter: response.Header.Get("Retry-After"),
	}
	var answer struct{ Error, Message string }
	if json.Unmarshal(body, &answer) == nil && answer.Error != "" {
		failure.Code, failure.Message = answer.Error, answer.Message
	}
	return failure
}
