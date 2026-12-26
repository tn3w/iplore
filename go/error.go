// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

package iplore

import (
	"fmt"
	"strconv"
	"time"
)

// Error is returned for every failed request of a [Client], unless the context ended
// it or the BaseURL is invalid.
type Error struct {
	Status  int    // HTTP status, 0 when the server could not be reached
	Code    string // like "unknown" or "invalid_address"
	Message string

	retryAfter string
	cause      error
}

func (e *Error) Error() string {
	return fmt.Sprintf("iplore: %s: %s", e.Code, e.Message)
}

func (e *Error) Unwrap() error { return e.cause }

func (e *Error) isTemporary() bool {
	return e.Status == 0 || e.Status == 429 || e.Status >= 502
}

func (e *Error) delay(attempt int) time.Duration {
	seconds, err := strconv.Atoi(e.retryAfter)
	if err != nil {
		seconds = 1 << min(attempt, 5)
	}
	return time.Duration(min(max(seconds, 0), 30)) * time.Second
}
