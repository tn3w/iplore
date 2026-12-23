package iplore

import (
	"context"
	"io"
	"net/http"
	"net/url"
	"os"
	"time"
)

// Download fetches a file of [Client.Downloads] if it is missing at the path or older,
// and tells whether it did. The Timeout of HTTP does not apply, only the context.
func (c *Client) Download(ctx context.Context, name, path string) (bool, error) {
	files, err := c.Downloads(ctx)
	if err != nil {
		return false, err
	}
	modified := time.Now()
	for _, file := range files {
		if file.Name == name {
			modified = time.Unix(file.Modified, 0)
		}
	}
	present, err := os.Stat(path)
	if err == nil && present.ModTime().Equal(modified) {
		return false, nil
	}

	part := path + ".part"
	defer os.Remove(part)
	if err := c.save(ctx, c.BaseURL+"/downloads/"+url.PathEscape(name), part); err != nil {
		return false, err
	}
	if err := os.Chtimes(part, modified, modified); err != nil {
		return false, err
	}
	return true, os.Rename(part, path)
}

func (c *Client) save(ctx context.Context, address, path string) error {
	request, err := http.NewRequestWithContext(ctx, http.MethodGet, address, nil)
	if err != nil {
		return err
	}
	request.Header.Set("User-Agent", userAgent)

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

	file, err := os.Create(path)
	if err != nil {
		return err
	}
	if _, err := io.Copy(file, response.Body); err != nil {
		file.Close()
		return networkError(ctx, err)
	}
	return file.Close()
}
