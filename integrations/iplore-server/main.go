// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

// Command iplore-server tells nginx and Traefik whether to let a visitor through.
package main

import (
	"context"
	"errors"
	"flag"
	"fmt"
	"log"
	"net/http"
	"net/netip"
	"net/url"
	"strconv"
	"strings"
	"time"

	iplore "github.com/tn3w/iplore/integrations"
)

func parseRules(text string) (iplore.Rules, error) {
	var rules iplore.Rules
	query, err := url.ParseQuery(text)
	if err != nil {
		return rules, err
	}

	for name, values := range query {
		if len(values) != 1 {
			return rules, fmt.Errorf("%s given %d times", name, len(values))
		}
		if name == "dry_run" {
			rules.DryRun, err = strconv.ParseBool(values[0])
		} else {
			err = rules.Set(name, splitList(values[0])...)
		}
		if err != nil {
			return rules, err
		}
	}
	return rules, nil
}

func splitList(text string) []string {
	items := strings.Split(text, ",")
	for index, item := range items {
		items[index] = strings.TrimSpace(item)
	}
	return items
}

func parseProxies(text string) ([]netip.Prefix, error) {
	var proxies []netip.Prefix
	for _, item := range splitList(text) {
		if item == "" {
			continue
		}
		network, err := netip.ParsePrefix(item)
		if err != nil {
			return nil, err
		}
		proxies = append(proxies, network)
	}
	return proxies, nil
}

func checkProxy(request *http.Request, proxies []netip.Prefix) error {
	connection, _ := netip.ParseAddrPort(request.RemoteAddr)
	peer := connection.Addr().Unmap()
	isTrusted := iplore.IsProxy(peer, proxies)
	isForwarded := len(request.Header.Values("X-Forwarded-For")) > 0

	if isTrusted && !isForwarded {
		return errors.New("the proxy did not send X-Forwarded-For")
	}
	if !isTrusted && isForwarded && (peer.IsPrivate() || peer.IsLoopback()) {
		return fmt.Errorf("the proxy %s is not in -trusted", peer)
	}
	return nil
}

func judge(
	request *http.Request, guard *iplore.Guard, proxies []netip.Prefix,
) (int, iplore.Info) {
	rules, err := parseRules(request.URL.RawQuery)
	err = errors.Join(err, guard.Check(rules), checkProxy(request, proxies))
	if err != nil {
		log.Printf("wrong configuration, blocking: %q", err.Error())
		return http.StatusBadRequest, iplore.Info{}
	}

	address := iplore.ClientAddress(request, proxies)
	info, err := guard.Inspect(address)
	if errors.Is(err, iplore.ErrAddress) {
		return http.StatusForbidden, info
	}
	if err != nil {
		log.Printf("lookup of %s failed, blocking: %v", address, err)
		return http.StatusInternalServerError, info
	}

	rule := rules.BlockedBy(info)
	if rule == "" {
		return http.StatusNoContent, info
	}
	if rules.DryRun {
		log.Printf("dry run: %s would block %s", rule, address)
		return http.StatusNoContent, info
	}
	return http.StatusForbidden, info
}

func handler(guard *iplore.Guard, proxies []netip.Prefix) http.Handler {
	return http.HandlerFunc(func(writer http.ResponseWriter, request *http.Request) {
		if request.Method != http.MethodGet && request.Method != http.MethodHead {
			writer.Header().Set("Allow", "GET, HEAD")
			writer.WriteHeader(http.StatusMethodNotAllowed)
			return
		}
		status, info := judge(request, guard, proxies)
		info.Apply(writer.Header())
		writer.WriteHeader(status)
	})
}

func main() {
	file := flag.String("file", "", "iplore database")
	update := flag.Bool("update", false, "download the database and keep it fresh")
	listen := flag.String("listen", "127.0.0.1:8080", "listen address")
	trusted := flag.String("trusted", "127.0.0.0/8,::1/128", "proxy CIDRs")
	flag.Parse()

	proxies, err := parseProxies(*trusted)
	if err != nil {
		log.Fatal(err)
	}
	guard, err := iplore.NewGuard(context.Background(), *file, *update)
	if err != nil {
		log.Fatal(err)
	}
	server := &http.Server{
		Addr:              *listen,
		Handler:           handler(guard, proxies),
		ReadHeaderTimeout: 2 * time.Second,
		ReadTimeout:       5 * time.Second,
		WriteTimeout:      5 * time.Second,
		IdleTimeout:       2 * time.Minute,
	}
	log.Fatal(server.ListenAndServe())
}
