# State page and the admin stream

The [State page](../engineering/frontend.md#the-state-page) is available
to cluster admins. The Breakdown tab reads the existing state stream.
The Replication tab shows backups and archives. The page shows the block
head, time, stream write numbers, uncompressed block size and counts.
It updates as frames arrive.

## How the counts reach the page

- The primary sends an admin a block frame for every block, with both
  stream frames. The seal supplies both `write_seq` values. `log_size`
  records the size of uncompressed block file records.
- The [state trees](../engineering/api.md#state-trees) expose typed count
  leaves at `counts / <entity type>`. These are tag 6 in core and tag 7
  in reported. The scope rule restricts them to cluster admins.
- The prune transaction updates `pruned_counts(entity_type, entities,
  versions)`. The reducer rereads the affected counts. `state.Trees`
  derives the other counts from the materialised tables at startup.
- The [classes](../engineering/api.md#the-write-log) and prune rules
  belong to the protocol. The page derives the remainder of each total,
  such as history, unreferenced versions and disabled grants. It draws
  pruned and deleted counts together.
- A non-final instance and the version it runs count as reconciling even
  after deployment deletion. Status counts distinguish the latest reports
  from history. Reconciling deployment versions and cluster settings pin
  value versions. A historical deployment version alone does not pin one.
- Breakdown pairs entities with their versions, orders each pair by its
  larger count and shows statuses in one bar. Users can select the trees,
  scale and classes and hide minor tables. The follower tracks the last
  change per type for highlighting.

## New descriptors

Root counts serve admins. Decide whether other viewers need scoped
descriptors for a space's deployments including deleted totals, a
deployment's status history, a user's sessions or branches that no
viewer receives in full. A count must respect the viewer's scope.

## Open points

- Which classes support retaining the last N statuses or the last N
  days of reports? Should the latest reports count as reconciling when
  the scheduler reads them but the node projection omits them?
- Should historical deployments keep value versions pinned so rollback
  can still resolve them after retention runs?
- A measurement with 500,000 deployments, 20 references each and little
  sharing used about 680 MB for pins. Evaluate reading previous pins from
  existing leaves instead of retaining a list per holder. The estimated
  saving is about a quarter of that memory.
- `pq.DeploymentTallies` reads every instance a deployment has had on
  changes to the deployment or its instances. Bound that work as history
  grows.
- Evaluate rate limiting admin frames with no visible changes on clusters
  with frequent status reports.
