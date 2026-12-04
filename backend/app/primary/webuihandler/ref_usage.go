package webuihandler

// settingsSecretRefDetails renders "cluster settings (<field>)" lines for
// every settings field pinning a value of one of the secret ids, deduped
// across the live settings and any unfinished asset-migration snapshots.
func (h *Handler) settingsSecretRefDetails(ids map[uint64]struct{}) []string {
	if h.SystemConfig == nil {
		return nil
	}
	var out []string
	seen := map[string]bool{}
	settings := h.SystemConfig.Snapshot().Settings
	for _, ref := range settings.SecretRefs() {
		if !ref.Ref.Present || !ref.Ref.Value.Valid() {
			continue
		}
		if _, ok := ids[ref.Ref.Value.SecretID]; ok && !seen[ref.Field] {
			seen[ref.Field] = true
			out = append(out, "cluster settings ("+ref.Field+")")
		}
	}
	return out
}

// settingsPlainValueRefDetails is settingsSecretRefDetails for plain value references.
func (h *Handler) settingsPlainValueRefDetails(ids map[uint64]struct{}) []string {
	if h.SystemConfig == nil {
		return nil
	}
	var out []string
	seen := map[string]bool{}
	settings := h.SystemConfig.Snapshot().Settings
	for _, ref := range settings.PlainValueRefs() {
		if ref.Ref == nil || !ref.Ref.Valid() {
			continue
		}
		if _, ok := ids[ref.Ref.PlainValueID]; ok && !seen[ref.Field] {
			seen[ref.Field] = true
			out = append(out, "cluster settings ("+ref.Field+")")
		}
	}
	return out
}
