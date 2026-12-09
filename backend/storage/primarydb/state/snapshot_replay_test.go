package state

import (
	"context"
	"path/filepath"
	"testing"
	"time"

	"github.com/jptrs93/goutil/erru"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func TestSnapshotEqualsReplayThroughCreateUpdateDeleteAndFinalization(t *testing.T) {
	s := openForTest(filepath.Join(t.TempDir(), "primary.db"))
	s.HoldScheduler(true)
	defer s.Close()
	ctx := context.Background()
	node := testNode(s, "primary")
	replay := fullFold(t, s.q)
	replaySeq := erru.Must(s.q.LastBlockSeq(ctx))
	sub, unsub := subscribePublished(s)
	defer unsub()
	check := func(label string) {
		t.Helper()
		count := 0
		for {
			select {
			case block := <-sub:
				count++
				if block.BlockSeq != replaySeq+1 {
					t.Fatalf("%s: block %d after %d", label, block.BlockSeq, replaySeq)
				}
				assertBlockMatchesLog(t, s, block)
				foldInto(replay, block.Block)
				replaySeq = block.BlockSeq
			default:
				if count != 1 {
					t.Fatalf("%s published %d blocks, want one", label, count)
				}
				assertFoldMatchesLiveTables(t, s, replay)
				assertFoldEqual(t, label, snapshotFold(t, s.q), replay)
				assertFoldEqual(t, label+" (view state)", viewFold(t, s.q), viewStateOf(replay))
				assertSnapshotMatchesRebuild(t, s.q)
				return
			}
		}
	}
	testNode(s, "another")
	check("new node")
	setNodeObservedStatusForTest(s, node.Identifier, true, time.Now())
	check("node observed state")
	cfg := mustCreateDeploymentForNodeRunning(s, apigen.Context{}, 1, "api", node.ID, false, testSpecWithVersion("v1"))
	check("create deployment")
	inst := createInstanceForTest(s, cfg.Deployment.ID, cfg.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	check("pin original version")
	writeInstanceStatusForTest(s, inst.ID, func(st *apigen.InstanceStatus) {
		st.BumpUpdatedAt()
		st.Runner = runnerStatus(apigen.RunningStatus_RUNNING_STATUS_RUNNING, 42)
	})
	check("instance observed state")
	mustSetDeploymentWorkloadState(s, apigen.Context{}, cfg.Deployment.ID, "v2", false)
	check("update desired while pinned")
	deleteDeployment(s, apigen.Context{}, cfg.Deployment.ID)
	check("delete while pinned")
	if got := viewEntries(t, s.q, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, cfg.Deployment.ID); len(got) != 2 || got[0].Deleted || got[0].Metadata.Authorship.Version != 1 || !got[1].Deleted || got[1].Metadata.Authorship.Version != 3 {
		t.Fatalf("the view state of a deleted deployment must hold the pinned version and the version that deletes it, it holds %+v", got)
	}
	setInstanceState(s, inst.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	check("finalization releases deleted deployment")
	if got := viewEntries(t, s.q, apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, cfg.Deployment.ID); len(got) != 0 {
		t.Fatalf("unreferenced versions stay in the view state, which holds %d entries", len(got))
	}
	cfg = mustCreateDeploymentForNodeRunning(s, apigen.Context{}, 1, "api", node.ID, false, testSpecWithVersion("v1"))
	check("create another deployment")
	inst = createInstanceForTest(s, cfg.Deployment.ID, cfg.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	check("new run")
	writeInstanceStatusForTest(s, inst.ID, func(st *apigen.InstanceStatus) {
		st.BumpUpdatedAt()
		st.Runner = runnerStatus(apigen.RunningStatus_RUNNING_STATUS_STOPPED, 0)
	})
	check("final observed state")
	setInstanceState(s, inst.ID, apigen.InstanceTarget_INSTANCE_TARGET_FINALIZED)
	check("a final instance leaves the view state")
	createInstanceForTest(s, cfg.Deployment.ID, cfg.Version(), node.ID, 0, apigen.InstanceTarget_INSTANCE_TARGET_RUN_SERVING)
	check("a run after the final one")
	plainValue := createPlainValueForTest(s, "config", "one")
	check("create config")
	renamePlainValueForTest(s, plainValue, "renamed")
	check("rename config retains history")
	writePlainValueForTest(s, plainValue, pq.Update, "two")
	check("update config appends a version")
	writePlainValueForTest(s, plainValue, pq.Delete, "")
	check("delete config removes history")
	a := setAssetByKeyForTest(s, "asset", []byte("value"))
	check("create asset")
	setAssetByKeyForTest(s, "asset", []byte("value two"))
	check("update asset retains history")
	deleteAssetForTest(s, a.AssetID)
	check("delete asset removes history")
	secret := createSecretForTest(s, "secret")
	check("create secret")
	carrySecretForTest(s, secret, "renamed", pq.Update)
	check("rename secret carries the sealed value")
	appendSecretVersionForTest(s, secret, []byte{7})
	check("update secret appends a version")
	carrySecretForTest(s, secret, "renamed", pq.Delete)
	check("delete secret removes history")
	space := createSpaceForTest(s, "empty")
	check("create space")
	deleteSpaceForTest(s, space.ID)
	check("delete space")
	dir := createVaultDirectoryForTest(s, 1, 0, "folder", apigen.UserAuthor(1))
	check("create vault directory")
	deleteVaultDirectoryForTest(s, dir.ID)
	check("delete vault directory")
	assetDir := createAssetDirectoryForTest(s, 1, 0, "folder", apigen.UserAuthor(1))
	check("create asset directory")
	deleteAssetDirectoryForTest(s, assetDir.ID)
	check("delete asset directory")
}
