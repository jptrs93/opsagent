package custody

import (
	"bytes"
	"encoding/binary"
)

func present(out []byte, tag, v uint64) []byte {
	return binary.AppendUvarint(binary.AppendUvarint(out, tag<<3), v)
}

func number(out []byte, tag, v uint64) []byte {
	if v == 0 {
		return out
	}
	return present(out, tag, v)
}

func blob(out []byte, tag uint64, b []byte) []byte {
	out = binary.AppendUvarint(binary.AppendUvarint(out, tag<<3|2), uint64(len(b)))
	return append(out, b...)
}

func optional(out []byte, tag uint64, b []byte) []byte {
	if len(b) == 0 {
		return out
	}
	return blob(out, tag, b)
}

// A fixed array that is all zero is left out of its record, as an empty
// field is. An all-zero origin therefore has no bytes in the encoded wrap.
func array(out []byte, tag uint64, b []byte) []byte {
	if bytes.Equal(b, make([]byte, len(b))) {
		return out
	}
	return blob(out, tag, b)
}

func zigzag(v int64) uint64 { return uint64(v<<1) ^ uint64(v>>63) }

func fields(b []byte) (map[uint64][]byte, bool) {
	out := map[uint64][]byte{}
	for len(b) > 0 {
		key, n := binary.Uvarint(b)
		if n <= 0 || key&7 != 2 {
			return nil, false
		}
		b = b[n:]
		size, n := binary.Uvarint(b)
		if n <= 0 || size > uint64(len(b)-n) {
			return nil, false
		}
		out[key>>3] = b[n : n+int(size)]
		b = b[n+int(size):]
	}
	return out, true
}

func (k Key) record() []byte {
	out := number(nil, 1, k.ID)
	if k.SpaceID != nil {
		out = present(out, 2, *k.SpaceID)
	}
	out = number(out, 3, k.Epoch)
	return blob(out, 4, blob(nil, 2, array(nil, 1, k.PublicKey)))
}

func (k Key) Encode() []byte {
	return blob(present(array(nil, 1, k.Cluster), 2, suiteStandard), 3, k.record())
}

func (w Wrap) Encode() []byte {
	out := array(nil, 1, w.Point)
	out = optional(out, 2, w.Ciphertext)
	out = array(out, 3, w.Challenge)
	out = array(out, 4, w.Response)
	return array(out, 6, w.Origin)
}

func decodeWrap(b []byte) (Wrap, bool) {
	f, ok := fields(b)
	if !ok {
		return Wrap{}, false
	}
	w := Wrap{Point: f[1], Ciphertext: f[2], Challenge: f[3], Response: f[4], Origin: f[6]}
	for _, field := range []*[]byte{&w.Point, &w.Challenge, &w.Response, &w.Origin} {
		if *field == nil {
			*field = make([]byte, 32)
		}
		if len(*field) != 32 {
			return Wrap{}, false
		}
	}
	return w, bytes.Equal(w.Encode(), b)
}

func (w AsymmetricWrap) Encode() []byte {
	return optional(optional(optional(nil, 1, w.Encapsulation), 2, w.Nonce), 3, w.Ciphertext)
}

func symmetricWrap(nonce, ciphertext []byte) []byte {
	return blob(blob(nil, 1, nonce), 2, ciphertext)
}

func (t MintTerms) Encode() []byte {
	out := array(nil, 1, t.Cluster)
	out = number(out, 2, t.Leader)
	out = number(out, 3, t.LeadershipEpoch)
	out = number(out, 4, t.AssignmentID)
	out = present(out, 5, suiteStandard)
	out = number(out, 6, t.KeyID)
	if t.SpaceID != nil {
		out = present(out, 7, *t.SpaceID)
	}
	out = number(out, 8, t.KeyEpoch)
	out = number(out, 9, t.RootID)
	out = array(out, 10, t.RecoveryKeyHash)
	return array(out, 12, t.Attempt)
}

func (c Contribution) Encode() []byte {
	offer := blob(blob(nil, 1, c.Terms.Encode()), 2, c.OfferSignature)
	proof := array(array(nil, 1, c.Proof.Challenge), 2, c.Proof.Response)
	out := blob(nil, 2, offer)
	out = array(out, 3, c.CustodianPoint)
	out = blob(out, 4, proof)
	return array(out, 5, c.RecoveryHash)
}
