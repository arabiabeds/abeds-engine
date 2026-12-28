package partnerhooks

import (
	"context"
	"errors"
	"net"
	"strings"
)

// ParityNames is a made-up name service, so that a recording asks no real one.
type ParityNames map[string][]string

func (n ParityNames) LookupIPAddr(_ context.Context, host string) ([]net.IPAddr, error) {
	texts, ok := n[strings.ToLower(host)]
	if !ok {
		return nil, errors.New("no such host")
	}
	out := []net.IPAddr{}
	for _, text := range texts {
		out = append(out, net.IPAddr{IP: net.ParseIP(text)})
	}
	return out, nil
}

// ParityResolver replaces the name service of a subscription. Sending still uses the real one, so a
// recording only sends to addresses that are refused.
func (s *Service) ParityResolver(r Resolver) { s.resolver = r }
