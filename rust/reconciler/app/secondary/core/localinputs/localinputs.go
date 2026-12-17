// Package localinputs seals runtime inputs under this machine's key before
// handing them to the Rust worker for storage. A missing or unreadable cache
// entry requires fetching that input again. Access to both the machine key
// and the worker database allows reading cached inputs.
package localinputs

import (
	"context"
	"fmt"
	"log/slog"
	"strconv"
	"time"

	"github.com/jptrs93/goutil/logu"
	"github.com/jptrs93/opsagent/rust/reconciler/apigen"
	"github.com/jptrs93/opsagent/rust/reconciler/lib/machinekey"
)

// DB is the storage passthrough for the local_runtime_inputs table. It only
// ever sees sealed rows.
type DB interface {
	ListLocalRuntimeInputs() []Row
	UpsertLocalRuntimeInput(Row)
	DeleteLocalRuntimeInput(kind, refID, refVersion int64)
}

// Store implements runtimeinputs.Persistence.
type Store struct {
	// ctx is the component root logging context, derived from the caller's
	// context at Open.
	ctx context.Context
	db  DB
	key []byte
}

// Open loads this node's machine key, establishing one on first use, and
// returns a Store bound to it.
//
// Establishing on a missing key is correct here and would not be on the
// primary: a node that has never had a key and one whose key was lost want the
// same thing, because every value the key protects can be refetched. Rows sealed
// under a superseded key simply stop opening and are dropped by Load.
func Open(ctx context.Context, db DB, provider machinekey.Provider) (*Store, error) {
	ctx = logu.AddTag(ctx, "LocalInputs")
	key, err := provider.Load()
	if err != nil || len(key) != machinekey.KeyLen {
		if err == nil {
			err = fmt.Errorf("machine key is %d bytes, want %d", len(key), machinekey.KeyLen)
		}
		slog.InfoContext(ctx, "localinputs: establishing a new machine key", "err", err)
		if key, err = provider.Establish(); err != nil {
			return nil, fmt.Errorf("establishing machine key: %w", err)
		}
	}
	return &Store{ctx: ctx, db: db, key: key}, nil
}

// LoadRuntimeInputs returns every locally stored secret and plain value.
//
// A row that will not open is dropped rather than failing the load: it means the
// machine key changed, and the value is refetchable. Failing here instead would
// wedge secondary startup on recoverable local damage.
func (s *Store) LoadRuntimeInputs() (secrets, plainValues map[apigen.ValueRef]string, err error) {
	secrets = map[apigen.ValueRef]string{}
	plainValues = map[apigen.ValueRef]string{}
	dropped := 0
	for _, row := range s.db.ListLocalRuntimeInputs() {
		plaintext, openErr := machinekey.Open(s.key, row.Ciphertext, row.Nonce, aad(row.Kind, row.RefID, row.RefVersion))
		if openErr != nil {
			s.db.DeleteLocalRuntimeInput(row.Kind, row.RefID, row.RefVersion)
			dropped++
			continue
		}
		ref := rowRef(row)
		switch row.Kind {
		case KindSecret:
			secrets[ref] = string(plaintext)
		case KindPlainValue:
			plainValues[ref] = string(plaintext)
		default:
			s.db.DeleteLocalRuntimeInput(row.Kind, row.RefID, row.RefVersion)
			dropped++
		}
	}
	if dropped > 0 {
		slog.WarnContext(s.ctx, fmt.Sprintf("localinputs: dropped %d undecryptable local runtime inputs; they will be refetched from the primary", dropped))
	}
	return secrets, plainValues, nil
}

func (s *Store) StoreRuntimeInputs(secrets, plainValues map[apigen.ValueRef]string) error {
	if err := s.storeKind(KindSecret, secrets); err != nil {
		return err
	}
	return s.storeKind(KindPlainValue, plainValues)
}

func (s *Store) storeKind(kind int64, values map[apigen.ValueRef]string) error {
	now := time.Now().UnixMilli()
	for ref, value := range values {
		ciphertext, nonce, err := machinekey.Seal(s.key, []byte(value), aad(kind, int64(ref.ID), int64(ref.Version)))
		if err != nil {
			return fmt.Errorf("sealing runtime input kind %d ref %s: %w", kind, ref, err)
		}
		s.db.UpsertLocalRuntimeInput(Row{
			Kind:       kind,
			RefID:      int64(ref.ID),
			RefVersion: int64(ref.Version),
			Ciphertext: ciphertext,
			Nonce:      nonce,
			FetchedAt:  now,
		})
	}
	return nil
}

// RetainRuntimeInputs deletes every stored value whose ref is absent from the
// given keep sets, and reports how many rows it removed.
func (s *Store) RetainRuntimeInputs(secrets, plainValues map[apigen.ValueRef]struct{}) (int, error) {
	removed := 0
	for _, row := range s.db.ListLocalRuntimeInputs() {
		keep := false
		switch row.Kind {
		case KindSecret:
			_, keep = secrets[rowRef(row)]
		case KindPlainValue:
			_, keep = plainValues[rowRef(row)]
		}
		if keep {
			continue
		}
		s.db.DeleteLocalRuntimeInput(row.Kind, row.RefID, row.RefVersion)
		removed++
	}
	return removed, nil
}

func rowRef(row Row) apigen.ValueRef {
	return apigen.ValueRef{ID: uint64(row.RefID), Version: uint32(row.RefVersion)}
}

// aad binds a row's kind, id, and version into its tag, so a ciphertext cannot
// be moved to another value or reinterpreted as another kind.
func aad(kind, refID, refVersion int64) []byte {
	return []byte("opendeploy-local-runtime-input:" + strconv.FormatInt(kind, 10) + ":" + strconv.FormatInt(refID, 10) + ":" + strconv.FormatInt(refVersion, 10))
}
