# Asset cleanup and bucket accounting

[Values and assets](../../user-docs/src/routes/design/values-and-assets/+page.svelte)
describes what an upload creates. See the [content laws](../../datamodel/entities/core/asset_content.dm)
and [storage implementation](../engineering/primary-asset-content.md) for
the claim and the original storage location. The [sweep](rust-primary-remaining-work.md#asset-content)
is pending.

## Questions before enabling deletion

- Which retained versions, running instances and restorable backups keep
  bytes live? Define the restore window before setting a grace period.
- How does a sweep exclude a concurrent claim? Exercise a claim during
  expiry, a crash between recording deletion and removing the object,
  and a retry after a successful removal with a lost reply.
- An interrupted upload can leave bytes without a registered content ID.
  How can a scan distinguish an orphan from an upload still in progress?
  Scope a scan to the tenant and known prefix. Test a shared bucket.
- How will cleanup reach older locations after settings or credentials
  change? Consider a switch to local storage and a restore from an older
  block while a later upload exists.
- Which numbers should the operator see for referenced, unclaimed and
  pending deletion bytes? Identify when counts are estimates and how
  to reconcile them with an inventory after a restore.
