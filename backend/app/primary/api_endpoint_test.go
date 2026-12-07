package primary

import (
	"path/filepath"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state/statetest"
)

func TestTheAPIEndpointIsReadFromTheWebSettings(t *testing.T) {
	for name, tc := range map[string]struct {
		initial systemconfig.Initial
		want    apigen.ApiEndpoint
	}{
		"https at the first hostname": {
			systemconfig.Initial{WebHTTPListen: ":8080", WebHTTPSEnabled: true, WebHTTPSListen: ":8443", AcmeHosts: []string{"deploy.example.test", "other.example.test"}, ClusterListen: ":9443"},
			apigen.ApiEndpoint{Scheme: "https", Host: "deploy.example.test", Port: 8443},
		},
		"https with no hostname": {
			systemconfig.Initial{WebHTTPListen: ":8080", WebHTTPSEnabled: true, WebHTTPSListen: ":443", ClusterListen: ":9443"},
			apigen.ApiEndpoint{Scheme: "https", Host: "10.0.0.1", Port: 443},
		},
		"http alone at the host it listens on": {
			systemconfig.Initial{WebHTTPListen: "192.168.1.5:8080", ClusterListen: ":9443"},
			apigen.ApiEndpoint{Scheme: "http", Host: "192.168.1.5", Port: 8080},
		},
	} {
		dir := t.TempDir()
		store := statetest.Open(filepath.Join(dir, "primary.db"))
		secretsMgr, err := secrets.Initialize(dir, store)
		if err != nil {
			t.Fatalf("%s: secrets.Initialize: %v", name, err)
		}
		cs, err := systemconfig.InitializeService(store, *systemconfig.Default(tc.initial))
		if err != nil {
			t.Fatalf("%s: systemconfig.InitializeService: %v", name, err)
		}
		got := apiEndpoint(cs, secretsMgr, "10.0.0.1")
		if got.Scheme != tc.want.Scheme || got.Host != tc.want.Host || got.Port != tc.want.Port || got.CaPem != "" {
			t.Errorf("%s: endpoint = %+v, want %+v", name, got, tc.want)
		}
		store.Close()
	}
}
