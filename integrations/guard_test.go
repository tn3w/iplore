// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

package iplore

import (
	"bytes"
	"context"
	"crypto/sha256"
	"encoding/json"
	"fmt"
	"log"
	"net/http"
	"net/http/httptest"
	"net/netip"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func databasePath(t *testing.T, name string) string {
	t.Helper()
	for _, directory := range []string{".scratch", "../crates/bindings/data"} {
		path := filepath.Join(directory, name)
		if _, err := os.Stat(path); err == nil {
			return path
		}
	}
	t.Skipf("%s not available", name)
	return ""
}

func TestRules(t *testing.T) {
	rules := Rules{
		BlockRisk:     0.5,
		BlockService:  []string{"tor_exit_node", "anonymous_vpn"},
		BlockCountry:  []string{"ru"},
		AllowCountry:  []string{"US", "DE"},
		BlockCategory: []string{"hosting"},
		AllowProvider: []string{"Googlebot"},
	}
	cases := []struct {
		name string
		info Info
		rule string
	}{
		{"clean", Info{Country: "US", Category: "cdn"}, ""},
		{"risk above threshold", Info{Country: "US", Risk: 0.7}, "block_risk"},
		{"risk at threshold", Info{Country: "US", Risk: 0.5}, "block_risk"},
		{"service", Info{Country: "US", Service: "TOR_EXIT_NODE"}, "block_service"},
		{"denied country", Info{Country: "RU"}, "block_country"},
		{"outside allow list", Info{Country: "FR"}, "allow_country"},
		{"unknown country passes", Info{}, ""},
		{"hosting", Info{Country: "DE", Category: "hosting"}, "block_category"},
		{"allowed provider", Info{Provider: "googlebot", Risk: 0.7}, ""},
		{"other provider", Info{Country: "FR", Provider: "Hetzner"}, "allow_country"},
		{"provider label on anonymizer", Info{
			Country: "US", Provider: "Googlebot", Service: "anonymous_vpn",
		}, "block_service"},
		{"provider label on risky anonymizer", Info{
			Country: "FR", Provider: "Googlebot", Service: "private_relay", Risk: 0.7,
		}, "block_risk"},
	}
	for _, c := range cases {
		if got := rules.BlockedBy(c.info); got != c.rule {
			t.Errorf("%s: got %q, want %q", c.name, got, c.rule)
		}
	}
}

func TestClientAddress(t *testing.T) {
	const proxy = "172.18.0.1:5"
	proxies := []netip.Prefix{netip.MustParsePrefix("172.16.0.0/12")}
	cases := []struct {
		name, peer string
		forwarded  []string
		want       string
	}{
		{"untrusted peer ignores header", "8.8.8.8:5000", []string{"1.1.1.1"}, "8.8.8.8"},
		{"untrusted ipv6 peer", "[2606:4700::1]:5", []string{"1.1.1.1"}, "2606:4700::1"},
		{"trusted peer without header", proxy, nil, "172.18.0.1"},
		{"single client", proxy, []string{"1.1.1.1"}, "1.1.1.1"},
		{"proxy appended", proxy, []string{"1.1.1.1, 172.18.0.1"}, "1.1.1.1"},
		{"spoofed prefix", proxy, []string{"6.6.6.6, 1.1.1.1"}, "1.1.1.1"},
		{"spoofed first line", proxy, []string{"6.6.6.6", "1.1.1.1"}, "1.1.1.1"},
		{"ipv6 client", proxy, []string{"2606:4700::1, 172.17.0.2"}, "2606:4700::1"},
		{"hop with port", proxy, []string{" 1.1.1.1:443 "}, "1.1.1.1"},
		{"only proxies", proxy, []string{"172.17.0.2, 172.18.0.1"}, "172.18.0.1"},
		{"garbage after client", proxy, []string{"1.1.1.1, nope"}, ""},
		{"garbage in later line", proxy, []string{"1.1.1.1", "nope"}, ""},
		{"garbage before proxy", proxy, []string{"nope, 172.17.0.2"}, ""},
		{"unknown token", proxy, []string{"unknown"}, ""},
		{"empty header", proxy, []string{""}, ""},
		{"empty hop", proxy, []string{"1.1.1.1,,172.17.0.2"}, ""},
		{"garbage left of client", proxy, []string{"nope, 1.1.1.1"}, "1.1.1.1"},
		{"invalid peer", "garbage", []string{"1.1.1.1"}, ""},
	}
	for _, c := range cases {
		request := &http.Request{RemoteAddr: c.peer, Header: http.Header{}}
		for _, line := range c.forwarded {
			request.Header.Add("X-Forwarded-For", line)
		}
		if got := ClientAddress(request, proxies); got != c.want {
			t.Errorf("%s: got %q, want %q", c.name, got, c.want)
		}
	}
}

func TestParseAddress(t *testing.T) {
	var cases struct {
		Valid   map[string]string
		Invalid []string
	}
	content, err := os.ReadFile("../crates/reader/tests/addresses.json")
	if err != nil {
		t.Fatal(err)
	}
	if err := json.Unmarshal(content, &cases); err != nil {
		t.Fatal(err)
	}
	for input, want := range cases.Valid {
		if got := parseAddress(input); got.String() != want {
			t.Errorf("%q: got %v, want %s", input, got, want)
		}
	}
	for _, input := range cases.Invalid {
		if got := parseAddress(input); got.IsValid() {
			t.Errorf("%q: accepted as %v", input, got)
		}
	}
}

func TestApplySanitizesHeaders(t *testing.T) {
	info := Info{
		Country:  "US",
		Provider: "Evil\r\nX-Injected: 1\x00\x7f" + strings.Repeat("é", 200),
		Service:  "\r\n",
	}
	header := http.Header{}
	info.Apply(header)
	provider := header.Get("X-Iplore-Provider")
	if strings.ContainsAny(provider, "\r\n\x00\x7f") || len(provider) > headerLimit {
		t.Errorf("unsafe provider header %q", provider)
	}
	if !strings.HasPrefix(provider, "EvilX-Injected: 1") {
		t.Errorf("provider header %q", provider)
	}
	if _, found := header["X-Iplore-Service"]; found {
		t.Error("empty value after sanitizing must not be set")
	}
}

func TestStripHeaders(t *testing.T) {
	header := http.Header{"X-Other": {"kept"}}
	for _, name := range []string{
		"X-Iplore-Country", "x-iplore-foo", "X_Iplore_Country", "X-Iplore_Country",
		"x_iplore-provider", "X_IPLORE_RISK",
	} {
		header[name] = []string{"forged"}
	}
	if StripHeaders(header); len(header) != 1 {
		t.Errorf("headers left: %v", header)
	}
}

func openGuard(t *testing.T, name string) *Guard {
	t.Helper()
	guard, err := NewGuard(t.Context(), databasePath(t, name), false)
	if err != nil {
		t.Fatal(err)
	}
	return guard
}

func TestInspectFailsOnBadAddress(t *testing.T) {
	guard := openGuard(t, "iplore-country.ipl")
	for _, address := range []string{"", " ", "nope", "1.1.1.1,2.2.2.2", "1.1. 1.1"} {
		if _, err := guard.Inspect(address); err != ErrAddress {
			t.Errorf("%q: got %v, want %v", address, err, ErrAddress)
		}
	}
}

func TestInspectKnowsEveryValue(t *testing.T) {
	guard := openGuard(t, "iplore-full.ipl")
	info, err := guard.Inspect("185.220.101.1")
	if err != nil || info.Service != "tor_exit_node" || info.Country == "" ||
		info.Category == "" || info.ASN == 0 || info.Risk == 0 {
		t.Errorf("got %+v %v", info, err)
	}
	if info, _ := guard.Inspect("66.249.66.1"); info.Provider != "Googlebot" {
		t.Errorf("got %+v", info)
	}
}

func TestReservedAddressesPassEveryRule(t *testing.T) {
	guard := openGuard(t, "iplore-full.ipl")
	rules := Rules{BlockRisk: 0.01, AllowCountry: []string{"DE"}}
	for _, address := range []string{
		"127.0.0.1", "10.0.0.1", "172.18.0.1", "192.168.1.1", "100.64.0.1",
		"169.254.1.1", "::1", "fd00::1", "fe80::1%eth0", "::ffff:10.0.0.1",
	} {
		info, err := guard.Inspect(address)
		if err != nil || info != (Info{}) || rules.BlockedBy(info) != "" {
			t.Errorf("%s: got %+v %v", address, info, err)
		}
	}
}

func TestSetRejectsWrongRules(t *testing.T) {
	cases := [][]string{
		{"block_countries", "AU"},
		{"Block_Country", "AU"},
		{"block_country"},
		{"block_risk"},
		{"block_risk", "0.5", "0.6"},
	}
	for _, risk := range []string{"", "abc", "NaN", "Inf", "-0.1", "0", "1.01", "1e999"} {
		cases = append(cases, []string{"block_risk", risk})
	}
	for _, words := range cases {
		if err := new(Rules).Set(words[0], words[1:]...); err == nil {
			t.Errorf("accepted %q", words)
		}
	}
	for _, risk := range []string{"0.5", "1", "0.0001", "1e-3"} {
		if err := new(Rules).Set("block_risk", risk); err != nil {
			t.Error(err)
		}
	}
}

func TestCheckFindsRulesThatNeverMatch(t *testing.T) {
	guard := openGuard(t, "iplore-full.ipl")
	wrong := []Rules{
		{BlockRisk: -0.5},
		{BlockRisk: 5},
		{BlockCountry: []string{"UK"}},
		{BlockCountry: []string{"AU", "Germany"}},
		{AllowCountry: []string{"DE", ""}},
		{BlockService: []string{"tor"}},
		{BlockCategory: []string{"hosts"}},
		{AllowProvider: []string{" "}},
	}
	for _, rules := range wrong {
		if guard.Check(rules) == nil {
			t.Errorf("accepted %+v", rules)
		}
	}
	right := Rules{
		BlockRisk:     0.5,
		BlockCountry:  []string{"xk", "GB"},
		BlockService:  []string{"TOR_exit_node"},
		BlockCategory: []string{"hosting"},
		AllowProvider: []string{"Googlebot"},
	}
	if err := guard.Check(right); err != nil {
		t.Error(err)
	}
}

func TestCheckFindsFieldsTheFileLacks(t *testing.T) {
	guard := openGuard(t, "iplore-country.ipl")
	if err := guard.Check(Rules{BlockCountry: []string{"DE"}}); err != nil {
		t.Error(err)
	}
	for _, rules := range []Rules{
		{BlockRisk: 0.5}, {BlockService: []string{"tor_exit_node"}},
	} {
		if guard.Check(rules) == nil {
			t.Errorf("accepted %+v", rules)
		}
	}
}

func TestUpdateDownloadsAndRefreshes(t *testing.T) {
	content, err := os.ReadFile(databasePath(t, "iplore-country.ipl"))
	if err != nil {
		t.Fatal(err)
	}
	checks := make(chan struct{}, 2)
	server := httptest.NewServer(http.HandlerFunc(
		func(writer http.ResponseWriter, request *http.Request) {
			if strings.HasSuffix(request.URL.Path, "SHA256SUMS") {
				checks <- struct{}{}
				fmt.Fprintf(writer, "%x  iplore-country.ipl\n", sha256.Sum256(content))
				return
			}
			if request.URL.Path != "/downloads/iplore-country.ipl" {
				t.Errorf("asked for %s", request.URL.Path)
			}
			http.ServeContent(writer, request, "", time.Unix(1e9, 0), bytes.NewReader(content))
		}))
	defer server.Close()
	before := *client
	defer func() { *client = before }()
	client.BaseURL, client.MirrorURL = server.URL, ""

	path := filepath.Join(t.TempDir(), "iplore-country.ipl")
	ctx, cancel := context.WithCancel(t.Context())
	defer cancel()
	guard, err := NewGuard(ctx, path, true)
	if err != nil {
		t.Fatal(err)
	}
	if info, err := guard.Inspect("1.1.1.1"); err != nil || info.Country != "AU" {
		t.Errorf("got %+v %v", info, err)
	}
	for range 2 {
		select {
		case <-checks:
		case <-time.After(10 * time.Second):
			t.Fatal("did not look for a newer file")
		}
	}
}

func TestMissingDatabaseIsAnError(t *testing.T) {
	for _, file := range []string{"", filepath.Join(t.TempDir(), "missing.ipl")} {
		if guard, err := NewGuard(t.Context(), file, false); err == nil || guard != nil {
			t.Errorf("%q: got %v %v", file, guard, err)
		}
	}
}

func TestReloadKeepsPreviousDatabase(t *testing.T) {
	original, err := os.ReadFile(databasePath(t, "iplore-country.ipl"))
	if err != nil {
		t.Fatal(err)
	}
	path := filepath.Join(t.TempDir(), "database.ipl")
	write := func(content []byte, age time.Duration) {
		if err := os.WriteFile(path, content, 0o600); err != nil {
			t.Fatal(err)
		}
		modified := time.Now().Add(age)
		if err := os.Chtimes(path, modified, modified); err != nil {
			t.Fatal(err)
		}
	}
	write(original, -time.Hour)
	guard, err := NewGuard(t.Context(), path, false)
	if err != nil {
		t.Fatal(err)
	}
	var logged bytes.Buffer
	log.SetOutput(&logged)
	defer log.SetOutput(os.Stderr)
	write(original[:len(original)/2], 0)
	for range 3 {
		guard.checked = time.Time{}
		guard.current()
	}
	info, err := guard.Inspect("1.1.1.1")
	if err != nil || info.Country == "" {
		t.Fatalf("old data lost: %v %v", info, err)
	}
	if lines := strings.Count(logged.String(), "\n"); lines != 1 {
		t.Errorf("logged %d lines, want 1: %q", lines, logged.String())
	}
	write(original, time.Minute)
	guard.checked = time.Time{}
	guard.current()
	if guard.failure != "" {
		t.Errorf("failure not cleared: %s", guard.failure)
	}
}

func TestNewGuardRejectsBrokenFile(t *testing.T) {
	path := filepath.Join(t.TempDir(), "database.ipl")
	broken := []byte("IPLORE\x00\x01\xff\xff\xff\xff")
	if err := os.WriteFile(path, broken, 0o600); err != nil {
		t.Fatal(err)
	}
	if guard, err := NewGuard(t.Context(), path, false); err == nil || guard != nil {
		t.Errorf("accepted broken file: %v %v", guard, err)
	}
}
