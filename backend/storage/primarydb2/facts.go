package primarydb2

import (
	"context"
	"crypto/sha256"
	"database/sql"
	"encoding/binary"
	"errors"
	"maps"
	"slices"

	dm "github.com/jptrs93/opsagent/backend/apigen2"
)

// The Rust state root commits to every retained version, including deletes.
// Import never prunes, so the two pruning counters always remain zero.
type seriesFacts struct {
	Next uint64
	Sum  [32]byte
}

type facts map[dm.EntityType]seriesFacts

func loadFacts(ctx context.Context, tx *sql.Tx) (facts, error) {
	rows, err := tx.QueryContext(ctx, "SELECT entity_type,next_id,group_hash FROM series")
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	f := facts{}
	for rows.Next() {
		var t dm.EntityType
		var n uint64
		var sum []byte
		if err := rows.Scan(&t, &n, &sum); err != nil {
			return nil, err
		}
		if len(sum) != 32 {
			return nil, errors.New("invalid series hash")
		}
		f[t] = seriesFacts{n, [32]byte(sum)}
	}
	return f, rows.Err()
}

func (f facts) add(accept dm.Acceptance, event dm.EventHeader, h dm.MutationHeader, payload []byte) error {
	author := dm.Authorship{
		AuthorKind: event.AuthorKind,
		Author:     event.Author,
		Session:    (*dm.AuthorshipSession)(event.Session),
		Version:    h.Version,
		Time:       event.AuthorTime,
	}
	metadata, err := (dm.WriteMetadata{Acceptance: accept, Authorship: author}).Encode()
	if err != nil {
		return err
	}
	var data [76]byte
	binary.LittleEndian.PutUint64(data[:8], h.EntityID)
	binary.LittleEndian.PutUint32(data[8:12], h.Version)
	meta, value := sha256.Sum256(metadata), sha256.Sum256(payload)
	copy(data[12:44], meta[:])
	copy(data[44:], value[:])
	digest := sha256.Sum256(data[:])
	t := dm.EntityType(h.EntityType)
	s := f[t]
	s.Next = max(s.Next, h.EntityID+1)
	var carry uint16
	for i, b := range digest {
		carry += uint16(b) + uint16(s.Sum[i])
		s.Sum[i] = byte(carry)
		carry >>= 8
	}
	f[t] = s
	return nil
}

func (f facts) root(reported bool) [32]byte {
	hash := sha256.New()
	for _, t := range slices.Sorted(maps.Keys(f)) {
		if t.Reported() != reported {
			continue
		}
		s := f[t]
		var data [56]byte
		copy(data[:], s.Sum[:])
		binary.BigEndian.PutUint64(data[32:], s.Next)
		digest := sha256.Sum256(data[:])
		hash.Write(binary.BigEndian.AppendUint32(nil, uint32(t)))
		hash.Write(digest[:])
	}
	return [32]byte(hash.Sum(nil))
}
