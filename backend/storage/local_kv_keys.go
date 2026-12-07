package storage

// Keys into a secondary's machine-local local_kv table in secondarydb. The keys
// live here because primary and secondary code exchange the state stored under
// them; the primary itself no longer has a local_kv table.
const (
	// LocalKVProjectionTreeSpine stores the levels above the scope of the
	// secondary's pruned projection tree. The rest is the projection_tree table.
	LocalKVProjectionTreeSpine = "projection_tree_spine"
	// LocalKVNodeID stores the id of the node, in decimal. The core of a
	// worker stores it at enrolment.
	LocalKVNodeID = "node_id"
	// LocalKVNodeStatusHeld stores the status of the node the primary holds
	// as the node last learnt it: the version in 4 bytes, big-endian, then
	// the encoding of the status.
	LocalKVNodeStatusHeld = "node_status_held"
)
