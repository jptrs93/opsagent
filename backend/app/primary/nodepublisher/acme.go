package nodepublisher

import (
	"crypto/sha256"
	"encoding/hex"
	"time"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func (p *Publisher) SetAcme(state *apigen.AcmeState) {
	p.view(func() {
		p.acme = state
		if p.closed {
			return
		}
		changed := p.refreshAcmeLocked(nil)
		p.enqueueLocked(outputs{seq: p.appliedSeq, acme: changed})
	})
}

func acmeSubset(global *apigen.AcmeState, hostnames map[string]struct{}) apigen.AcmeState {
	subset := apigen.AcmeState{}
	if global == nil {
		return subset
	}
	for _, binding := range global.CertBindings {
		if _, ok := hostnames[binding.Hostname]; ok {
			subset.CertBindings = append(subset.CertBindings, binding)
		}
	}
	for _, challenge := range global.Challenges {
		if _, ok := hostnames[challenge.Hostname]; ok || challenge.Hostname == "" {
			subset.Challenges = append(subset.Challenges, challenge)
		}
	}
	return subset
}

func (p *Publisher) refreshAcmeLocked(nodeIDs []uint64) map[uint64]*apigen.AcmeState {
	fold := p.store.Projection()
	if nodeIDs == nil {
		nodeIDs = fold.Members()
		for nodeID := range p.acmeByNode {
			if !fold.IsMember(nodeID) {
				delete(p.acmeByNode, nodeID)
			}
		}
	}
	changed := make(map[uint64]*apigen.AcmeState)
	if len(nodeIDs) == 0 {
		return changed
	}
	hostnames := fold.Hostnames()
	for _, nodeID := range nodeIDs {
		subset := acmeSubset(p.acme, hostnames[nodeID])
		sum := sha256.Sum256(subset.Encode())
		hash := hex.EncodeToString(sum[:])
		existing := p.acmeByNode[nodeID]
		if existing != nil && existing.hash == hash {
			continue
		}
		subset.Seq = time.Now().UnixNano()
		if existing != nil && subset.Seq <= existing.state.Seq {
			subset.Seq = existing.state.Seq + 1
		}
		p.acmeByNode[nodeID] = &acmeEntry{state: subset, hash: hash}
		if existing != nil {
			changed[nodeID] = &subset
		}
	}
	return changed
}
