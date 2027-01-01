// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

package iplore

import (
	"crypto/sha256"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"maps"
	"math/rand"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"os"
	"os/exec"
	"path/filepath"
	"reflect"
	"slices"
	"strings"
	"sync"
	"testing"
	"time"
)

func database(t *testing.T, name string) []byte {
	t.Helper()
	content, err := os.ReadFile("../crates/bindings/data/iplore-" + name + ".ipl")
	if err != nil {
		t.Skip(err)
	}
	return content
}

func randomAddresses(count int) []string {
	random := rand.New(rand.NewSource(7))
	addresses := []string{"1.1.1.1", "185.220.101.1", "2606:4700:4700::1111", "10.0.0.1"}
	addresses = append(addresses, "255.255.255.255", "::1", "fe80::1", "::ffff:192.168.1.1")
	for range count {
		octets := make([]byte, 4)
		if random.Intn(4) == 0 {
			octets = make([]byte, 16)
		}
		random.Read(octets)
		address, _ := netip.AddrFromSlice(octets)
		addresses = append(addresses, address.String())
	}
	return addresses
}

func TestMatchesNativeReader(t *testing.T) {
	const binary = "../crates/target/release/iplore"
	if _, err := os.Stat(binary); err != nil {
		t.Skip(err)
	}
	for _, name := range []string{"full", "country", "anonymizer"} {
		reader, err := NewReader(database(t, name))
		if err != nil {
			t.Fatal(err)
		}
		for _, address := range randomAddresses(100) {
			output, err := exec.Command(binary, "../crates/bindings/data/iplore-"+name+".ipl", address).Output()
			if err != nil {
				t.Fatal(err)
			}
			var native Answer
			if err := json.Unmarshal(output, &native); err != nil {
				t.Fatal(err)
			}
			answer, err := reader.Lookup(address)
			if err != nil || !reflect.DeepEqual(answer, native) {
				t.Errorf("%s %s: got %+v, %v, want %+v", name, address, answer, err, native)
			}
		}
	}
}

func TestUnknownNumbersAreNil(t *testing.T) {
	reader, err := NewReader(database(t, "full"))
	if err != nil {
		t.Fatal(err)
	}
	private, err := reader.Lookup("10.0.0.1")
	if err != nil {
		t.Fatal(err)
	}
	if private.AddressRisk != nil || private.NetworkRisk != nil || private.Place.Lat != nil {
		t.Errorf("unknown is not nil: %+v", private)
	}
	exit, err := reader.Lookup("185.220.101.1")
	if err != nil {
		t.Fatal(err)
	}
	if exit.AddressRisk == nil || *exit.AddressRisk <= 0 || exit.Place.Country.EU == nil {
		t.Errorf("known is missing: %+v", exit)
	}
}

func TestAddressGrammarMatchesTheSharedCases(t *testing.T) {
	content, err := os.ReadFile("../crates/reader/tests/addresses.json")
	if err != nil {
		t.Skip(err)
	}
	var cases struct {
		Valid   map[string]string
		Invalid []string
	}
	if err := json.Unmarshal(content, &cases); err != nil {
		t.Fatal(err)
	}
	for spelling, canonical := range cases.Valid {
		if parseAddress(spelling) != netip.MustParseAddr(canonical) {
			t.Errorf("%q is not %s", spelling, canonical)
		}
	}
	for _, text := range cases.Invalid {
		if parseAddress(text).IsValid() {
			t.Errorf("accepted %q", text)
		}
	}
}

func TestBrokenDatabasesNeverPanic(t *testing.T) {
	content := database(t, "country")
	if _, err := NewReader(content[:len(content)-1]); err == nil {
		t.Error("accepted a truncated file")
	}
	random := rand.New(rand.NewSource(11))
	for range 100 {
		mutated := slices.Clone(content)
		for range 8 {
			mutated[random.Intn(len(mutated))] = byte(random.Intn(256))
		}
		reader, err := NewReader(mutated)
		if err != nil {
			continue
		}
		for _, address := range randomAddresses(20) {
			_, _ = reader.Lookup(address)
		}
	}
}

type reply struct {
	status     int
	body       string
	retryAfter string
	link       string
}

func serve(t *testing.T, replies ...reply) (*Client, *[]string) {
	t.Helper()
	var requests []string
	handler := func(writer http.ResponseWriter, request *http.Request) {
		next := replies[min(len(requests), len(replies)-1)]
		body, _ := io.ReadAll(request.Body)
		requests = append(requests, request.URL.RequestURI()+string(body))
		if next.retryAfter != "" {
			writer.Header().Set("Retry-After", next.retryAfter)
		}
		if next.link != "" {
			writer.Header().Set("Link", next.link)
		}
		writer.Header().Set("Last-Modified", "Tue, 14 Nov 2023 22:13:20 GMT")
		writer.WriteHeader(next.status)
		_, _ = writer.Write([]byte(next.body))
	}
	server := httptest.NewServer(http.HandlerFunc(handler))
	t.Cleanup(server.Close)

	client := New()
	client.BaseURL, client.MirrorURL = server.URL, ""
	return client, &requests
}

func TestCallsBuildTheDocumentedURL(t *testing.T) {
	client, requests := serve(t, reply{status: 200, body: `{"items": []}`})
	ctx := t.Context()

	_, _ = client.Lookup(ctx, "2606:4700::1")
	_, _ = client.Websites(ctx, Websites{Category: "ipv6,own_dns", Not: "no_mail_server", Page: 2, Limit: 9})
	_, _ = client.Batch(ctx, []string{"1.1.1.1", "AS3320"})
	_, _ = client.Page(ctx, "company", "a/b c")
	_, _ = client.Lookup(ctx, "")
	_, _ = client.MyLookup(ctx)
	_, _ = client.Companies(ctx, Companies{Category: "banking", Country: "DE"})
	_, _ = client.CheckEmail(ctx, "someone@example.org")
	_, _ = client.CheckEmails(ctx, []string{"someone@example.org", "", "a.com"})

	expected := []string{
		"/lookup/2606:4700::1",
		"/api/websites?category=ipv6%2Cown_dns&limit=9&not=no_mail_server&page=2",
		"/api/batch1.1.1.1\nAS3320",
		"/api/company/a%2Fb%20c",
		"/lookup/%20",
		"/lookup",
		"/api/companies?category=banking&country=DE&page=0",
		"/api/email/example.org",
		`/api/email["example.org","","a.com"]`,
	}
	if !slices.Equal(*requests, expected) {
		t.Errorf("got %q, want %q", *requests, expected)
	}
}

func TestBatchesAreSplitAndKeepTheOrder(t *testing.T) {
	full := `{"items": [` + strings.Repeat("{},", 999) + "{}]}"
	client, requests := serve(t,
		reply{status: 200, body: full},
		reply{status: 200, body: `{"items": [{"id": "last"}]}`},
		reply{status: 200, body: `{"items": [{}, {}, {}]}`},
	)

	things := slices.Repeat([]string{"1.1.1.1"}, 1001)
	answers, err := client.Batch(t.Context(), things)
	if err != nil || len(answers) != 1001 || answers[1000].ID != "last" {
		t.Errorf("got %d answers, %v", len(answers), err)
	}

	_, err = client.Batch(t.Context(), []string{"1.1.1.1 8.8.8.8", "AS3320"})
	expectCode(t, err, "invalid_response")
	for _, thing := range []string{"1.1.1.1,8.8.8.8", "a.com\nb.com", " "} {
		_, err := client.Batch(t.Context(), []string{thing})
		expectCode(t, err, "invalid_entry")
	}
	if len(*requests) != 3 {
		t.Errorf("asked %d times", len(*requests))
	}
}

func expectCode(t *testing.T, err error, code string) {
	t.Helper()
	var failure *Error
	if !errors.As(err, &failure) || failure.Code != code {
		t.Errorf("got %v, want %s", err, code)
	}
}

func TestPagesOfAddressesAndNetworks(t *testing.T) {
	client, requests := serve(t, reply{status: 200, body: `{"summary": "one", "ptr": null}`})
	ctx := t.Context()

	page, err := client.Page(ctx, "network", "1.1.1.0/24", "summary")
	_, _ = client.Page(ctx, "ip", "1.1.1.1")
	_, _ = client.Entries(ctx, "network", "1.1.1.0/24", "websites", 1, 1000)

	_, isKnown := page.Facts["ptr"]
	if err != nil || page.Kind != "network" || page.ID != "1.1.1.0/24" || !isKnown {
		t.Errorf("got %+v, %v", page, err)
	}
	expected := []string{
		"/api/network/1.1.1.0/24?fields=summary",
		"/api/ip/1.1.1.1",
		"/api/network/1.1.1.0/24/websites?limit=1000&page=1",
	}
	if !slices.Equal(*requests, expected) {
		t.Errorf("got %q, want %q", *requests, expected)
	}
}

func TestAClientNeedsNoSettings(t *testing.T) {
	var asked, agent string
	handler := func(writer http.ResponseWriter, request *http.Request) {
		asked, agent = request.URL.RequestURI(), request.UserAgent()
		_, _ = writer.Write([]byte(`{"total": 1, "items": [{"id": "5511"}]}`))
	}
	server := httptest.NewServer(http.HandlerFunc(handler))
	defer server.Close()

	client := Client{BaseURL: server.URL + "/", UserAgent: "shop/1.0 (mail@example.org)"}
	found, err := client.Search(t.Context(), "orange", "company", "asn")

	if err != nil || asked != "/api/search?kind=company%2Casn&q=orange" {
		t.Errorf("got %v from %q", err, asked)
	}
	if len(found) != 1 || found[0].ID != "5511" {
		t.Errorf("found %v", found)
	}
	if agent != client.UserAgent {
		t.Errorf("asked as %q", agent)
	}
	if address := (&Client{}).address(nil, []string{"ip"}); address != defaultBaseURL+"/ip" {
		t.Errorf("asks %q", address)
	}
}

func TestUnknownIsNotZero(t *testing.T) {
	body := `{"age_days": null, "is_new": false, "expires_in_days": 0}`
	client, _ := serve(t, reply{status: 200, body: body})
	found, err := client.Registration(t.Context(), "heise.de")
	if err != nil || found.AgeDays != nil || found.IsNew == nil || *found.ExpiresInDays != 0 {
		t.Errorf("got %+v, %v", found, err)
	}
}

func TestItemsGoThroughAllPages(t *testing.T) {
	client, requests := serve(t,
		reply{status: 200, body: `{"next": "/api/websites?page=1", "items": [{"id": "a"}]}`},
		reply{status: 200, body: `{"next": null, "items": [{"id": "b"}]}`},
	)
	page, err := client.Websites(t.Context(), Websites{})
	if err != nil {
		t.Fatal(err)
	}

	var names []string
	for item, err := range client.Items(t.Context(), page) {
		if err != nil {
			t.Fatal(err)
		}
		names = append(names, item.ID)
	}

	if !slices.Equal(names, []string{"a", "b"}) || (*requests)[1] != "/api/websites?page=1" {
		t.Errorf("got %q from %q", names, *requests)
	}
}

func TestEntryIDsFollowThePages(t *testing.T) {
	client, requests := serve(t,
		reply{status: 200, body: "a.com\nb.com\n", link: `</second?page=1>; rel="next"`},
		reply{status: 200, body: "c.com\n"},
	)

	ids, err := client.EntryIDs(t.Context(), "network", "1.1.1.0/24", "websites")

	expected := []string{"/api/network/1.1.1.0/24/websites?format=txt", "/second?page=1"}
	if err != nil || len(ids) != 3 || !slices.Equal(*requests, expected) {
		t.Errorf("got %q, %v from %q", ids, err, *requests)
	}
}

type files struct{ content map[string]string }

func (f *files) ServeHTTP(writer http.ResponseWriter, request *http.Request) {
	content, found := f.content[request.URL.Path]
	if !found {
		http.Error(writer, `{"error": "unknown", "message": "no such file"}`, 404)
		return
	}
	modified := time.Unix(1700000000, 0)
	http.ServeContent(writer, request, request.URL.Path, modified, strings.NewReader(content))
}

func serveFiles(t *testing.T, content map[string]string) (string, *files) {
	t.Helper()
	served := &files{content: content}
	server := httptest.NewServer(served)
	t.Cleanup(server.Close)
	return server.URL, served
}

func sums(name, content string) string {
	return fmt.Sprintf("%x  %s\n", sha256.Sum256([]byte(content)), name)
}

func TestDownloadsAreCheckedAndRepaired(t *testing.T) {
	address, served := serveFiles(t, map[string]string{
		"/downloads/SHA256SUMS": sums("tor.netset", "1.2.3.4"),
		"/downloads/tor.netset": "1.2.3.4",
		"/downloads/abuse.json": "{}",
	})
	client := &Client{BaseURL: address}
	folder := t.TempDir()
	path := filepath.Join(folder, "tor.netset")

	expect := func(name string, expected bool) {
		t.Helper()
		isNew, err := client.Download(t.Context(), name, filepath.Join(folder, name))
		if err != nil || isNew != expected {
			t.Errorf("%s: got %v, %v, want %v", name, isNew, err, expected)
		}
	}
	expect("tor.netset", true)
	expect("tor.netset", false)
	expect("abuse.json", true)
	expect("abuse.json", false)
	if err := os.WriteFile(path, []byte("damaged"), 0o600); err != nil {
		t.Fatal(err)
	}
	expect("tor.netset", true)

	served.content["/downloads/SHA256SUMS"] = sums("tor.netset", "5.6.7.8")
	_, err := client.Download(t.Context(), "tor.netset", path)
	expectCode(t, err, "wrong_checksum")
	served.content["/downloads/page"] = "<!DOCTYPE html><html>log in"
	_, err = client.Download(t.Context(), "page", filepath.Join(folder, "page"))
	expectCode(t, err, "not_a_file")
	_, err = client.Download(t.Context(), "none", filepath.Join(folder, "none"))
	if err == nil || !strings.Contains(err.Error(), "no such file") {
		t.Errorf("got %v", err)
	}

	delete(served.content, "/downloads/SHA256SUMS")
	_, err = client.Download(t.Context(), "tor.netset", path)
	expectCode(t, err, "no_checksums")

	content, _ := os.ReadFile(path)
	present, err := os.Stat(path)
	if err != nil || string(content) != "1.2.3.4" || present.ModTime().Unix() != 1700000000 {
		t.Errorf("got %q, %v, %v", content, present, err)
	}
	if left, _ := filepath.Glob(filepath.Join(folder, "*.part")); left != nil {
		t.Errorf("left %q", left)
	}
}

func TestParallelDownloadsDoNotMix(t *testing.T) {
	content := strings.Repeat("1.2.3.4\n", 100_000)
	address, _ := serveFiles(t, map[string]string{
		"/downloads/SHA256SUMS": sums("vpn.netset", content),
		"/downloads/vpn.netset": content,
	})
	client := &Client{BaseURL: address}
	path := filepath.Join(t.TempDir(), "vpn.netset")

	var all sync.WaitGroup
	for range 8 {
		all.Go(func() {
			if _, err := client.Download(t.Context(), "vpn.netset", path); err != nil {
				t.Error(err)
			}
		})
	}
	all.Wait()
	if stored, err := os.ReadFile(path); err != nil || string(stored) != content {
		t.Errorf("got %d bytes, %v", len(stored), err)
	}
}

func TestFilesComeFromTheMirrorIfTheServerFails(t *testing.T) {
	client, _ := serve(t, reply{status: 521})
	mirror, _ := serveFiles(t, map[string]string{
		"/SHA256SUMS": sums("tor.netset", "1.2.3.4"), "/tor.netset": "1.2.3.4",
	})
	client.MirrorURL, client.Retries = mirror, 0
	folder := t.TempDir()

	isNew, err := client.Download(t.Context(), "tor.netset", filepath.Join(folder, "one"))
	if err != nil || !isNew {
		t.Errorf("got %v, %v", isNew, err)
	}

	_, err = client.Download(t.Context(), "none", filepath.Join(folder, "two"))
	var failure *Error
	if !errors.As(err, &failure) || failure.Status != 521 {
		t.Errorf("got %v", err)
	}
}

func TestTheReaderTellsAboutItsFile(t *testing.T) {
	reader, err := NewReader(database(t, "country"))
	if err != nil {
		t.Fatal(err)
	}
	about := reader.About()
	if about["built"] == nil || about["sources"] == nil || about["sections"] != nil {
		t.Errorf("got %v", slices.Collect(maps.Keys(about)))
	}
	first, _ := reader.Lookup("::ffff:8.8.8.8")
	second, err := reader.LookupAddr(netip.MustParseAddr("8.8.8.8"))
	if err != nil || first.Place.Country.Code != "US" || !reflect.DeepEqual(first, second) {
		t.Errorf("got %+v, %+v, %v", first, second, err)
	}
	if _, err := NewReader([]byte("<html></html>")); !errors.Is(err, ErrFormat) {
		t.Errorf("got %v", err)
	}
}

func TestTemporaryFailuresAreRetried(t *testing.T) {
	client, requests := serve(t,
		reply{status: 503, body: "busy", retryAfter: "0"},
		reply{status: 200, body: `{"network": {"asn": 13335}, "ptr": ["one"]}`},
	)

	answer, err := client.Lookup(t.Context(), "1.1.1.1")

	if err != nil || answer.Network.ASN != 13335 || len(*requests) != 2 {
		t.Errorf("got %+v, %v after %d requests", answer, err, len(*requests))
	}
}

func TestErrorsTellTheCode(t *testing.T) {
	body := `{"error": "unknown", "message": "nothing known about this"}`
	client, requests := serve(t, reply{status: 404, body: body})

	_, err := client.Domain(t.Context(), "example.invalid")

	var failure *Error
	if !errors.As(err, &failure) || failure.Status != 404 || failure.Code != "unknown" {
		t.Errorf("got %v", err)
	}
	if len(*requests) != 1 {
		t.Errorf("asked %d times", len(*requests))
	}
}

func TestLiveAnswersFitTheTypes(t *testing.T) {
	if os.Getenv("IPLORE_LIVE") == "" {
		t.Skip("IPLORE_LIVE is not set")
	}
	client, ctx := New(), t.Context()
	client.BaseURL = os.Getenv("IPLORE_LIVE")

	check := func(name string, answer any, err error) {
		if err != nil || reflect.ValueOf(answer).IsZero() {
			t.Errorf("%s: %v %v", name, answer, err)
		}
	}
	lookup, err := client.Lookup(ctx, "185.220.101.1")
	check("lookup", lookup, err)
	country, err := client.Country(ctx, "8.8.8.8")
	check("country", country, err)
	names, err := client.PTR(ctx, "8.8.8.8")
	check("ptr", names, err)
	own, err := client.MyAddress(ctx)
	check("my address", own, err)
	mine, err := client.MyLookup(ctx)
	check("my lookup", mine, err)
	found, err := client.Search(ctx, "cloudflare")
	check("search", found, err)
	batch, err := client.Batch(ctx, []string{"1.1.1.1", "AS3320"})
	check("batch", batch, err)
	shared, err := client.Shared(ctx, []string{"github.com", "npmjs.com"})
	check("shared", shared, err)
	websites, err := client.Websites(ctx, Websites{Category: "ipv6", Ending: "de"})
	check("websites", websites, err)
	networks, err := client.Networks(ctx, Networks{Category: "hosting", Country: "DE"})
	check("networks", networks, err)
	companies, err := client.Companies(ctx, Companies{Category: "banking"})
	check("companies", companies, err)
	path, err := client.Path(ctx, "AS3320", "github.com")
	check("path", path, err)
	summary, err := client.Summary(ctx, "1.1.1.1 GET /\n8.8.8.8 GET /")
	check("summary", summary, err)
	report, err := client.Report(ctx, "https://example.pages.dev/login")
	check("report", report, err)
	overview, err := client.Overview(ctx)
	check("overview", overview, err)
	sources, err := client.Sources(ctx)
	check("sources", sources, err)
	address, err := client.Address(ctx, "185.220.101.1")
	check("address", address, err)
	listings, err := client.Listings(ctx, "1.1.1.1")
	check("listings", listings, err)
	network, err := client.Network(ctx, "140.82.121.0", 24)
	check("network", network, err)
	domain, err := client.Domain(ctx, "github.com")
	check("domain", domain, err)
	hosts, err := client.EntryIDs(ctx, "domain", "github.com", "addresses")
	check("entry ids", hosts, err)
	registration, err := client.Registration(ctx, "github.com")
	check("registration", registration, err)
	detection, err := client.Detection(ctx, "github.com")
	check("detection", detection, err)
	similar, err := client.Similar(ctx, "paypal.com")
	check("similar", similar, err)
	settings, err := client.Check(ctx, "github.com")
	check("check", settings, err)
	email, err := client.CheckEmail(ctx, "someone@yopmail.com")
	check("check email", email, err)
	emails, err := client.CheckEmails(ctx, []string{"yopmail.com", "", "gmail.com"})
	check("check emails", emails, err)
	if !email.IsDisposable || len(emails) != 3 || emails[2].Type != "mailbox" {
		t.Errorf("emails: %+v %+v", email, emails)
	}
	records, err := client.DNS(ctx, "github.com")
	check("dns", records, err)
	block, err := client.Page(ctx, "network", "1.1.1.0/24")
	check("page of a network", block.Facts, err)
	huge, err := client.Network(ctx, "2606:4700::", 16)
	check("huge network", huge, err)
	entries, err := client.Entries(ctx, "asn", "3320", "prefixes", 1, 50)
	check("entries", entries, err)
}

func ExampleReader() {
	reader, err := Open("iplore-full.ipl")
	if err != nil {
		return
	}
	answer, _ := reader.Lookup("1.1.1.1")
	fmt.Println(answer.Network.ASN, answer.Network.Operator.Company)
}
