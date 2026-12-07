package state_test

import (
	"errors"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/secrets"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/lib/laws"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// settingsWrite is the update of the cluster settings with change made to
// the settings the service holds.
func settingsWrite(w *writes, service *systemconfig.Service, change func(*apigen.SystemConfig)) apigen.Mutation {
	config := service.Snapshot()
	change(&config)
	return mutation(pq.Update, systemConfigT, pq.SystemConfigEntityID, w.Version(systemConfigT, pq.SystemConfigEntityID), apigen.CoreEntityValueOneof{SystemConfig: &config})
}

func openWithSettings(t *testing.T) (*writes, *systemconfig.Service) {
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
	if _, err := w.run(apigen.UserAuthor(1), []apigen.Mutation{settingsWrite(w, service, email)}); !errors.Is(err, state.ErrDenied) {
		t.Fatalf("a write of the settings without the permission = %v, want it denied", err)
	}
	refused(t, w, laws.ErrFixed, 0, settingsWrite(w, service, func(c *apigen.SystemConfig) {
		email(c)
		c.NetworkUlaPrefix = []byte{0xfd, 1, 2, 3, 4, 5}
	}))
	noListener := func(c *apigen.SystemConfig) {
		c.Settings.HttpWeb.Enabled, c.Settings.HttpsWeb.Enabled = systemconfig.BoolLiteral(false), systemconfig.BoolLiteral(false)
	}
	refusedWith(t, w, "at least one of http_web.enabled or https_web.enabled must be true", settingsWrite(w, service, noListener))
	wantClass(t, "a write of the settings without the permission",
		rejectedOf(t, w, apigen.UserAuthor(1), settingsWrite(w, service, email)), noAccess(vUpdate, kOfCluster))
	wantClass(t, "no web listener", rejected(t, w, settingsWrite(w, service, noListener)), breaks(apigen.LawClusterSettingsAWebListenerEnabled))
	wantClass(t, "one address for both web listeners", rejected(t, w, settingsWrite(w, service, func(c *apigen.SystemConfig) {
		c.Settings.HttpWeb.Enabled, c.Settings.HttpsWeb.Enabled = systemconfig.BoolLiteral(true), systemconfig.BoolLiteral(true)
		c.Settings.HttpWeb.Listen, c.Settings.HttpsWeb.Listen = systemconfig.StringLiteral(":8443"), systemconfig.StringLiteral(":8443")
	})), breaks(apigen.LawClusterSettingsWebListenersDiffer))
	wantClass(t, "a cluster listen address with no port", rejected(t, w, settingsWrite(w, service, func(c *apigen.SystemConfig) {
		c.Settings.Cluster.Listen = systemconfig.StringLiteral("localhost")
	})), breaks(apigen.LawClusterSettingsListenAddressesValid, ".2.3.1"))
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
	wantClass(t, "a setting from a version that does not exist", rejected(t, w, settingsWrite(w, service, bucket(2))),
		breaks(apigen.LawPlainValueRefVersionExists, ".2.5.4.1|2"))
	wantClass(t, "a setting from a plain value that does not exist", rejected(t, w, settingsWrite(w, service, func(c *apigen.SystemConfig) {
		c.Settings.Backup.S3Bucket.Value.Value = apigen.StringSettingValueValueOneof{PlainValueRef: &apigen.PlainValueRef{PlainValueID: 999, Version: 1}}
	})), noAccess(vView, kOfPlainValue, ".2.5.4.1|2.1"))
	wantClass(t, "a setting from the plain value 0", rejected(t, w, settingsWrite(w, service, func(c *apigen.SystemConfig) {
		c.Settings.Backup.S3Bucket.Value.Value = apigen.StringSettingValueValueOneof{PlainValueRef: &apigen.PlainValueRef{Version: 1}}
	})), noAccess(vView, kOfPlainValue, ".2.5.4.1|2.1"))
	wantClass(t, "a flag from a plain value that holds no flag", rejected(t, w, settingsWrite(w, service, func(c *apigen.SystemConfig) {
		c.Settings.Auth.RequirePasskey.Value.Value = apigen.BoolSettingValueValueOneof{PlainValueRef: &apigen.PlainValueRef{PlainValueID: id, Version: 1}}
	})), breaks(apigen.LawBoolSettingReferencedValueIsBool, ".2.7.2"))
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
	internal, err := secrets.CreateWithVersion(store, laws.InternalSecretPrefix+"cluster.ca.key", 0, 0, store.Self(), seal)
	if err != nil {
		t.Fatal(err)
	}
	key := func(id uint64, version uint32) apigen.Mutation {
		return settingsWrite(w, service, func(c *apigen.SystemConfig) {
			c.Settings.Backup.S3SecretAccessKey = apigen.Some(apigen.SecretRef{SecretID: id, Version: version})
		})
	}
	refused(t, w, laws.ErrSecretReservedName, 0, key(internal.SecretID, 1))
	refused(t, w, laws.ErrSecretNotFound, 0, key(999, 1))
	refused(t, w, laws.ErrSecretNotFound, 0, key(own.SecretID, 2))
	wantClass(t, "a setting that names an internal secret", rejected(t, w, key(internal.SecretID, 1)), noAccess(vView, kOfSecret, ".2.5.3.1"))
	wantClass(t, "a setting that names a secret that does not exist", rejected(t, w, key(999, 1)), noAccess(vView, kOfSecret, ".2.5.3.1"))
	wantClass(t, "a setting that names the secret 0", rejected(t, w, key(0, 1)), noAccess(vView, kOfSecret, ".2.5.3.1"))
	wantClass(t, "a setting that names a version a secret does not hold", rejected(t, w, key(own.SecretID, 2)), breaks(apigen.LawSecretRefVersionExists, ".2.5.3"))
	mustRun(t, w, key(own.SecretID, 1))
	if err := service.Reload(); err != nil {
		t.Fatal(err)
	}
	mustRun(t, w, key(other.SecretID, 1))
	refusedWith(t, w, "Secret still in use: referenced by cluster settings (backup S3 secret access key)",
		mutation(pq.Delete, secretT, other.SecretID, w.Version(secretT, other.SecretID), apigen.CoreEntityValueOneof{}))
}
