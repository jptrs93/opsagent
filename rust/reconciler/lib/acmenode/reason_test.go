package acmenode

import (
	"context"
	"errors"
	"fmt"
	"net"
	"net/http"
	"net/url"
	"syscall"
	"testing"

	"golang.org/x/crypto/acme"
)

func TestTheReasonOfARequestToTheCAThatFailed(t *testing.T) {
	problem := func(status int, kind string) *acme.Error {
		return &acme.Error{StatusCode: status, ProblemType: "urn:ietf:params:acme:error:" + kind, Detail: "detail of the CA"}
	}
	refused := &net.OpError{Op: "dial", Net: "tcp", Err: &net.DNSError{Err: "no such host", Name: "acme-v02.api.letsencrypt.org", IsNotFound: true}}
	for _, tc := range []struct {
		name string
		err  error
		want Reason
	}{
		{"rate limited", fmt.Errorf("opening the order: %w", problem(http.StatusTooManyRequests, "rateLimited")), RateLimited},
		{"rate limited at registration", fmt.Errorf("registering the ACME account: %w", problem(http.StatusTooManyRequests, "rateLimited")), RateLimited},
		{"identifier rejected", fmt.Errorf("opening the order: %w", problem(http.StatusBadRequest, "rejectedIdentifier")), OrderRefused},
		{"unauthorized", fmt.Errorf("asking the CA to validate: %w", problem(http.StatusForbidden, "unauthorized")), OrderRefused},
		{"CAA forbids", fmt.Errorf("finalising the order: %w", problem(http.StatusForbidden, "caa")), OrderRefused},
		{"the order became invalid", fmt.Errorf("finalising the order: %w", &acme.OrderError{OrderURL: "https://ca.test/order/1", Status: acme.StatusInvalid, Problem: problem(http.StatusForbidden, "unauthorized")}), OrderRefused},
		{"the CA fails", fmt.Errorf("opening the order: %w", problem(http.StatusServiceUnavailable, "serverInternal")), CaUnreachable},
		{"no route", fmt.Errorf("opening the order: %w", &url.Error{Op: "Post", URL: "https://ca.test/new-order", Err: refused}), CaUnreachable},
		{"connection refused", fmt.Errorf("reading the authorisation: %w", &url.Error{Op: "Get", URL: "https://ca.test/authz/1", Err: &net.OpError{Op: "dial", Err: syscall.ECONNREFUSED}}), CaUnreachable},
		{"timed out", fmt.Errorf("registering the ACME account: %w", &url.Error{Op: "Get", URL: "https://ca.test/directory", Err: context.DeadlineExceeded}), CaUnreachable},
		{"validation failed", fmt.Errorf("validation: %w", &acme.AuthorizationError{URI: "https://ca.test/authz/1", Identifier: "app.example.com", Errors: []error{problem(http.StatusBadRequest, "connection")}}), ValidationFailed},
		{"validation failed on DNS", fmt.Errorf("validation: %w", &acme.AuthorizationError{Identifier: "app.example.com", Errors: []error{problem(http.StatusBadRequest, "dns")}}), ValidationFailed},
		{"an error of the node", errors.New("acme: unsupported key type"), Unknown},
	} {
		if got := caReason(tc.err); got != tc.want {
			t.Errorf("%s: the reason of %v is %s, want %s", tc.name, tc.err, got, tc.want)
		}
	}
}

func TestAReasonIsNamedAsInTheSpecification(t *testing.T) {
	names := []string{"Unknown", "HostnameUnclaimed", "PublisherChanged", "DeadlineExceeded", "InitiatorDisconnected", "OrderLost", "CaUnreachable", "RateLimited", "OrderRefused", "ChallengeNotOffered", "ValidationFailed"}
	for i, name := range names {
		if got := Reason(i + 1).String(); got != name {
			t.Errorf("reason %d is named %s, want %s", i+1, got, name)
		}
	}
	if ValidationFailed != 11 || OrderLost != 6 {
		t.Fatal("the values of the reasons moved")
	}
}
