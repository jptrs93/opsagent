package webuihandler

import (
	"errors"
	"reflect"
	"testing"

	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
)

func TestPasskeyOriginsIncludesExtraOrigins(t *testing.T) {
	orig := ainit.StaticConfig
	defer func() { ainit.StaticConfig = orig }()
	ainit.StaticConfig.PasskeyExtraOrigins = []string{"https://primary.opendeploy.test:8443", ""}

	h := &Handler{
		SystemConfig: &systemconfig.Service{},
		Config: settingsFunc(apigen.ClusterSettings{
			HttpWeb: apigen.HttpWebSettings{Enabled: systemconfig.BoolLiteral(false)},
			HttpsWeb: apigen.HttpsWebSettings{
				Enabled:   systemconfig.BoolLiteral(true),
				AcmeHosts: systemconfig.StringLiteral("primary.opendeploy.test"),
			},
		}),
	}

	got, err := h.passkeyOrigins()
	if err != nil {
		t.Fatalf("passkeyOrigins err = %v", err)
	}
	want := []string{"https://primary.opendeploy.test", "https://primary.opendeploy.test:8443"}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("passkeyOrigins = %#v, want %#v", got, want)
	}
}

func TestPasskeyRPAndOriginsFollowListenPortsAndSchemes(t *testing.T) {
	orig := ainit.StaticConfig
	defer func() { ainit.StaticConfig = orig }()
	ainit.StaticConfig.PasskeyExtraOrigins = nil

	cases := []struct {
		name        string
		cfg         apigen.ClusterSettings
		wantRPID    string
		wantOrigins []string
	}{
		{
			name: "http only on a non-default port defaults to localhost",
			cfg: apigen.ClusterSettings{
				HttpWeb:  apigen.HttpWebSettings{Enabled: systemconfig.BoolLiteral(true), Listen: systemconfig.StringLiteral("127.0.0.1:9090")},
				HttpsWeb: apigen.HttpsWebSettings{Enabled: systemconfig.BoolLiteral(false)},
			},
			wantRPID:    "localhost",
			wantOrigins: []string{"http://localhost:9090", "http://localhost:5173"},
		},
		{
			name: "http only keeps the localhost RP id even with a placeholder hostname",
			cfg: apigen.ClusterSettings{
				HttpWeb:  apigen.HttpWebSettings{Enabled: systemconfig.BoolLiteral(true), Listen: systemconfig.StringLiteral(":8080")},
				HttpsWeb: apigen.HttpsWebSettings{Enabled: systemconfig.BoolLiteral(false), AcmeHosts: systemconfig.StringLiteral("opendeploy.example.com")},
			},
			wantRPID:    "localhost",
			wantOrigins: []string{"http://opendeploy.example.com:8080", "http://localhost:8080", "http://localhost:5173"},
		},
		{
			name: "self-managed https on 8443 with a hostname",
			cfg: apigen.ClusterSettings{
				HttpsWeb: apigen.HttpsWebSettings{Enabled: systemconfig.BoolLiteral(true), Listen: systemconfig.StringLiteral(":8443"), AcmeHosts: systemconfig.StringLiteral("opendeploy.local, localhost")},
			},
			wantRPID:    "opendeploy.local",
			wantOrigins: []string{"https://opendeploy.local:8443", "https://localhost:8443"},
		},
		{
			name: "an address-only host list falls back to localhost as RP id",
			cfg: apigen.ClusterSettings{
				HttpsWeb: apigen.HttpsWebSettings{Enabled: systemconfig.BoolLiteral(true), Listen: systemconfig.StringLiteral(":443"), AcmeHosts: systemconfig.StringLiteral("192.168.1.20")},
			},
			wantRPID:    "localhost",
			wantOrigins: []string{"https://192.168.1.20"},
		},
		{
			name: "both listeners enabled yields both schemes per host",
			cfg: apigen.ClusterSettings{
				HttpWeb:  apigen.HttpWebSettings{Enabled: systemconfig.BoolLiteral(true), Listen: systemconfig.StringLiteral(":8080")},
				HttpsWeb: apigen.HttpsWebSettings{Enabled: systemconfig.BoolLiteral(true), Listen: systemconfig.StringLiteral(":443"), AcmeHosts: systemconfig.StringLiteral("example.test")},
			},
			wantRPID:    "example.test",
			wantOrigins: []string{"https://example.test", "http://example.test:8080"},
		},
	}
	for _, tc := range cases {
		t.Run(tc.name, func(t *testing.T) {
			cfg := tc.cfg
			h := &Handler{SystemConfig: &systemconfig.Service{}, Config: settingsFunc(cfg)}
			rpID, err := h.passkeyRPID()
			if err != nil || rpID != tc.wantRPID {
				t.Fatalf("passkeyRPID = %q, %v; want %q", rpID, err, tc.wantRPID)
			}
			got, err := h.passkeyOrigins()
			if err != nil || !reflect.DeepEqual(got, tc.wantOrigins) {
				t.Fatalf("passkeyOrigins = %#v, %v; want %#v", got, err, tc.wantOrigins)
			}
		})
	}
}

func settingsFunc(cfg apigen.ClusterSettings) func() *apigen.ClusterSettings {
	return func() *apigen.ClusterSettings { return &cfg }
}

func TestIncompletePasskeyRegistrationLeavesLinksOpen(t *testing.T) {
	h, _, admin, _ := newEnrolHandler(t)
	setRequirePasskey(t, h, true)
	h.Config = settingsFunc(apigen.ClusterSettings{
		HttpWeb:  apigen.HttpWebSettings{Enabled: systemconfig.BoolLiteral(true), Listen: systemconfig.StringLiteral(":8080")},
		HttpsWeb: apigen.HttpsWebSettings{Enabled: systemconfig.BoolLiteral(false)},
	})
	if err := h.initPasskeyService(); err != nil {
		t.Fatal(err)
	}

	invite := h.mustInvite(t, admin, apigen.UserInviteCreateRequest{MaxUses: 1})
	recovery, err := h.PostV1UserRecoveriesCreate(admin, &apigen.UserRecoveryCreateRequest{UserID: 1})
	if err != nil {
		t.Fatal(err)
	}
	for _, link := range []apigen.LinkPasskeyStartRequest{
		{Token: invite.Token, Name: "new-user"},
		{Token: recovery.Token},
	} {
		submit := func(passkey apigen.Maybe[apigen.WebAuthNFinishRequest]) error {
			if link.Token == invite.Token {
				_, err := h.PostV1AuthInviteAccept(bg(), &apigen.InviteAcceptRequest{Token: link.Token, Name: link.Name, Passkey: passkey})
				return err
			}
			_, err := h.PostV1AuthRecoveryRedeem(bg(), &apigen.RecoveryRedeemRequest{Token: link.Token, Passkey: passkey})
			return err
		}
		if err := submit(apigen.Maybe[apigen.WebAuthNFinishRequest]{}); !errors.Is(err, registrationRequired) {
			t.Fatalf("missing registration: %v", err)
		}
		// The browser can cancel the first prompt and start again.
		if _, err := h.PostV1AuthLinkPasskeyStart(bg(), &link); err != nil {
			t.Fatal(err)
		}
		start, err := h.PostV1AuthLinkPasskeyStart(bg(), &link)
		if err != nil {
			t.Fatal(err)
		}
		if err := submit(apigen.Some(apigen.WebAuthNFinishRequest{SessionID: start.SessionID, CredentialJson: []byte("{}")})); !errors.Is(err, invalidRegistration) {
			t.Fatalf("malformed registration: %v", err)
		}
		if _, err := h.PostV1AuthLinkInfo(bg(), &apigen.LinkInfoRequest{Token: link.Token}); err != nil {
			t.Fatalf("link no longer available: %v", err)
		}
	}
}
