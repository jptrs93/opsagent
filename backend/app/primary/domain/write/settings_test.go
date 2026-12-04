package write

import (
	"errors"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// settingsWrite is the update of the cluster settings with change made to
// the settings the service holds.
func settingsWrite(w *Writer, service *systemconfig.Service, change func(*apigen.SystemConfig)) apigen.Mutation {
	config := service.Snapshot()
	change(&config)
	return mutation(pq.Update, systemConfigT, pq.SystemConfigEntityID, w.Version(systemConfigT, pq.SystemConfigEntityID), apigen.CoreEntityValueOneof{SystemConfig: &config})
}

func openWithSettings(t *testing.T) (*Writer, *systemconfig.Service) {
	t.Helper()
	w, store := open(t)
	service, err := systemconfig.InitializeService(store, *systemconfig.Default(systemconfig.DefaultInitial()))
	if err != nil {
		t.Fatal(err)
	}
	return w, service
}

func TestTheClusterSettingsAreWrittenWhole(t *testing.T) {
	w, service := openWithSettings(t)
	email := func(c *apigen.SystemConfig) {
		c.Settings.HttpsWeb.AcmeEmail = systemconfig.StringLiteral("ops@example.com")
	}
	if _, err := w.Run(apigen.UserAuthor(1), denyAll{}, []apigen.Mutation{settingsWrite(w, service, email)}); !errors.Is(err, ErrDenied) {
		t.Fatalf("a write of the settings without the permission = %v, want it denied", err)
	}
	refused(t, w, ErrFixed, 0, settingsWrite(w, service, func(c *apigen.SystemConfig) {
		email(c)
		c.NetworkUlaPrefix = []byte{0xfd, 1, 2, 3, 4, 5}
	}))
	refusedWith(t, w, "at least one of http_web.enabled or https_web.enabled must be true", settingsWrite(w, service, func(c *apigen.SystemConfig) {
		c.Settings.HttpWeb.Enabled, c.Settings.HttpsWeb.Enabled = systemconfig.BoolLiteral(false), systemconfig.BoolLiteral(false)
	}))
	w.SettingsChange = func(_, next apigen.ClusterSettings) error {
		return errors.New("the change is refused beside the state")
	}
	refusedWith(t, w, "the change is refused beside the state", settingsWrite(w, service, email))
	w.SettingsChange = nil
	mustRun(t, w, settingsWrite(w, service, email))
	if err := service.Reload(); err != nil {
		t.Fatal(err)
	}
	if got := service.MustLoadStringSetting(service.Snapshot().Settings.HttpsWeb.AcmeEmail); got != "ops@example.com" {
		t.Fatalf("the service holds the email %q after the write", got)
	}
}

func TestASettingNamesAPlainValueVersionTheWriteMakes(t *testing.T) {
	w, service := openWithSettings(t)
	id := created(mustRun(t, w, plainValue(pq.Create, 0, 1, 0, "bucket", "backups")), 0)
	bucket := func(version uint32) func(*apigen.SystemConfig) {
		return func(c *apigen.SystemConfig) {
			c.Settings.Backup.S3Bucket.Value.Value = apigen.StringSettingValueValueOneof{PlainValueRef: &apigen.PlainValueRef{PlainValueID: id, Version: version}}
		}
	}
	refusedWith(t, w, "backup.s3_bucket plain value ref was not found", settingsWrite(w, service, bucket(2)))
	mustRun(t, w, settingsWrite(w, service, bucket(2)), plainValue(pq.Update, id, 2, 0, "bucket", "archive"))
	refusedWith(t, w, "Plain value still in use: referenced by cluster settings (backup S3 bucket)",
		mutation(pq.Delete, plainValueT, id, 3, apigen.CoreEntityValueOneof{}))
}

func TestASettingNamesAnySecretButAnInternalOne(t *testing.T) {
	w, service := openWithSettings(t)
	store := w.Engine
	seal := func(uint64) (secrets.SealedValue, error) {
		return secrets.SealedValue{SMKVersion: 1, Ciphertext: []byte("sealed"), Nonce: []byte("nonce")}, nil
	}
	own, err := secrets.CreateWithVersion(store, "bucket.key", 0, 0, apigen.UserAuthor(1), seal)
	if err != nil {
		t.Fatal(err)
	}
	other, err := secrets.CreateWithVersion(store, "bucket.key", nodes.DefaultSpaceID, 0, apigen.UserAuthor(1), seal)
	if err != nil {
		t.Fatal(err)
	}
	internal, err := secrets.CreateWithVersion(store, secrets.InternalPrefix+"cluster.ca.key", 0, 0, store.Self(), seal)
	if err != nil {
		t.Fatal(err)
	}
	key := func(id uint64, version uint32) apigen.Mutation {
		return settingsWrite(w, service, func(c *apigen.SystemConfig) {
			c.Settings.Backup.S3SecretAccessKey = apigen.Some(apigen.SecretRef{SecretID: id, Version: version})
		})
	}
	refused(t, w, secrets.ErrReservedName, 0, key(internal.SecretID, 1))
	refused(t, w, secrets.ErrNotFound, 0, key(999, 1))
	refused(t, w, secrets.ErrNotFound, 0, key(own.SecretID, 2))
	mustRun(t, w, key(own.SecretID, 1))
	if err := service.Reload(); err != nil {
		t.Fatal(err)
	}
	mustRun(t, w, key(other.SecretID, 1))
	refusedWith(t, w, "Secret still in use: referenced by cluster settings (backup S3 secret access key)",
		mutation(pq.Delete, secretT, other.SecretID, w.Version(secretT, other.SecretID), apigen.CoreEntityValueOneof{}))
}
