package projection

import (
	"cmp"
	"crypto/sha256"
	"encoding/binary"
	"fmt"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// AcmeAttempts is the element of a hostname's group that holds its attempts.
const AcmeAttempts = 2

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

func (f *Fold) putAttempt(attempt *apigen.AcmeIssuanceAttempt) {
	f.attempts[attempt.ID] = attempt.Hostname
	f.put(acmeAttemptPath(attempt.Hostname, attempt.ID), attempt.Encode())
}

func (f *Fold) applyAttempt(m *apigen.Mutation) {
	id := m.EntityID()
	if m.Kind() == apigen.MutationKind_MUTATION_KIND_DELETE {
		if hostname, ok := f.attempts[id]; ok {
			delete(f.attempts, id)
			f.del(acmeAttemptPath(hostname, id))
		}
		return
	}
	attempt := *m.Entity().Value.AcmeIssuanceAttempt
	attempt.ID = id
	f.putAttempt(&attempt)
}

// ReadAcme reads the ACME issuance attempts a tree holds, in order of id.
func ReadAcme(t *Tree) ([]apigen.AcmeIssuanceAttempt, error) {
	var out []apigen.AcmeIssuanceAttempt
	var failure error
	t.Walk(Path{BranchAcme}, func(p Path, leaf []byte) {
		if len(p) != 4 || p[2] != AcmeAttempts {
			return
		}
		attempt, err := apigen.DecodeAcmeIssuanceAttempt(leaf)
		if err != nil {
			failure = fmt.Errorf("decoding acme attempt %v: %w", p, err)
			return
		}
		attempt.ID = p[3]
		out = append(out, *attempt)
	})
	if failure != nil {
		return nil, failure
	}
	slices.SortFunc(out, func(a, b apigen.AcmeIssuanceAttempt) int { return cmp.Compare(a.ID, b.ID) })
	return out, nil
}
