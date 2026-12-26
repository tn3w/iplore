// Copyright the iplore contributors
// SPDX-License-Identifier: MIT

package iplore

import "net/netip"

type reservation struct {
	prefix  netip.Prefix
	special Special
}

var reservations = []reservation{
	reserved("255.255.255.255/32", "broadcast", "RFC 919", false),
	reserved("0.0.0.0/8", "this_network", "RFC 791", false),
	reserved("10.0.0.0/8", "private", "RFC 1918", false),
	reserved("100.64.0.0/10", "carrier_nat", "RFC 6598", false),
	reserved("127.0.0.0/8", "loopback", "RFC 1122", false),
	reserved("169.254.0.0/16", "link_local", "RFC 3927", false),
	reserved("172.16.0.0/12", "private", "RFC 1918", false),
	reserved("192.0.0.0/29", "service_continuity", "RFC 7335", false),
	reserved("192.0.0.8/32", "dummy", "RFC 7600", false),
	reserved("192.0.0.9/32", "port_control", "RFC 7723", true),
	reserved("192.0.0.10/32", "turn_relay", "RFC 8155", true),
	reserved("192.0.0.170/31", "nat64_discovery", "RFC 7050", false),
	reserved("192.0.0.0/24", "protocol", "RFC 6890", false),
	reserved("192.0.2.0/24", "documentation", "RFC 5737", false),
	reserved("192.31.196.0/24", "as112", "RFC 7535", true),
	reserved("192.52.193.0/24", "multicast_tunnel", "RFC 7450", true),
	reserved("192.88.99.0/24", "6to4_relay", "RFC 7526", false),
	reserved("192.168.0.0/16", "private", "RFC 1918", false),
	reserved("192.175.48.0/24", "as112", "RFC 7534", true),
	reserved("198.18.0.0/15", "benchmarking", "RFC 2544", false),
	reserved("198.51.100.0/24", "documentation", "RFC 5737", false),
	reserved("203.0.113.0/24", "documentation", "RFC 5737", false),
	reserved("233.252.0.0/24", "documentation", "RFC 6676", false),
	reserved("224.0.0.0/4", "multicast", "RFC 5771", false),
	reserved("240.0.0.0/4", "reserved", "RFC 1112", false),
	reserved("::/128", "this_network", "RFC 4291", false),
	reserved("::1/128", "loopback", "RFC 4291", false),
	reserved("64:ff9b::/96", "nat64", "RFC 6052", true),
	reserved("64:ff9b:1::/48", "private", "RFC 8215", false),
	reserved("100::/64", "discard", "RFC 6666", false),
	reserved("100:0:0:1::/64", "dummy", "RFC 9780", false),
	reserved("2001::/32", "teredo", "RFC 4380", false),
	reserved("2001:1::1/128", "port_control", "RFC 7723", true),
	reserved("2001:1::2/128", "turn_relay", "RFC 8155", true),
	reserved("2001:1::3/128", "service_registration", "RFC 9665", true),
	reserved("2001:2::/48", "benchmarking", "RFC 5180", false),
	reserved("2001:3::/32", "multicast_tunnel", "RFC 7450", true),
	reserved("2001:4:112::/48", "as112", "RFC 7535", true),
	reserved("2001:10::/28", "orchid", "RFC 4843", false),
	reserved("2001:20::/28", "orchid", "RFC 7343", true),
	reserved("2001:30::/28", "drone_id", "RFC 9374", true),
	reserved("2001::/23", "protocol", "RFC 2928", false),
	reserved("2001:db8::/32", "documentation", "RFC 3849", false),
	reserved("2002::/16", "6to4", "RFC 3056", false),
	reserved("2620:4f:8000::/48", "as112", "RFC 7534", true),
	reserved("3fff::/20", "documentation", "RFC 9637", false),
	reserved("5f00::/16", "protocol", "RFC 9602", false),
	reserved("fc00::/7", "private", "RFC 4193", false),
	reserved("fe80::/10", "link_local", "RFC 4291", false),
	reserved("fec0::/10", "private", "RFC 3879", false),
	reserved("ff00::/8", "multicast", "RFC 4291", false),
}

func reserved(network, kind, reference string, reachable bool) reservation {
	special := Special{kind, network, reference, reachable}
	return reservation{netip.MustParsePrefix(network), special}
}

func specialOf(address netip.Addr) Special {
	for _, reservation := range reservations {
		if reservation.prefix.Contains(address) {
			return reservation.special
		}
	}
	return Special{}
}
