// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

package guard

import (
	"net/http"
	"net/http/httptest"
	"testing"
	"time"
)

func TestFailuresBlockTheWholeNetwork(t *testing.T) {
	guard := &Guard{Most: 3, Window: time.Minute}
	handler := guard.Wrap(http.NotFoundHandler())
	ask := func(remote string) int {
		request := httptest.NewRequest("GET", "/", nil)
		request.RemoteAddr = remote
		answer := httptest.NewRecorder()
		handler.ServeHTTP(answer, request)
		return answer.Code
	}

	for _, step := range []struct {
		remote string
		status int
	}{
		{"192.0.2.1:1000", 404},
		{"192.0.2.2:1000", 404},
		{"[::ffff:192.0.2.3]:1000", 404},
		{"192.0.2.4:1000", 429},
		{"198.51.100.1:1000", 404},
		{"[2001:db8:1:1::1]:1000", 404},
		{"[2001:db8:1:2::1]:1000", 404},
		{"[2001:db8:1:3::1]:1000", 404},
		{"[2001:db8:1:4::1]:1000", 429},
		{"[2001:db8:2::1]:1000", 404},
	} {
		if status := ask(step.remote); status != step.status {
			t.Errorf("%s: got %d, want %d", step.remote, status, step.status)
		}
	}
}

func TestTheWindowEnds(t *testing.T) {
	guard := &Guard{Most: 1, Window: time.Millisecond}
	client := network("192.0.2.1:1")
	guard.count(client, 1)
	time.Sleep(5 * time.Millisecond)
	if guard.count(client, 0) != 0 {
		t.Error("failures outlive the window")
	}
}
