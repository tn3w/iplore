// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

package iplore

import (
	"cmp"
	"context"
	"crypto/sha256"
	"encoding/hex"
	"errors"
	"io"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"strings"
	"time"
)

const (
	checksums     = "SHA256SUMS"
	longestAnswer = 1 << 20
)

// Download fetches a file of [Client.Downloads] if it is missing at the path, older or
// damaged, and tells whether it did. The file is only replaced by one with the right
// checksum. If the server fails, the file comes from the releases on GitHub. The Timeout
// of HTTP does not apply, only the context.
func (c *Client) Download(ctx context.Context, name, path string) (bool, error) {
	mirror := strings.TrimRight(c.MirrorURL, "/")
	isNew, err := c.fetch(ctx, []string{c.base() + "/downloads", mirror}, name, path)

	var failure *Error
	if mirror == "" || !errors.As(err, &failure) {
		return isNew, err
	}
	if isNew, mirrorErr := c.fetch(ctx, []string{mirror}, name, path); mirrorErr == nil {
		return isNew, nil
	}
	return false, err
}

func (c *Client) fetch(
	ctx context.Context, sources []string, name, path string,
) (isNew bool, err error) {
	err = c.retried(ctx, func() (err error) {
		isNew, err = c.replace(ctx, sources, name, path)
		return err
	})
	return isNew, err
}

func (c *Client) replace(
	ctx context.Context, sources []string, name, path string,
) (bool, error) {
	checksum, err := c.checksum(ctx, sources, name)
	if err != nil {
		return false, err
	}
	var since string
	if checksum != "" {
		if present, err := checksumOf(path); err == nil && present == checksum {
			return false, nil
		}
	} else if present, err := os.Stat(path); err == nil {
		since = present.ModTime().UTC().Format(http.TimeFormat)
	}

	part, err := os.CreateTemp(filepath.Dir(path), filepath.Base(path)+".*.part")
	if err != nil {
		return false, err
	}
	defer os.Remove(part.Name())
	defer part.Close()
	address := sources[0] + "/" + url.PathEscape(name)
	modified, err := c.save(ctx, address, since, checksum, part)

	var failure *Error
	if errors.As(err, &failure) && failure.Status == http.StatusNotModified {
		return false, nil
	}
	if err != nil {
		return false, err
	}
	if err := errors.Join(part.Chmod(0o644), part.Close()); err != nil {
		return false, err
	}
	if !modified.IsZero() {
		if err := os.Chtimes(part.Name(), time.Now(), modified); err != nil {
			return false, err
		}
	}
	return true, os.Rename(part.Name(), path)
}

// checksum finds what a file should have, or "" for one that the lists leave out, such as
// those that change every few minutes. The largest files are only in that of the mirror.
// Without any list nobody could tell a damaged file.
func (c *Client) checksum(
	ctx context.Context, sources []string, name string,
) (string, error) {
	var missing error
	hasList := false
	for _, source := range sources {
		if source == "" {
			continue
		}
		answer, err := c.send(ctx, http.MethodGet, source+"/"+checksums, "")
		var failure *Error
		if errors.As(err, &failure) && failure.Status == http.StatusNotFound {
			missing = &Error{
				Status: failure.Status, Code: "no_checksums", Message: "no list of checksums",
			}
			continue
		}
		if err != nil {
			return "", err
		}
		hasList = true
		for line := range strings.Lines(string(answer.body)) {
			if checksum, file, _ := strings.Cut(line, "  "); strings.TrimSpace(file) == name {
				return checksum, nil
			}
		}
	}
	if hasList {
		return "", nil
	}
	return "", missing
}

func checksumOf(path string) (string, error) {
	file, err := os.Open(path)
	if err != nil {
		return "", err
	}
	defer file.Close()
	hash := sha256.New()
	_, err = io.Copy(hash, file)
	return hex.EncodeToString(hash.Sum(nil)), err
}

func (c *Client) save(
	ctx context.Context, address, since, checksum string, file io.Writer,
) (modified time.Time, err error) {
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, address, nil)
	if err != nil {
		return modified, err
	}
	request.Header.Set("User-Agent", cmp.Or(c.UserAgent, userAgent))
	if since != "" {
		request.Header.Set("If-Modified-Since", since)
	}

	patient := *cmp.Or(c.HTTP, defaultHTTP)
	patient.Timeout = 0
	response, err := patient.Do(request)
	if err != nil {
		return modified, networkError(ctx, err)
	}
	defer response.Body.Close()
	if response.StatusCode != http.StatusOK {
		body, _ := io.ReadAll(io.LimitReader(response.Body, longestAnswer))
		return modified, apiError(response, body)
	}
	// a login page of a hotel or an error page is no file
	if strings.HasPrefix(response.Header.Get("Content-Type"), "text/html") {
		return modified, &Error{Code: "not_a_file", Message: "got a web page instead"}
	}

	hash := sha256.New()
	if _, err := io.Copy(io.MultiWriter(file, hash), response.Body); err != nil {
		return modified, networkError(ctx, err)
	}
	if checksum != "" && hex.EncodeToString(hash.Sum(nil)) != checksum {
		return modified, &Error{Code: "wrong_checksum", Message: "the file is damaged"}
	}
	modified, _ = http.ParseTime(response.Header.Get("Last-Modified"))
	return modified, nil
}
