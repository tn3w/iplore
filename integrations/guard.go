// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

// Package iplore holds what the Caddy plugin and iplore-server share: the rules, the
// address of the visitor and a database that stays fresh.
package iplore

import (
	"context"
	"errors"
	"fmt"
	"io/fs"
	"log"
	"net/http"
	"net/netip"
	"os"
	"path/filepath"
	"slices"
	"strconv"
	"strings"
	"sync"
	"time"
	"unicode"

	online "github.com/tn3w/iplore/go"
)

const (
	headerPrefix   = "X-Iplore-"
	headerLimit    = 128
	reloadInterval = 5 * time.Second
	updateInterval = 6 * time.Hour
	updateTimeout  = 10 * time.Minute
)

var client = online.New()

// Info is what the rules and the X-Iplore headers need to know about an address. What
// is not known is zero.
type Info struct {
	Country  string
	ASN      uint64
	Category string
	Risk     float64
	Service  string
	Provider string
}

// Guard answers from a database file and reads it again when it changes.
type Guard struct {
	file     string
	mutex    sync.Mutex
	reader   *Reader
	modified time.Time
	checked  time.Time
	failure  string
}

// NewGuard opens the database file. With update it downloads a missing file first and
// then looks for a newer one every 6 hours until the context ends.
func NewGuard(ctx context.Context, file string, update bool) (*Guard, error) {
	if file == "" {
		return nil, errors.New("database file missing")
	}
	guard := &Guard{file: file}

	_, err := os.Stat(file)
	if update && errors.Is(err, fs.ErrNotExist) {
		err = guard.update(ctx)
	}
	if err != nil {
		return nil, err
	}

	if err := guard.reload(); err != nil {
		return nil, err
	}
	if update {
		go guard.keepUpdated(ctx)
	}
	return guard, nil
}

func (g *Guard) update(ctx context.Context) error {
	ctx, cancel := context.WithTimeout(ctx, updateTimeout)
	defer cancel()
	if _, err := client.Download(ctx, filepath.Base(g.file), g.file); err != nil {
		return fmt.Errorf("download of %s: %w", g.file, err)
	}
	return nil
}

func (g *Guard) keepUpdated(ctx context.Context) {
	for ctx.Err() == nil {
		if err := g.update(ctx); err != nil && ctx.Err() == nil {
			log.Printf("iplore: keeping previous database: %v", err)
		}

		select {
		case <-ctx.Done():
		case <-time.After(updateInterval):
		}
	}
}

func (g *Guard) reload() error {
	stat, err := os.Stat(g.file)
	if err != nil {
		return err
	}
	if g.reader != nil && stat.ModTime().Equal(g.modified) {
		return nil
	}
	reader, err := Open(g.file)
	if err != nil {
		return err
	}
	g.reader = reader
	g.modified = stat.ModTime()
	return nil
}

func (g *Guard) current() *Reader {
	g.mutex.Lock()
	defer g.mutex.Unlock()
	if time.Since(g.checked) <= reloadInterval {
		return g.reader
	}
	g.checked = time.Now()
	g.report(g.reload())
	return g.reader
}

func (g *Guard) report(err error) {
	if err == nil {
		g.failure = ""
		return
	}
	if err.Error() != g.failure {
		log.Printf("iplore: keeping previous database: %v", err)
	}
	g.failure = err.Error()
}

// Inspect looks up an address. Reserved addresses such as 10.0.0.1 are not in the
// database, so no rule matches them.
func (g *Guard) Inspect(address string) (Info, error) {
	values, err := g.current().Lookup(address)
	if err != nil {
		return Info{}, err
	}
	asn, _ := values["network.asn"].(float64)
	risk, _ := values["abuse.risk"].(float64)
	return Info{
		Country:  text(values["place.country.code"]),
		ASN:      uint64(asn),
		Category: text(values["network.operator.category"]),
		Risk:     risk,
		Service:  text(values["abuse.service"]),
		Provider: text(values["abuse.provider"]),
	}, nil
}

func text(value any) string {
	result, _ := value.(string)
	return result
}

// Check finds mistakes in rules, also values and fields that this database lacks, since
// such a rule would never match.
func (g *Guard) Check(rules Rules) error {
	if !(rules.BlockRisk >= 0 && rules.BlockRisk <= 1) {
		return fmt.Errorf("block_risk %v must be in (0, 1]", rules.BlockRisk)
	}

	fields := g.current().plans[0].leaves
	if _, found := fields["abuse.risk"]; rules.BlockRisk > 0 && !found {
		return fmt.Errorf("block_risk: %s has no abuse.risk", g.file)
	}
	for name, list := range rules.lists() {
		if len(*list.values) == 0 {
			continue
		}
		field, found := fields[list.field]
		if !found {
			return fmt.Errorf("%s: %s has no %s", name, g.file, list.field)
		}
		if err := checkValues(name, *list.values, field.vocabulary); err != nil {
			return err
		}
	}
	return nil
}

// StripHeaders removes X-Iplore headers that a visitor sent, also those with
// underscores, which many applications read as the same name.
func StripHeaders(header http.Header) {
	for name := range header {
		normalized := http.CanonicalHeaderKey(strings.ReplaceAll(name, "_", "-"))
		if strings.HasPrefix(normalized, headerPrefix) {
			delete(header, name)
		}
	}
}

// Apply sets the X-Iplore headers of all known values.
func (i Info) Apply(header http.Header) {
	for name, value := range i.headers() {
		if value = sanitize(value); value != "" {
			header.Set(headerPrefix+name, value)
		}
	}
}

func (i Info) headers() map[string]string {
	headers := map[string]string{
		"Country":  i.Country,
		"Category": i.Category,
		"Service":  i.Service,
		"Provider": i.Provider,
	}
	if i.ASN > 0 {
		headers["Asn"] = strconv.FormatUint(i.ASN, 10)
	}
	if i.Risk > 0 {
		headers["Risk"] = strconv.FormatFloat(i.Risk, 'f', -1, 64)
	}
	return headers
}

func sanitize(value string) string {
	value = strings.Map(func(character rune) rune {
		if unicode.IsControl(character) {
			return -1
		}
		return character
	}, value)
	if len(value) > headerLimit {
		value = strings.ToValidUTF8(value[:headerLimit], "")
	}
	return value
}

// ClientAddress returns the last address in X-Forwarded-For that is not a trusted proxy,
// or the address of the connection if that is not a trusted proxy itself. It returns ""
// if a proxy sent something unreadable.
func ClientAddress(request *http.Request, proxies []netip.Prefix) string {
	peer := parseAddress(request.RemoteAddr)
	if !peer.IsValid() {
		return ""
	}
	lines := request.Header.Values("X-Forwarded-For")
	if !IsProxy(peer, proxies) || len(lines) == 0 {
		return peer.String()
	}
	hops := strings.Split(strings.Join(lines, ","), ",")
	for _, text := range slices.Backward(hops) {
		hop := parseAddress(strings.TrimSpace(text))
		if !hop.IsValid() {
			return ""
		}
		if !IsProxy(hop, proxies) {
			return hop.String()
		}
	}
	return peer.String()
}

// IsProxy tells whether an address is in one of the networks.
func IsProxy(address netip.Addr, proxies []netip.Prefix) bool {
	return slices.ContainsFunc(proxies, func(network netip.Prefix) bool {
		return network.Contains(address)
	})
}
