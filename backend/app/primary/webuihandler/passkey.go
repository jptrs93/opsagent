package webuihandler

import (
	"bytes"
	"encoding/json"
	"fmt"
	"net"
	"net/http"
	"slices"
	"strings"
	"time"

	"github.com/go-webauthn/webauthn/protocol"
	"github.com/go-webauthn/webauthn/webauthn"
	"github.com/jptrs93/goutil/authu"
	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/migration"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/users"
	"github.com/jptrs93/opsagent/backend/util/stringu"
)

const defaultSessionTokenTTL = 2 * 24 * time.Hour

func credentialIDMatcher(credentialID []byte) func(user *apigen.User) bool {
	return func(u *apigen.User) bool {
		if u.Status != apigen.UserStatus_USER_STATUS_ACTIVE {
			return false
		}
		for _, j := range u.Authentication.Credentials {
			if bytes.Equal(j.ID, credentialID) {
				return true
			}
		}
		return false
	}
}
func userIDMatcher(userWebAuthnID []byte) func(user *apigen.User) bool {
	return func(user *apigen.User) bool {
		return user.Status == apigen.UserStatus_USER_STATUS_ACTIVE && bytes.Equal(user.Authentication.WebAuthnID, userWebAuthnID)
	}
}

func (h *Handler) initPasskeyService() error {

	rpID, err := h.passkeyRPID()
	if err != nil {
		return err
	}
	origins, err := h.passkeyOrigins()
	if err != nil {
		return err
	}
	config := &webauthn.Config{
		RPDisplayName: "Opsagent",
		RPID:          rpID,
		RPOrigins:     origins,
		AuthenticatorSelection: protocol.AuthenticatorSelection{
			ResidentKey:      protocol.ResidentKeyRequirementRequired,
			UserVerification: protocol.VerificationRequired,
		},
		Timeouts: webauthn.TimeoutsConfig{
			Login:        webauthn.TimeoutConfig{Enforce: true, Timeout: 5 * time.Minute},
			Registration: webauthn.TimeoutConfig{Enforce: true, Timeout: 5 * time.Minute},
		},
	}
	service, err := authu.NewPasskeyService[*apigen.User](config, func(userID []byte, credential *webauthn.Credential) error {
		if !migration.ES256(credential) {
			return PasskeyAlgorithmErr
		}
		b, marshalErr := json.Marshal(credential)
		if marshalErr != nil {
			return marshalErr
		}
		return users.UpdateMatching(h.Store, userIDMatcher(userID), func(d *apigen.User) {
			users.SetCredential(d, credential.ID, b, time.Now())
		})
	}, func(userID []byte) (*apigen.User, error) {
		return users.Matching(h.Store.Queries(), userIDMatcher(userID))
	}, func(credentialID []byte) (*apigen.User, error) {
		return users.Matching(h.Store.Queries(), credentialIDMatcher(credentialID))
	})
	if err != nil {
		return err
	}
	h.linkPasskeys.verifier, err = webauthn.New(config)
	if err != nil {
		return err
	}
	h.linkPasskeys.pending = make(map[string]linkRegistration)
	h.PasskeyService = service
	return nil
}

// webUIHosts are the hostnames the Web UI is reached by: the configured
// hosts setting (which doubles as the ACME host list when ACME is on), or
// localhost when none is configured.
func (h *Handler) webUIHosts() []string {
	cfg := h.Config()
	hostsValue := h.SystemConfig.MustLoadStringSetting(cfg.HttpsWeb.AcmeHosts)
	var hosts []string
	for _, host := range stringu.ParseStringList(hostsValue) {
		if host = strings.TrimSpace(host); host != "" {
			hosts = append(hosts, host)
		}
	}
	if len(hosts) == 0 {
		return []string{"localhost"}
	}
	return hosts
}

// passkeyRPID is the first configured hostname that is a DNS name. WebAuthn
// forbids IP addresses as relying-party ids, so an install reached only by
// address falls back to localhost. Over plain HTTP browsers only ever run
// WebAuthn for localhost, so HTTP-only mode uses that regardless of the
// configured hostnames (older installs still carry the ACME placeholder).
func (h *Handler) passkeyRPID() (string, error) {
	if h.httpOnly() {
		return "localhost", nil
	}
	for _, host := range h.webUIHosts() {
		if net.ParseIP(host) == nil {
			return host, nil
		}
	}
	return "localhost", nil
}

// passkeyOrigins lists every origin the Web UI answers on: each hostname
// under each enabled scheme, with the listen port when it is not the scheme
// default, plus the Vite dev server in HTTP-only mode and any explicit extras.
func (h *Handler) passkeyOrigins() ([]string, error) {
	cfg := h.Config()
	httpEnabled := h.SystemConfig.MustLoadBoolSetting(cfg.HttpWeb.Enabled)
	httpsEnabled := h.SystemConfig.MustLoadBoolSetting(cfg.HttpsWeb.Enabled)
	httpPort := listenPortOrDefault(h.SystemConfig.MustLoadStringSetting(cfg.HttpWeb.Listen), "80")
	httpsPort := listenPortOrDefault(h.SystemConfig.MustLoadStringSetting(cfg.HttpsWeb.Listen), "443")
	var origins []string
	add := func(origin string) {
		if !slices.Contains(origins, origin) {
			origins = append(origins, origin)
		}
	}
	for _, host := range h.webUIHosts() {
		if httpsEnabled {
			add(originFor("https", host, httpsPort, "443"))
		}
		if httpEnabled {
			add(originFor("http", host, httpPort, "80"))
		}
	}
	if httpEnabled && !httpsEnabled {
		// The RP id is localhost here, so make sure its origin is listed even
		// when the hostnames setting says something else; and the Vite dev
		// server for local frontend work.
		add(originFor("http", "localhost", httpPort, "80"))
		add("http://localhost:5173")
	}
	for _, origin := range ainit.StaticConfig.PasskeyExtraOrigins {
		if origin = strings.TrimSpace(origin); origin != "" {
			add(origin)
		}
	}
	return origins, nil
}

func (h *Handler) httpOnly() bool {
	cfg := h.Config()
	return h.SystemConfig.MustLoadBoolSetting(cfg.HttpWeb.Enabled) &&
		!h.SystemConfig.MustLoadBoolSetting(cfg.HttpsWeb.Enabled)
}

func originFor(scheme, host, port, defaultPort string) string {
	if strings.Contains(host, ":") && !strings.HasPrefix(host, "[") {
		host = "[" + host + "]"
	}
	if port == defaultPort {
		return scheme + "://" + host
	}
	return scheme + "://" + host + ":" + port
}

func listenPortOrDefault(listen, fallback string) string {
	_, port, err := net.SplitHostPort(strings.TrimSpace(listen))
	if err != nil || port == "" {
		return fallback
	}
	return port
}

func (h *Handler) PostV1AuthPasskeyRegisterStart(ctx apigen.Context) (*apigen.WebAuthNOptionsResponse, error) {
	if err := requireHuman(ctx); err != nil {
		return nil, err
	}
	if h.PasskeyService == nil {
		return nil, PasskeysUnavailableErr
	}
	sessionID, optionsJSON, err := h.PasskeyService.BeginRegistration(ctx.User.Authentication.WebAuthnID)
	if err != nil {
		return nil, apigen.NewApiErr("bad credentials", fmt.Sprintf("err=%v", err), http.StatusBadRequest)
	}
	return &apigen.WebAuthNOptionsResponse{SessionID: sessionID, OptionsJson: optionsJSON}, nil
}

func (h *Handler) PostV1AuthPasskeyRegisterFinish(ctx apigen.Context, req *apigen.WebAuthNFinishRequest) (*apigen.LoginResponse, error) {
	if err := requireHuman(ctx); err != nil {
		return nil, err
	}
	if h.PasskeyService == nil {
		return nil, PasskeysUnavailableErr
	}
	_, err := h.PasskeyService.FinishRegistration(ctx.User.Authentication.WebAuthnID, req.SessionID, req.CredentialJson)
	if err != nil {
		return nil, apigen.NewApiErr("bad credentials", fmt.Sprintf("err=%v", err), http.StatusBadRequest)
	}
	// Registration happens from a signed-in session, which stays the
	// session; nothing new is opened.
	return newLoginResponse(ctx.User, ctx.Token, ctx.SessionExpiresAt, ctx.SessionID), nil
}

func (h *Handler) PostV1AuthPasskeyLoginStart(ctx apigen.Context) (*apigen.WebAuthNOptionsResponse, error) {
	if h.PasskeyService == nil {
		return nil, PasskeysUnavailableErr
	}
	sessionID, optionsJSON, err := h.PasskeyService.BeginLogin()
	if err != nil {
		return nil, apigen.NewApiErr("bad credentials", fmt.Sprintf("err=%v", err), http.StatusBadRequest)
	}
	return &apigen.WebAuthNOptionsResponse{SessionID: sessionID, OptionsJson: optionsJSON}, nil
}

func (h *Handler) PostV1AuthPasskeyLoginFinish(ctx apigen.Context, req *apigen.WebAuthNFinishRequest) (*apigen.LoginResponse, error) {
	if h.PasskeyService == nil {
		return nil, PasskeysUnavailableErr
	}
	user, err := h.PasskeyService.FinishLogin(req.SessionID, req.CredentialJson)
	if err != nil {
		return nil, apigen.NewApiErr("bad credentials", fmt.Sprintf("err=%v", err), http.StatusBadRequest)
	}
	return h.startUserSession(ctx, user)
}
