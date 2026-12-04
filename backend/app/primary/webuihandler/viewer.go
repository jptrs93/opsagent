package webuihandler

import (
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/authz"
	"github.com/jptrs93/opsagent/backend/app/primary/domain/viewscope"
	"github.com/jptrs93/opsagent/backend/lib/statetree"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/state"
)

// treeRules is the access rules of the grants the state trees hold. A scope
// is computed under the state lock, where the access service cannot be
// asked: a write to a grant holds the service's lock and waits for the
// state lock.
type treeRules struct {
	gen   uint64
	rules *authz.Rules
}

func (c *treeRules) of(trees *state.Trees) *authz.Rules {
	if c.rules != nil && c.gen == trees.AccessGen {
		return c.rules
	}
	ids := make([]uint64, 0, len(trees.Grants))
	for id := range trees.Grants {
		ids = append(ids, id)
	}
	slices.Sort(ids)
	grants := make([]*apigen.AuthzGrant, 0, len(ids))
	for _, id := range ids {
		grants = append(grants, trees.Grants[id])
	}
	c.gen, c.rules = trees.AccessGen, authz.NewRules(trees.Templates, grants)
	return c.rules
}

// viewerLocked is who a request reads the trees as. The caller holds the
// state lock.
func (h *Handler) viewerLocked(ctx apigen.Context, trees *state.Trees) viewscope.Viewer {
	v := viewscope.Viewer{Delegated: ctx.Delegated}
	if ctx.User != nil {
		v.UserID = ctx.User.ID
	}
	if h.Authz != nil {
		v.Rules = h.treeRules.of(trees)
		v.Checked = true
	}
	return v
}

// receiptFrame is a receipt: the changes to the core tree at the last block.
// The caller holds the write lock.
func (h *Handler) receiptFrame(sent *statetree.Sent) *apigen.BlockFrame {
	head, _ := h.Store.Heads()
	return &apigen.BlockFrame{
		BlockSeq: h.Store.LastBlockSeq(), Time: h.Store.LastBlockTime(),
		Core: apigen.Some(apigen.CoreFrame{WriteSeq: head, Changes: sent.Core}),
	}
}

func (h *Handler) receipt(ctx apigen.Context, typ apigen.CoreEntityType, id uint64, filtered bool) *apigen.BlockFrame {
	var frame *apigen.BlockFrame
	h.Store.View(func() {
		trees := h.Store.Trees()
		sent := &statetree.Sent{}
		if element, ok := trees.Element(typ, id); ok {
			var scope *statetree.Scope
			if filtered {
				scope = viewscope.Compute(trees, h.viewerLocked(ctx, trees))
			}
			trees.Forest.Element(element, scope, state.Versioned(typ), sent)
		}
		frame = h.receiptFrame(sent)
	})
	return frame
}

// written is the receipt of a write: the leaves the core tree now holds for
// the written entity, within what the writer takes, at the block they were
// read at. A deployment or a value is stated whole.
func (h *Handler) written(ctx apigen.Context, typ apigen.CoreEntityType, id uint64) *apigen.BlockFrame {
	return h.receipt(ctx, typ, id, true)
}

// writtenToWriter is the receipt of a write the writer always gets to see,
// whatever its grants.
func (h *Handler) writtenToWriter(ctx apigen.Context, typ apigen.CoreEntityType, id uint64) *apigen.BlockFrame {
	return h.receipt(ctx, typ, id, false)
}
