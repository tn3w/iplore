// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

package guard

import (
	"net/http"
	"net/netip"
	"sync"
	"time"
)

type Guard struct {
	Most   int
	Window time.Duration

	mutex    sync.Mutex
	started  time.Time
	failures map[netip.Prefix]int
}

type recorder struct {
	http.ResponseWriter
	status int
}

func (r *recorder) WriteHeader(status int) {
	r.status = status
	r.ResponseWriter.WriteHeader(status)
}

func (r *recorder) Unwrap() http.ResponseWriter { return r.ResponseWriter }

func network(remote string) netip.Prefix {
	client, err := netip.ParseAddrPort(remote)
	if err != nil {
		return netip.Prefix{}
	}
	address, bits := client.Addr().Unmap(), 48
	if address.Is4() {
		bits = 24
	}
	prefix, _ := address.Prefix(bits)
	return prefix
}

func (g *Guard) count(network netip.Prefix, added int) int {
	g.mutex.Lock()
	defer g.mutex.Unlock()

	if g.failures == nil || time.Since(g.started) > g.Window {
		g.started, g.failures = time.Now(), map[netip.Prefix]int{}
	}
	if added > 0 {
		g.failures[network] += added
	}
	return g.failures[network]
}

func (g *Guard) Wrap(next http.Handler) http.Handler {
	return http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		client := network(r.RemoteAddr)
		if g.count(client, 0) >= g.Most {
			http.Error(w, "too many failures", http.StatusTooManyRequests)
			return
		}

		recorded := &recorder{ResponseWriter: w, status: http.StatusOK}
		next.ServeHTTP(recorded, r)
		if recorded.status >= 400 && recorded.status < 500 {
			g.count(client, 1)
		}
	})
}
