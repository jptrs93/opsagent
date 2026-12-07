package primary

import (
	"net"
	"strconv"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/pki"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/util/certu"
)

// apiEndpoint is where a workload reaches the API of the primary, read from
// the settings of the Web UI listeners: the HTTPS listener when it is
// enabled and the HTTP one otherwise, at the first hostname the settings
// state and at the underlay address of the primary when they state none,
// with the CA of the primary when the primary signs the certificate of the
// listener itself.
func apiEndpoint(cs *systemconfig.Service, secretsMgr *secrets.Manager, underlay string) apigen.ApiEndpoint {
	settings := cs.Snapshot().Settings
	hosts := cs.MustLoadStringSetting(settings.HttpsWeb.AcmeHosts)
	out := apigen.ApiEndpoint{Scheme: "http", Host: underlay}
	listen := cs.MustLoadStringSetting(settings.HttpWeb.Listen)
	if cs.MustLoadBoolSetting(settings.HttpsWeb.Enabled) {
		out.Scheme = "https"
		listen = cs.MustLoadStringSetting(settings.HttpsWeb.Listen)
		supplied := settings.HttpsWeb.TlsCertPem.Present && settings.HttpsWeb.TlsCertPem.Value.Valid()
		if cs.MustLoadBoolSetting(settings.HttpsWeb.TlsSelfManaged) && !supplied {
			if ca, err := pki.LoadWebUILocalCA(secretsMgr); err == nil {
				out.CaPem = string(ca)
			}
		}
	}
	if names := certu.WebUITLSNames(hosts, listen); len(names) > 0 {
		out.Host = names[0]
	}
	if _, port, err := net.SplitHostPort(strings.TrimSpace(listen)); err == nil {
		if n, err := strconv.ParseUint(port, 10, 16); err == nil {
			out.Port = uint32(n)
		}
	}
	return out
}
