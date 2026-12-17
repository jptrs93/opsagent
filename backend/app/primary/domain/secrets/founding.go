package secrets

import (
	"context"
	"encoding/json"

	"github.com/jptrs93/goutil/erru"
	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/founding"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

const foundingMasterAAD = "opendeploy-migration:master"

func (m *Manager) prepareLocked(code string) ([]byte, error) {
	var sealErr error
	prepared := founding.Prepare(code, m.nodeID, func(master []byte) founding.Sealed {
		ct, nonce, err := aeadSeal(m.smk, master, []byte(foundingMasterAAD))
		sealErr = err
		Zero(master)
		return founding.Sealed{SmkVersion: m.version, Nonce: nonce, Ciphertext: ct}
	})
	if sealErr != nil {
		return nil, sealErr
	}
	return json.Marshal(prepared)
}

func (m *Manager) PrepareMigration(code string) error {
	m.mu.Lock()
	defer m.mu.Unlock()
	if m.smk == nil {
		return ErrLocked
	}
	id, smk, _, err := openRootKey(m.q, code)
	if err != nil {
		return err
	}
	Zero(smk)
	prepared, err := m.prepareLocked(code)
	if err != nil {
		return err
	}
	return m.q.SetMigrationFounding(context.Background(), id, prepared)
}

func Founding(q *pq.Queries) (founding.Prepared, bool) {
	row := erru.Must(q.GetMigrationFounding(context.Background()))
	if row == nil {
		return founding.Prepared{}, false
	}
	for _, k := range unrevokedRootKeys(q) {
		if k.Key.ID == row.RootKeyID {
			var p founding.Prepared
			if err := json.Unmarshal(row.Data, &p); err != nil {
				panic(err)
			}
			return p, true
		}
	}
	return founding.Prepared{}, false
}

// PreparedFounding is the founding record as stored, whatever became of the
// root key that made it. The storage migration reads it once the history is
// rewritten: the rewritten history stays founded on it.
func PreparedFounding(q *pq.Queries) (founding.Prepared, bool) {
	row := erru.Must(q.GetMigrationFounding(context.Background()))
	if row == nil {
		return founding.Prepared{}, false
	}
	var p founding.Prepared
	if err := json.Unmarshal(row.Data, &p); err != nil {
		panic(err)
	}
	return p, true
}

// FoundingMaster opens the master of the new format the founding record
// holds sealed.
func (m *Manager) FoundingMaster(p founding.Prepared) (founding.Master, error) {
	m.mu.RLock()
	defer m.mu.RUnlock()
	if m.smk == nil {
		return founding.Master{}, ErrLocked
	}
	raw, err := aeadOpen(m.smk, p.SealedMaster.Ciphertext, p.SealedMaster.Nonce, []byte(foundingMasterAAD))
	if err != nil {
		return founding.Master{}, err
	}
	return founding.MasterFromBytes(raw), nil
}

// OpenSealed returns the value of one version of a secret as the write log
// holds it sealed. The engine calls it while a method of the manager holds
// mu and waits for its write, so it reads the key as the seal does.
func (m *Manager) OpenSealed(secretID uint64, sealed apigen.SealedSecret) ([]byte, error) {
	key := m.key.Load()
	if key == nil {
		return nil, ErrLocked
	}
	return aeadOpen(key.smk, sealed.Ciphertext, sealed.Nonce, secretAAD(secretID))
}
