package apigen2

import (
	"bytes"
	"crypto/sha256"
	"encoding/binary"
	"errors"
	"reflect"
)

func (s ControlStatement) Digest() ([32]byte, error) {
	raw, err := record(reflect.ValueOf(s), "whole")
	if err != nil {
		return [32]byte{}, err
	}
	return sha256.Sum256(append([]byte("OpenDeploy/control/v1"), raw...)), nil
}

type Mutation struct {
	Header MutationHeader
	Value  Entity // nil for a deletion
}

type Event struct {
	Header    EventHeader
	Mutations []Mutation
	Signature []byte
}

type Block struct {
	Seq            uint64
	Epoch          uint64
	Time           int64
	Core, Reported []Event
	Seal           BlockSeal
}

func (h EventHeader) Encode() ([]byte, error) { return record(reflect.ValueOf(h), "whole") }

func DecodeHeader(b []byte) (EventHeader, error) {
	var h EventHeader
	if err := readRecord(reflect.ValueOf(&h).Elem(), b, "whole"); err != nil {
		return h, err
	}
	raw, err := h.Encode()
	if err != nil || !bytes.Equal(raw, b) {
		return h, malformed
	}
	return h, nil
}

// The parts of a split record follow the body hash in the commitment. A
// custodial secret and a recovery copy add the parts that outlive a keeper
// re-seal, as split of rust/crates/datamodel/src/redacted.rs does.
func parts(t EntityType, payload []byte) ([][32]byte, error) {
	hidden, _, err := Parts(payload)
	if err != nil {
		return nil, err
	}
	out := [][32]byte{sha256.Sum256(hidden)}
	e, err := Decode(t, payload)
	if err != nil {
		return nil, err
	}
	switch v := e.(type) {
	case *Secret:
		if v.Value != nil || v.Sealed == nil {
			return nil, errors.New("expected sealed secret")
		}
		if c := v.Sealed.CustodialSealed; c != nil {
			out = append(out, sha256.Sum256(binary.AppendUvarint(nil, c.KeyID)), sha256.Sum256(c.EncryptedValue), c.WrapHash)
		}
	case *CustodialKeyRecovery:
		if v.Material.Standard == nil {
			return nil, errors.New("expected standard recovery")
		}
		wrap, err := record(reflect.ValueOf(v.Material.Standard.WrappedPrivateKey), "whole")
		if err != nil {
			return nil, err
		}
		out = append(out, sha256.Sum256(wrap))
	}
	return out, nil
}

func MutationHash(h MutationHeader, payload []byte) ([32]byte, error) {
	t := EntityType(h.EntityType)
	header, err := record(reflect.ValueOf(h), "whole")
	if err != nil {
		return [32]byte{}, err
	}
	a := sha256.Sum256(header)
	b := sha256.Sum256(nil)
	if h.Kind != MutationKindDelete {
		if t.Split() {
			_, visible, err := Parts(payload)
			if err != nil {
				return [32]byte{}, err
			}
			ps, err := parts(t, payload)
			if err != nil {
				return [32]byte{}, err
			}
			visibleHash := sha256.Sum256(blob(nil, 1, visible))
			commitment := append([]byte("OpenDeploy/parts/v2"), visibleHash[:]...)
			for _, p := range ps {
				commitment = append(commitment, p[:]...)
			}
			b = sha256.Sum256(commitment)
		} else {
			b = sha256.Sum256(blob(nil, 1, payload))
		}
	}
	return sha256.Sum256(append(a[:], b[:]...)), nil
}

func EventHash(header []byte, mutations [][32]byte, signature []byte) [32]byte {
	h := sha256.New()
	a := sha256.Sum256(header)
	h.Write(a[:])
	for _, m := range mutations {
		h.Write(m[:])
	}
	s := sha256.Sum256(signature)
	h.Write(s[:])
	return [32]byte(h.Sum(nil))
}

func StreamHash(previous [32]byte, tag uint32, seq uint64, at int64, events [][32]byte) [32]byte {
	if len(events) == 0 {
		return previous
	}
	h := sha256.New()
	h.Write(previous[:])
	h.Write(binary.BigEndian.AppendUint32(nil, tag))
	h.Write(binary.BigEndian.AppendUint64(nil, seq))
	h.Write(binary.BigEndian.AppendUint64(nil, uint64(at)))
	for _, e := range events {
		h.Write(e[:])
	}
	return [32]byte(h.Sum(nil))
}

// EncodeUnsigned includes the replayed stream heads without a seal signature.
func (b Block) EncodeUnsigned() ([]byte, error) {
	out := integer(nil, 1, b.Seq)
	out = integer(out, 2, b.Epoch)
	for i, stream := range [][]Event{b.Core, b.Reported} {
		if len(stream) == 0 {
			continue
		}
		var events []byte
		for _, event := range stream {
			h, err := event.Header.Encode()
			if err != nil {
				return nil, err
			}
			var changes []byte
			for _, m := range event.Mutations {
				mh, err := record(reflect.ValueOf(m.Header), "whole")
				if err != nil {
					return nil, err
				}
				data := blob(nil, 1, mh)
				if m.Value != nil {
					payload, err := Encode(m.Value)
					if err != nil {
						return nil, err
					}
					if !m.Value.EntityType().Split() {
						payload = blob(nil, 1, payload)
					}
					data = blob(data, 2, payload)
				}
				changes = blob(changes, 0, data)
			}
			body := blob(blob(nil, 1, h), 2, changes)
			if len(event.Signature) > 0 {
				body = blob(body, 3, event.Signature)
			}
			events = blob(events, 0, body)
		}
		out = blob(out, uint64(3+i), blob(nil, 1, events))
	}
	out = integer(out, 5, uint64(b.Time<<1)^uint64(b.Time>>63))
	seal, err := record(reflect.ValueOf(&b.Seal).Elem(), "whole")
	if err != nil {
		return nil, err
	}
	if len(seal) > 0 {
		out = blob(out, 6, seal)
	}
	return out, nil
}

func integer(b []byte, tag, v uint64) []byte {
	if v == 0 {
		return b
	}
	return binary.AppendUvarint(binary.AppendUvarint(b, tag<<3), v)
}

func (m WriteMetadata) Encode() ([]byte, error) { return record(reflect.ValueOf(m), "whole") }
