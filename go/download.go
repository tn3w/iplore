// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

package iplore

import (
	"context"
	"errors"
	"io"
	"net/http"
	"net/url"
	"os"
	"time"
)

// Download fetches a file of [Client.Downloads] if it is missing at the path or older,
// and tells whether it did. If the server fails, the file comes from the releases on
// GitHub. The Timeout of HTTP does not apply, only the context.
func (c *Client) Download(ctx context.Context, name, path string) (bool, error) {
	file := "/" + url.PathEscape(name)
	isNew, err := c.fetch(ctx, c.BaseURL+"/downloads"+file, path)

	var failure *Error
	if c.MirrorURL == "" || !errors.As(err, &failure) {
		return isNew, err
	}
	if isNew, mirrorErr := c.fetch(ctx, c.MirrorURL+file, path); mirrorErr == nil {
		return isNew, nil
	}
	return false, err
}

func (c *Client) fetch(ctx context.Context, address, path string) (bool, error) {
	var since string
	if present, err := os.Stat(path); err == nil {
		since = present.ModTime().UTC().Format(http.TimeFormat)
	}

	part := path + ".part"
	defer os.Remove(part)
	err := c.retried(ctx, func() error { return c.save(ctx, address, since, part) })

	var failure *Error
	if errors.As(err, &failure) && failure.Status == http.StatusNotModified {
		return false, nil
	}
	if err != nil {
		return false, err
	}
	return true, os.Rename(part, path)
}

func (c *Client) save(ctx context.Context, address, since, path string) error {
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, address, nil)
	if err != nil {
		return err
	}
	request.Header.Set("User-Agent", userAgent)
	if since != "" {
		request.Header.Set("If-Modified-Since", since)
	}

	patient := *c.HTTP
	patient.Timeout = 0
	response, err := patient.Do(request)
	if err != nil {
		return networkError(ctx, err)
	}
	defer response.Body.Close()
	if response.StatusCode != http.StatusOK {
		return apiError(response, nil)
	}
	return write(ctx, response, path)
}

func write(ctx context.Context, response *http.Response, path string) error {
	file, err := os.Create(path)
	if err != nil {
		return err
	}
	if _, err := io.Copy(file, response.Body); err != nil {
		file.Close()
		return networkError(ctx, err)
	}
	if err := file.Close(); err != nil {
		return err
	}

	modified, err := http.ParseTime(response.Header.Get("Last-Modified"))
	if err != nil {
		return nil
	}
	return os.Chtimes(path, time.Now(), modified)
}
