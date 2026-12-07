package projection

import (
	"cmp"
	"crypto/sha256"
	"encoding/binary"
	"fmt"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// AcmeAttempts is the element of a hostname's group that holds its attempts,
// each with the version the state holds it at.
const AcmeAttempts = 3

// AcmeHostnameKey is the path element of a hostname: the first 8 bytes of
// the SHA-256 of the name. Two hostnames may share a key, and with it a
// group, so a reader selects an attempt by the hostname it states.
func AcmeHostnameKey(hostname string) uint64 {
	sum := sha256.Sum256([]byte(hostname))
	return binary.BigEndian.Uint64(sum[:8])
}

func AcmeHostnamePath(hostname string) Path {
	return Path{BranchAcme, AcmeHostnameKey(hostname)}
}

func acmeAttemptPath(hostname string, id uint64) Path {
	return Path{BranchAcme, AcmeHostnameKey(hostname), AcmeAttempts, id}
}

func (f *Fold) putAttempt(held *apigen.NodeAcmeAttempt) {
	f.attempts[held.Attempt.ID] = held.Attempt.Hostname
	f.put(acmeAttemptPath(held.Attempt.Hostname, held.Attempt.ID), held.Encode())
}

func (f *Fold) applyAttempt(a *apigen.Applied) {
	m := &a.Mutation
	id := m.EntityID()
	if m.Kind() == apigen.MutationKind_MUTATION_KIND_DELETE {
		if hostname, ok := f.attempts[id]; ok {
			delete(f.attempts, id)
			f.del(acmeAttemptPath(hostname, id))
		}
		return
	}
	held := apigen.NodeAcmeAttempt{Attempt: *m.Entity().Value.AcmeIssuanceAttempt, Version: a.Metadata.Authorship.Version}
	held.Attempt.ID = id
	f.putAttempt(&held)
}

// ReadAcme reads the ACME issuance attempts a tree holds, in order of id.
func ReadAcme(t *Tree) ([]apigen.NodeAcmeAttempt, error) {
	var out []apigen.NodeAcmeAttempt
	var failure error
	t.Walk(Path{BranchAcme}, func(p Path, leaf []byte) {
		if len(p) != 4 || p[2] != AcmeAttempts {
			return
		}
		held, err := apigen.DecodeNodeAcmeAttempt(leaf)
		if err != nil {
			failure = fmt.Errorf("decoding acme attempt %v: %w", p, err)
			return
		}
		held.Attempt.ID = p[3]
		out = append(out, *held)
	})
	if failure != nil {
		return nil, failure
	}
	slices.SortFunc(out, func(a, b apigen.NodeAcmeAttempt) int { return cmp.Compare(a.Attempt.ID, b.Attempt.ID) })
	return out, nil
}
