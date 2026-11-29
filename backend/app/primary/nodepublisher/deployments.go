package nodepublisher

import (
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/projection"
)

type nodeWatcher struct {
	nodeID   uint64
	follower *projection.Follower
	fn       func(*projection.Derived)
}

func (w *nodeWatcher) apply(frame *apigen.ProjectionFrame) {
	derived, err := w.follower.Apply(frame)
	if err != nil {
		panic(fmt.Sprintf("following the projection of node %d: %v", w.nodeID, err))
	}
	w.fn(derived)
}

// WatchNode calls fn with what the node's projection holds and then with what
// every frame for the node changes. fn runs inside the publisher lock, so it
// must not block or call the publisher.
func (p *Publisher) WatchNode(nodeID uint64, fn func(*projection.Derived)) (err error) {
	p.view(func() {
		var snapshot apigen.NodeProjection
		if snapshot, err = p.snapshotLocked(nodeID); err != nil {
			return
		}
		w := &nodeWatcher{nodeID: nodeID, follower: projection.NewFollower(nodeID), fn: fn}
		w.apply(&snapshot.Tree.Value)
		p.watchers = append(p.watchers, w)
	})
	return err
}
