package storage

// Keys into a secondary's machine-local local_kv table in secondarydb. The keys
// live here because primary and secondary code exchange the state stored under
// them; the primary itself no longer has a local_kv table.
const (
	// LocalKVLegacyClusterNetMap held the network map a secondary cached
	// before it read its network from the stored projection tree. It is read
	// for the cluster prefix by a node that has no stored tree yet.
	LocalKVLegacyClusterNetMap = "worker_cluster_net_map"
	// LocalKVAcmeState stores the secondary's last received ACME cert bindings and
	// pending HTTP-01 challenges.
	LocalKVAcmeState = "acme_state"
	// LocalKVProjectionTreeSpine stores the levels above the scope of the
	// secondary's pruned projection tree. The rest is the projection_tree table.
	LocalKVProjectionTreeSpine = "projection_tree_spine"
)
