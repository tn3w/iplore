// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

// Package caddyiplore is a Caddy plugin that blocks visitors by facts about their
// address.
package caddyiplore

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"net/http"
	"net/netip"

	"github.com/caddyserver/caddy/v2"
	"github.com/caddyserver/caddy/v2/caddyconfig/caddyfile"
	"github.com/caddyserver/caddy/v2/caddyconfig/httpcaddyfile"
	"github.com/caddyserver/caddy/v2/modules/caddyhttp"

	iplore "github.com/tn3w/iplore/integrations"
)

func init() {
	caddy.RegisterModule(Handler{})
	httpcaddyfile.RegisterHandlerDirective("iplore", parseCaddyfile)
	httpcaddyfile.RegisterDirectiveOrder("iplore", httpcaddyfile.Before, "header")
}

var guards = caddy.NewUsagePool()

type source struct {
	File   string `json:"file"`
	Update bool   `json:"update,omitempty"`
}

type sharedGuard struct {
	*iplore.Guard
	stop context.CancelFunc
}

func (g sharedGuard) Destruct() error {
	g.stop()
	return nil
}

func (s source) open() (caddy.Destructor, error) {
	ctx, stop := context.WithCancel(context.Background())
	guard, err := iplore.NewGuard(ctx, s.File, s.Update)
	if err != nil {
		stop()
		return nil, err
	}
	return sharedGuard{guard, stop}, nil
}

// Handler is the iplore directive. Directives with the same file share one database.
type Handler struct {
	source
	iplore.Rules
	TrustedProxies []string `json:"trusted_proxies,omitempty"`

	guard   *iplore.Guard
	proxies []netip.Prefix
	logger  *slog.Logger
}

// CaddyModule tells Caddy the name of the plugin.
func (Handler) CaddyModule() caddy.ModuleInfo {
	return caddy.ModuleInfo{
		ID:  "http.handlers.iplore",
		New: func() caddy.Module { return new(Handler) },
	}
}

// Provision checks the rules and opens the database.
func (h *Handler) Provision(ctx caddy.Context) error {
	h.logger = ctx.Slogger()
	for _, item := range h.TrustedProxies {
		network, err := netip.ParsePrefix(item)
		if err != nil {
			return err
		}
		h.proxies = append(h.proxies, network)
	}

	shared, _, err := guards.LoadOrNew(h.source, h.source.open)
	if err != nil {
		return err
	}
	h.guard = shared.(sharedGuard).Guard
	return h.guard.Check(h.Rules)
}

// Cleanup closes the database if no other directive uses it.
func (h *Handler) Cleanup() error {
	if h.guard == nil {
		return nil
	}
	_, err := guards.Delete(h.source)
	return err
}

func (h *Handler) clientAddress(request *http.Request) string {
	client := caddyhttp.GetVar(request.Context(), caddyhttp.ClientIPVarKey)
	address, isKnown := client.(string)
	if isKnown && len(h.proxies) == 0 {
		return address
	}
	return iplore.ClientAddress(request, h.proxies)
}

func (h *Handler) ServeHTTP(
	writer http.ResponseWriter, request *http.Request, next caddyhttp.Handler,
) error {
	iplore.StripHeaders(request.Header)

	address := h.clientAddress(request)
	info, err := h.guard.Inspect(address)
	if errors.Is(err, iplore.ErrAddress) {
		return caddyhttp.Error(http.StatusForbidden, err)
	}
	if err != nil {
		return caddyhttp.Error(http.StatusInternalServerError, err)
	}
	info.Apply(request.Header)

	rule := h.BlockedBy(info)
	if rule != "" && !h.DryRun {
		return caddyhttp.Error(http.StatusForbidden, fmt.Errorf("blocked by %s", rule))
	}
	if rule != "" {
		h.logger.Info("dry run: would block", "rule", rule, "address", address)
	}
	return next.ServeHTTP(writer, request)
}

func (h *Handler) parseOption(option string, values []string) error {
	switch option {
	case "trusted_proxies":
		h.TrustedProxies = values
		return requireValues(option, len(values) > 0)
	case "update":
		h.Update = true
		return requireValues(option, len(values) == 0)
	case "dry_run":
		h.DryRun = true
		return requireValues(option, len(values) == 0)
	}
	return h.Set(option, values...)
}

func requireValues(option string, isValid bool) error {
	if isValid {
		return nil
	}
	return fmt.Errorf("wrong number of values for %s", option)
}

// UnmarshalCaddyfile reads the directive from a Caddyfile.
func (h *Handler) UnmarshalCaddyfile(dispenser *caddyfile.Dispenser) error {
	dispenser.Next()
	if !dispenser.Args(&h.File) || dispenser.NextArg() {
		return dispenser.ArgErr()
	}
	seen := map[string]bool{}
	for dispenser.NextBlock(0) {
		option := dispenser.Val()
		if seen[option] {
			return dispenser.Errf("duplicate option %q", option)
		}
		seen[option] = true
		if err := h.parseOption(option, dispenser.RemainingArgs()); err != nil {
			return dispenser.WrapErr(err)
		}
	}
	return nil
}

func parseCaddyfile(helper httpcaddyfile.Helper) (caddyhttp.MiddlewareHandler, error) {
	handler := new(Handler)
	err := handler.UnmarshalCaddyfile(helper.Dispenser)
	return handler, err
}
