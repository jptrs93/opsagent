package datamodel

import (
	"errors"
	"math"
)

var ErrMalformed = errors.New("malformed")

const (
	wireVarint = 0
	wireLen    = 2
)

func PutVarint(out []byte, value uint64) []byte {
	for value >= 0x80 {
		out = append(out, byte(value)|0x80)
		value >>= 7
	}
	return append(out, byte(value))
}

func PutVarintField(out []byte, tag uint32, value uint64) []byte {
	out = PutVarint(out, uint64(tag)<<3|wireVarint)
	return PutVarint(out, value)
}

func PutLenField(out []byte, tag uint32, bytes []byte) []byte {
	out = PutVarint(out, uint64(tag)<<3|wireLen)
	return PutLenPrefixed(out, bytes)
}

func PutLenPrefixed(out []byte, bytes []byte) []byte {
	out = PutVarint(out, uint64(len(bytes)))
	return append(out, bytes...)
}

func Zigzag(value int64) uint64 {
	return uint64(value<<1) ^ uint64(value>>63)
}

func Unzigzag(value uint64) int64 {
	return int64(value>>1) ^ -int64(value&1)
}

type Reader struct {
	Bytes []byte
}

func (r *Reader) IsEmpty() bool {
	return len(r.Bytes) == 0
}

func (r *Reader) Len() int {
	return len(r.Bytes)
}

func (r *Reader) Finish() error {
	if len(r.Bytes) != 0 {
		return ErrMalformed
	}
	return nil
}

func (r *Reader) Varint() (uint64, error) {
	var value uint64
	for at := 0; at < len(r.Bytes) && at < 10; at++ {
		b := r.Bytes[at]
		part := uint64(b & 0x7f)
		if at == 9 && part > 1 {
			return 0, ErrMalformed
		}
		value |= part << (7 * at)
		if b&0x80 == 0 {
			if at > 0 && b == 0 {
				return 0, ErrMalformed
			}
			r.Bytes = r.Bytes[at+1:]
			return value, nil
		}
	}
	return 0, ErrMalformed
}

func (r *Reader) LenPrefixed() ([]byte, error) {
	length, err := r.Varint()
	if err != nil {
		return nil, err
	}
	if length > uint64(len(r.Bytes)) {
		return nil, ErrMalformed
	}
	bytes := r.Bytes[:length:length]
	r.Bytes = r.Bytes[length:]
	return bytes, nil
}

func (r *Reader) VarintField(tag uint32) (value uint64, present bool, err error) {
	present, err = r.atField(tag, wireVarint)
	if err != nil || !present {
		return 0, false, err
	}
	value, err = r.Varint()
	return value, err == nil, err
}

func (r *Reader) LenField(tag uint32) (bytes []byte, present bool, err error) {
	present, err = r.atField(tag, wireLen)
	if err != nil || !present {
		return nil, false, err
	}
	bytes, err = r.LenPrefixed()
	return bytes, err == nil, err
}

func (r *Reader) atField(tag uint32, wireType uint64) (bool, error) {
	if len(r.Bytes) == 0 {
		return false, nil
	}
	ahead := Reader{Bytes: r.Bytes}
	key, err := ahead.Varint()
	if err != nil {
		return false, err
	}
	found := key >> 3
	if found > uint64(tag) {
		return false, nil
	}
	if found < uint64(tag) || key&7 != wireType {
		return false, ErrMalformed
	}
	r.Bytes = ahead.Bytes
	return true, nil
}

func (r *Reader) nonzero(tag uint32) (uint64, error) {
	value, present, err := r.VarintField(tag)
	if err != nil {
		return 0, err
	}
	if present && value == 0 {
		return 0, ErrMalformed
	}
	return value, nil
}

func (r *Reader) nonzeroU32(tag uint32) (uint32, error) {
	value, err := r.nonzero(tag)
	if err != nil {
		return 0, err
	}
	return u32Of(value)
}

func (r *Reader) nonempty(tag uint32) ([]byte, error) {
	bytes, present, err := r.LenField(tag)
	if err != nil {
		return nil, err
	}
	if present && len(bytes) == 0 {
		return nil, ErrMalformed
	}
	return bytes, nil
}

func (r *Reader) nonzeroArray32(tag uint32) ([32]byte, error) {
	var array [32]byte
	bytes, present, err := r.LenField(tag)
	if err != nil || !present {
		return array, err
	}
	if len(bytes) != 32 {
		return array, ErrMalformed
	}
	copy(array[:], bytes)
	if array == [32]byte{} {
		return array, ErrMalformed
	}
	return array, nil
}

func u32Of(value uint64) (uint32, error) {
	if value > math.MaxUint32 {
		return 0, ErrMalformed
	}
	return uint32(value), nil
}

func u32List(packed []byte) ([]uint32, error) {
	var list []uint32
	items := Reader{Bytes: packed}
	for !items.IsEmpty() {
		value, err := items.Varint()
		if err != nil {
			return nil, err
		}
		item, err := u32Of(value)
		if err != nil {
			return nil, err
		}
		list = append(list, item)
	}
	return list, nil
}

func putU32List(out []byte, tag uint32, list []uint32) []byte {
	if len(list) == 0 {
		return out
	}
	var packed []byte
	for _, item := range list {
		packed = PutVarint(packed, uint64(item))
	}
	return PutLenField(out, tag, packed)
}
