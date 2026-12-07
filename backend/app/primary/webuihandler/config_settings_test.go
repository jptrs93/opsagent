package webuihandler

import (
	"errors"
	"strings"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/nodes"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/systemconfig"
	"github.com/jptrs93/opsagent/backend/app/primary/webui"
	"github.com/jptrs93/opsagent/backend/lib/deployrules"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

func TestAWriteOfTheSettingsWritesThemAndTheServiceReadsThem(t *testing.T) {
	h, _ := newSecretLocalityHandler(t)
	h.WebUI = webui.NewManager(h.SystemConfig, h.Secrets)
	ctx := apigen.Context{}
	sub := h.SystemConfig.SnapshotAndSubscribe(nil)
	defer sub.Unsubscribe()

	settings := h.SystemConfig.Snapshot().Settings
	settings.HttpsWeb.AcmeEmail = systemconfig.StringLiteral("ops@example.com")
	if _, err := h.clusterSettingsUpdate(ctx, &settings); err != nil {
		t.Fatal(err)
	}
	seq, _ := h.Queries.LastBlockSeq(ctx)
	if got := h.SystemConfig.MustLoadStringSetting(h.SystemConfig.Snapshot().Settings.HttpsWeb.AcmeEmail); got != "ops@example.com" || h.SystemConfig.VersionID() != seq {
		t.Fatalf("the service holds the email %q at block %d, want the written one at block %d", got, h.SystemConfig.VersionID(), seq)
	}
	select {
	case <-sub.Ch:
	default:
		t.Fatal("the subscribers of the settings were not told of the write")
	}
	if _, err := h.clusterSettingsUpdate(ctx, &settings); !errors.Is(err, WriteUnchangedErr) {
		t.Fatalf("a repeat of the same settings: %v, want %v", err, WriteUnchangedErr)
	}
	if after, _ := h.Queries.LastBlockSeq(ctx); after != seq {
		t.Fatalf("a repeat of the same settings wrote a block: %d -> %d", seq, after)
	}

	unstated := settings
	unstated.Archive.S3Path = apigen.StringSetting{}
	if _, err := h.clusterSettingsUpdate(ctx, &unstated); !errors.Is(err, WriteMalformedErr) {
		t.Fatalf("settings that leave a setting unstated = %v, want %v", err, WriteMalformedErr)
	}
	if after, _ := h.Queries.LastBlockSeq(ctx); after != seq {
		t.Fatalf("a refused write of the settings wrote a block: %d -> %d", seq, after)
	}

	invalid := settings
	invalid.HttpWeb.Enabled, invalid.HttpsWeb.Enabled = systemconfig.BoolLiteral(false), systemconfig.BoolLiteral(false)
	if _, err := h.clusterSettingsUpdate(ctx, &invalid); err == nil || !strings.Contains(err.Error(), "settings_invalid") {
		t.Fatalf("settings with no web server = %v, want settings_invalid", err)
	}

	created, err := h.plainValuesCreate(ctx, nodes.DefaultSpaceID, 0, "bucket", "backups")
	if err != nil {
		t.Fatal(err)
	}
	id := created.PlainValueID
	settings.Backup.S3Bucket.Value.Value = apigen.StringSettingValueValueOneof{PlainValueRef: &apigen.PlainValueRef{PlainValueID: id, Version: 1}}
	if _, err := h.clusterSettingsUpdate(ctx, &settings); err != nil {
		t.Fatal(err)
	}
	if err := deleteEntity(h, ctx, plainValueEntity, id); !errors.Is(err, deployrules.ReferenceInUseErr) {
		t.Fatalf("delete of a plain value the settings name = %v, want it refused as in use", err)
	}

	team := mustSpace(t, h, "team")
	before := lastBlockSeq(t, h)
	if _, err := h.plainValuesMove(ctx, &plainValueMoveRequest{PlainValueID: id, SpaceID: optID(team.ID)}); !errors.Is(err, state.MoveReferencedBySettingsErr) || !strings.Contains(displayOf(err), "backup S3 bucket") {
		t.Fatalf("move of a plain value the settings name = %v (%q), want %v naming the setting", err, displayOf(err), state.MoveReferencedBySettingsErr)
	}
	refusedWith(t, previewOf(t, h, ctx, plainValueType, id, team.ID), state.MoveReferencedBySettingsErr)
	if after := lastBlockSeq(t, h); after != before {
		t.Fatalf("a refused move wrote: block %d, was %d", after, before)
	}
}

func TestAWriteOfTheSettingsIsCheckedBesideTheStateBeforeItIsSubmitted(t *testing.T) {
	h, _ := newSecretLocalityHandler(t)
	h.WebUI = webui.NewManager(h.SystemConfig, h.Secrets)
	ctx := apigen.Context{}
	h.SystemConfig.ValidateSettingsUpdate = func(_, _ apigen.ClusterSettings) error {
		return errors.New("the change is refused beside the state")
	}
	settings := h.SystemConfig.Snapshot().Settings
	settings.HttpsWeb.AcmeEmail = systemconfig.StringLiteral("ops@example.com")
	seq, _ := h.Queries.LastBlockSeq(ctx)
	if _, err := h.clusterSettingsUpdate(ctx, &settings); err == nil || !strings.Contains(err.Error(), "the change is refused beside the state") {
		t.Fatalf("a change the asset store refuses: %v, want its refusal", err)
	}
	if after, _ := h.Queries.LastBlockSeq(ctx); after != seq {
		t.Fatalf("a refused change wrote a block: %d -> %d", seq, after)
	}
	h.SystemConfig.ValidateSettingsUpdate = nil
	if _, err := h.clusterSettingsUpdate(ctx, &settings); err != nil {
		t.Fatal(err)
	}
}
