package secrets

import (
	"context"
	"encoding/json"

	"github.com/jptrs93/goutil/erru"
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
