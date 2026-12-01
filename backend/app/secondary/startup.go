package secondary

import (
	"context"
	"encoding/binary"
	"fmt"
	"log/slog"
	"path/filepath"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/backend/ainit"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/lib/network"
	"github.com/jptrs93/opsagent/backend/lib/projection"
	"github.com/jptrs93/opsagent/backend/lib/runtimebin"
	"github.com/jptrs93/opsagent/backend/storage"
	"github.com/jptrs93/opsagent/backend/storage/secondarydb/state"
	"github.com/jptrs93/opsagent/backend/util/certu"
	"github.com/jptrs93/opsagent/backend/util/version"
)

func Run(ctx context.Context) {
	ctx = logu.AddTag(ctx, "Secondary")
	cfg := ainit.StaticConfig
	slog.InfoContext(ctx, fmt.Sprintf("opendeploy secondary booting version=%v dataDir=%v", version.Version, cfg.DataDir))
	if evictedMarkerExists(cfg.DataDir) {
		slog.ErrorContext(ctx, "this node was evicted from the cluster and will not start; reinstall the secondary to enroll a new identity")
		<-ctx.Done()
		return
	}
	ainit.WarnIfNotRoot(ctx)
	runtimebin.ReconcileAtStartup(ctx)
	if cfg.PrimaryClusterAddr == "" || cfg.PrimaryEnrollmentAddr == "" {
		panic("OPENDEPLOY_PRIMARY_CLUSTER_ADDR and OPENDEPLOY_PRIMARY_ENROLLMENT_ADDR must be set when running secondary")
	}
	caPath, certPath, keyPath := certu.SecondaryTLSPaths(cfg.TLSDir)
	if !certu.SecondaryTLSMaterialExists(caPath, certPath, keyPath) {
		underlayAddress := cfg.UnderlayAddress
		if underlayAddress == "" {
			var err error
			underlayAddress, err = resolveDefaultUnderlayAddress(cfg.PrimaryClusterAddr)
			if err != nil {
				panic(err)
			}
		}
		if cfg.PrimaryEnrollmentFingerprint == "" {
			panic("OPENDEPLOY_PRIMARY_ENROLLMENT_FINGERPRINT must be set before secondary enrollment")
		}
		slog.InfoContext(ctx, fmt.Sprintf("secondary cluster certs missing; starting enrollment enrollmentAddr=%v", cfg.PrimaryEnrollmentAddr))
		if err := Enroll(ctx, EnrollmentConfig{
			PrimaryEnrollmentAddr:        cfg.PrimaryEnrollmentAddr,
			PrimaryEnrollmentFingerprint: cfg.PrimaryEnrollmentFingerprint,
			DataDir:                      cfg.DataDir,
			ClusterCAPath:                caPath,
			ClusterCertPath:              certPath,
			ClusterKeyPath:               keyPath,
			OpendeployVersion:            version.Version,
			UnderlayAddress:              underlayAddress,
		}); err != nil {
			panic(fmt.Sprintf("secondary enrollment: %v", err))
		}
	}
	runtimeCfg := MustLoadRuntimeConfig(cfg, caPath, certPath, keyPath)
	slog.InfoContext(ctx, fmt.Sprintf("opendeploy starting secondary version=%v nodeIdentifier=%v clusterAddr=%v", version.Version, runtimeCfg.NodeIdentifier, runtimeCfg.PrimaryClusterAddr))
	run(ctx, runtimeCfg)
}

func MustLoadRuntimeConfig(cfg ainit.StaticConfiguration, caPath, certPath, keyPath string) runtimeConfig {
	tlsCfg := certu.MustLoadTLSConfig(caPath, certPath, keyPath)
	nodeIdentifier := certu.MustCertLoadCommonName(certPath)
	dbPath := filepath.Join(cfg.DataDir, "secondary.db")
	store := state.Open(dbPath)
	defer store.Close()

	var netDeploymentID, nodeID uint64
	cached := make([]string, 0)
	for _, item := range store.FetchScheduledSnapshot(nil) {
		cached = append(cached, fmt.Sprintf("{instance=%d deployment=%d node=%d name=%q space=%d}",
			item.Instance.ID, item.Config.Deployment.ID, item.Instance.NodeID, item.Config.Deployment.Name, item.Config.Deployment.SpaceID))
		if internaldeploy.IsNetproxyConfig(&item.Config) {
			netDeploymentID = item.Config.Deployment.ID
			nodeID = item.Instance.NodeID
		}
	}
	if netDeploymentID == 0 || nodeID == 0 {
		panic(fmt.Sprintf("cached netproxy deployment has no valid node ID version=%v db=%v cached=%v",
			version.Version, dbPath, cached))
	}

	prefix, err := storedClusterPrefix(store, nodeID)
	if err != nil {
		panic(fmt.Sprintf("reading the cluster prefix: %v", err))
	}

	return runtimeConfig{
		TLS:                tlsCfg,
		ClusterCertPath:    certPath,
		ClusterKeyPath:     keyPath,
		PrimaryClusterAddr: cfg.PrimaryClusterAddr,
		UnderlayAddress:    cfg.UnderlayAddress,
		NodeIdentifier:     nodeIdentifier,
		NodeID:             nodeID,
		DataDir:            cfg.DataDir,
		GitCacheDir:        cfg.GitCacheDir,
		ReleasesDir:        cfg.ReleasesDir,
		NetproxyStatePath:  cfg.NetproxyStatePath,
		ClusterPrefix:      prefix,
		NetDeploymentID:    netDeploymentID,
	}
}

// storedClusterPrefix reads the cluster prefix from the stored projection. A
// node last run by a release that stored no projection tree (before v0.0.634)
// has only the network map that release cached, and its prefix is read from
// there. The key is deleted once a tree is stored.
func storedClusterPrefix(store *state.Service, nodeID uint64) (network.Prefix, error) {
	held, ok, err := store.StoredProjectionTree(nodeID)
	if err != nil {
		return network.Prefix{}, err
	}
	if ok {
		if err := store.DeleteLocalKV(storage.LocalKVLegacyClusterNetMap); err != nil {
			return network.Prefix{}, err
		}
		return projection.ClusterPrefix(held.Tree)
	}
	legacy, ok := store.FetchLocalKV(storage.LocalKVLegacyClusterNetMap)
	if !ok {
		return network.Prefix{}, fmt.Errorf("no projection is stored")
	}
	return legacyNetMapPrefix(legacy)
}

// The cached map was a protobuf message with the node id as field 1 and the
// six bytes of the prefix as field 2.
func legacyNetMapPrefix(b []byte) (network.Prefix, error) {
	if len(b) > 0 && b[0] == 0x08 {
		_, n := binary.Uvarint(b[1:])
		if n <= 0 {
			return network.Prefix{}, fmt.Errorf("the network map cached by an earlier release does not decode")
		}
		b = b[1+n:]
	}
	if len(b) < 8 || b[0] != 0x12 || b[1] != 6 {
		return network.Prefix{}, fmt.Errorf("the network map cached by an earlier release holds no cluster prefix")
	}
	return network.ParsePrefix(b[2:8])
}
