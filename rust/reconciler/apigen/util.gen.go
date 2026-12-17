// Forked from cleanproto output. Maintained locally for the reconciler.

package apigen

import (
	"errors"
	"io"
	"math"
	"time"
	"unicode/utf8"
)

var errInvalidWireType = errors.New("invalid wire type")
var errInvalidUTF8 = errors.New("invalid UTF-8")

func ConsumeTag(b []byte) ([]byte, Number, Type, error) {
	num, typ, n := consumeTag(b)
	if err := ParseError(n); err != nil {
		return nil, 0, 0, err
	}
	return b[n:], num, typ, nil
}

func SkipFieldValue(b []byte, num Number, typ Type) ([]byte, error) {
	n := ConsumeFieldValue(num, typ, b)
	if err := ParseError(n); err != nil {
		return nil, err
	}
	return b[n:], nil
}

func ConsumeVarInt32(b []byte, typ Type) ([]byte, int32, error) {
	if typ != VarintType {
		return nil, 0, errInvalidWireType
	}
	v, n := ConsumeVarint(b)
	if err := ParseError(n); err != nil {
		return nil, 0, err
	}
	return b[n:], int32(v), nil
}

func ConsumeVarInt64(b []byte, typ Type) ([]byte, int64, error) {
	if typ != VarintType {
		return nil, 0, errInvalidWireType
	}
	v, n := ConsumeVarint(b)
	if err := ParseError(n); err != nil {
		return nil, 0, err
	}
	return b[n:], int64(v), nil
}

func ConsumeVarUint32(b []byte, typ Type) ([]byte, uint32, error) {
	if typ != VarintType {
		return nil, 0, errInvalidWireType
	}
	v, n := ConsumeVarint(b)
	if err := ParseError(n); err != nil {
		return nil, 0, err
	}
	return b[n:], uint32(v), nil
}

func ConsumeVarUint64(b []byte, typ Type) ([]byte, uint64, error) {
	if typ != VarintType {
		return nil, 0, errInvalidWireType
	}
	v, n := ConsumeVarint(b)
	if err := ParseError(n); err != nil {
		return nil, 0, err
	}
	return b[n:], v, nil
}

func ConsumeBool(b []byte, typ Type) ([]byte, bool, error) {
	if typ != VarintType {
		return nil, false, errInvalidWireType
	}
	v, n := ConsumeVarint(b)
	if err := ParseError(n); err != nil {
		return nil, false, err
	}
	return b[n:], v != 0, nil
}

func ConsumeBytes(b []byte, typ Type) ([]byte, []byte, error) {
	if typ != BytesType {
		return nil, nil, errInvalidWireType
	}
	v, n := consumeBytes(b)
	if err := ParseError(n); err != nil {
		return nil, nil, err
	}
	return b[n:], v, nil
}

func ConsumeString(b []byte, typ Type) ([]byte, string, error) {
	if typ != BytesType {
		return nil, "", errInvalidWireType
	}
	v, n := consumeBytes(b)
	if err := ParseError(n); err != nil {
		return nil, "", err
	}
	if !utf8.Valid(v) {
		return nil, "", errInvalidUTF8
	}
	return b[n:], string(v), nil
}

func ConsumeMessage(b []byte, typ Type) ([]byte, []byte, error) {
	return ConsumeBytes(b, typ)
}

// ---- Everything below is copied/adapted from the google.golang.org/protobuf/encoding/protowire package. ----
// Copyright 2018 The Go Authors. All rights reserved.
// Use of this source code is governed by a BSD-style license.

// Number represents the field number.
type Number int32

const (
	MinValidNumber        Number = 1
	MaxValidNumber        Number = 1<<29 - 1
	DefaultRecursionLimit        = 10000
)

// Type represents the wire type.
type Type int8

const (
	VarintType     Type = 0
	Fixed32Type    Type = 5
	Fixed64Type    Type = 1
	BytesType      Type = 2
	StartGroupType Type = 3
	EndGroupType   Type = 4
)

const (
	_ = -iota
	errCodeTruncated
	errCodeFieldNumber
	errCodeOverflow
	errCodeReserved
	errCodeEndGroup
	errCodeRecursionDepth
)

var (
	errFieldNumber = errors.New("invalid field number")
	errOverflow    = errors.New("variable length integer overflow")
	errReserved    = errors.New("cannot parse reserved wire type")
	errEndGroup    = errors.New("mismatching end group marker")
	errParse       = errors.New("parse error")
)

// ParseError converts an error code into an error value.
// This returns nil if n is a non-negative number.
func ParseError(n int) error {
	if n >= 0 {
		return nil
	}
	switch n {
	case errCodeTruncated:
		return io.ErrUnexpectedEOF
	case errCodeFieldNumber:
		return errFieldNumber
	case errCodeOverflow:
		return errOverflow
	case errCodeReserved:
		return errReserved
	case errCodeEndGroup:
		return errEndGroup
	default:
		return errParse
	}
}

// ConsumeFieldValue parses a field value and returns its length.
// This assumes that the field Number and wire Type have already been parsed.
// This returns a negative length upon an error (see ParseError).
func ConsumeFieldValue(num Number, typ Type, b []byte) (n int) {
	return consumeFieldValueD(num, typ, b, DefaultRecursionLimit)
}

func consumeFieldValueD(num Number, typ Type, b []byte, depth int) (n int) {
	switch typ {
	case VarintType:
		_, n = ConsumeVarint(b)
		return n
	case Fixed32Type:
		_, n = ConsumeFixed32(b)
		return n
	case Fixed64Type:
		_, n = ConsumeFixed64(b)
		return n
	case BytesType:
		_, n = consumeBytes(b)
		return n
	case StartGroupType:
		if depth < 0 {
			return errCodeRecursionDepth
		}
		n0 := len(b)
		for {
			num2, typ2, n := consumeTag(b)
			if n < 0 {
				return n
			}
			b = b[n:]
			if typ2 == EndGroupType {
				if num != num2 {
					return errCodeEndGroup
				}
				return n0 - len(b)
			}

			n = consumeFieldValueD(num2, typ2, b, depth-1)
			if n < 0 {
				return n
			}
			b = b[n:]
		}
	case EndGroupType:
		return errCodeEndGroup
	default:
		return errCodeReserved
	}
}

// AppendTag encodes num and typ as a varint-encoded tag and appends it to b.
func AppendTag(b []byte, num Number, typ Type) []byte {
	return AppendVarint(b, EncodeTag(num, typ))
}

func consumeTag(b []byte) (Number, Type, int) {
	v, n := ConsumeVarint(b)
	if n < 0 {
		return 0, 0, n
	}
	num, typ := DecodeTag(v)
	if num < MinValidNumber {
		return 0, 0, errCodeFieldNumber
	}
	return num, typ, n
}

// AppendVarint appends v to b as a varint-encoded uint64.
func AppendVarint(b []byte, v uint64) []byte {
	switch {
	case v < 1<<7:
		b = append(b, byte(v))
	case v < 1<<14:
		b = append(b,
			byte((v>>0)&0x7f|0x80),
			byte(v>>7))
	case v < 1<<21:
		b = append(b,
			byte((v>>0)&0x7f|0x80),
			byte((v>>7)&0x7f|0x80),
			byte(v>>14))
	case v < 1<<28:
		b = append(b,
			byte((v>>0)&0x7f|0x80),
			byte((v>>7)&0x7f|0x80),
			byte((v>>14)&0x7f|0x80),
			byte(v>>21))
	case v < 1<<35:
		b = append(b,
			byte((v>>0)&0x7f|0x80),
			byte((v>>7)&0x7f|0x80),
			byte((v>>14)&0x7f|0x80),
			byte((v>>21)&0x7f|0x80),
			byte(v>>28))
	case v < 1<<42:
		b = append(b,
			byte((v>>0)&0x7f|0x80),
			byte((v>>7)&0x7f|0x80),
			byte((v>>14)&0x7f|0x80),
			byte((v>>21)&0x7f|0x80),
			byte((v>>28)&0x7f|0x80),
			byte(v>>35))
	case v < 1<<49:
		b = append(b,
			byte((v>>0)&0x7f|0x80),
			byte((v>>7)&0x7f|0x80),
			byte((v>>14)&0x7f|0x80),
			byte((v>>21)&0x7f|0x80),
			byte((v>>28)&0x7f|0x80),
			byte((v>>35)&0x7f|0x80),
			byte(v>>42))
	case v < 1<<56:
		b = append(b,
			byte((v>>0)&0x7f|0x80),
			byte((v>>7)&0x7f|0x80),
			byte((v>>14)&0x7f|0x80),
			byte((v>>21)&0x7f|0x80),
			byte((v>>28)&0x7f|0x80),
			byte((v>>35)&0x7f|0x80),
			byte((v>>42)&0x7f|0x80),
			byte(v>>49))
	case v < 1<<63:
		b = append(b,
			byte((v>>0)&0x7f|0x80),
			byte((v>>7)&0x7f|0x80),
			byte((v>>14)&0x7f|0x80),
			byte((v>>21)&0x7f|0x80),
			byte((v>>28)&0x7f|0x80),
			byte((v>>35)&0x7f|0x80),
			byte((v>>42)&0x7f|0x80),
			byte((v>>49)&0x7f|0x80),
			byte(v>>56))
	default:
		b = append(b,
			byte((v>>0)&0x7f|0x80),
			byte((v>>7)&0x7f|0x80),
			byte((v>>14)&0x7f|0x80),
			byte((v>>21)&0x7f|0x80),
			byte((v>>28)&0x7f|0x80),
			byte((v>>35)&0x7f|0x80),
			byte((v>>42)&0x7f|0x80),
			byte((v>>49)&0x7f|0x80),
			byte((v>>56)&0x7f|0x80),
			1)
	}
	return b
}

// ConsumeVarint parses b as a varint-encoded uint64, reporting its length.
// This returns a negative length upon an error (see ParseError).
func ConsumeVarint(b []byte) (v uint64, n int) {
	var y uint64
	if len(b) <= 0 {
		return 0, errCodeTruncated
	}
	v = uint64(b[0])
	if v < 0x80 {
		return v, 1
	}
	v -= 0x80

	if len(b) <= 1 {
		return 0, errCodeTruncated
	}
	y = uint64(b[1])
	v += y << 7
	if y < 0x80 {
		return v, 2
	}
	v -= 0x80 << 7

	if len(b) <= 2 {
		return 0, errCodeTruncated
	}
	y = uint64(b[2])
	v += y << 14
	if y < 0x80 {
		return v, 3
	}
	v -= 0x80 << 14

	if len(b) <= 3 {
		return 0, errCodeTruncated
	}
	y = uint64(b[3])
	v += y << 21
	if y < 0x80 {
		return v, 4
	}
	v -= 0x80 << 21

	if len(b) <= 4 {
		return 0, errCodeTruncated
	}
	y = uint64(b[4])
	v += y << 28
	if y < 0x80 {
		return v, 5
	}
	v -= 0x80 << 28

	if len(b) <= 5 {
		return 0, errCodeTruncated
	}
	y = uint64(b[5])
	v += y << 35
	if y < 0x80 {
		return v, 6
	}
	v -= 0x80 << 35

	if len(b) <= 6 {
		return 0, errCodeTruncated
	}
	y = uint64(b[6])
	v += y << 42
	if y < 0x80 {
		return v, 7
	}
	v -= 0x80 << 42

	if len(b) <= 7 {
		return 0, errCodeTruncated
	}
	y = uint64(b[7])
	v += y << 49
	if y < 0x80 {
		return v, 8
	}
	v -= 0x80 << 49

	if len(b) <= 8 {
		return 0, errCodeTruncated
	}
	y = uint64(b[8])
	v += y << 56
	if y < 0x80 {
		return v, 9
	}
	v -= 0x80 << 56

	if len(b) <= 9 {
		return 0, errCodeTruncated
	}
	y = uint64(b[9])
	v += y << 63
	if y < 2 {
		return v, 10
	}
	return 0, errCodeOverflow
}

// ConsumeFixed32 parses b as a little-endian uint32, reporting its length.
// This returns a negative length upon an error (see ParseError).
func ConsumeFixed32(b []byte) (v uint32, n int) {
	if len(b) < 4 {
		return 0, errCodeTruncated
	}
	v = uint32(b[0])<<0 | uint32(b[1])<<8 | uint32(b[2])<<16 | uint32(b[3])<<24
	return v, 4
}

// ConsumeFixed64 parses b as a little-endian uint64, reporting its length.
// This returns a negative length upon an error (see ParseError).
func ConsumeFixed64(b []byte) (v uint64, n int) {
	if len(b) < 8 {
		return 0, errCodeTruncated
	}
	v = uint64(b[0])<<0 | uint64(b[1])<<8 | uint64(b[2])<<16 | uint64(b[3])<<24 | uint64(b[4])<<32 | uint64(b[5])<<40 | uint64(b[6])<<48 | uint64(b[7])<<56
	return v, 8
}

// AppendBytes appends v to b as a length-prefixed bytes value.
func AppendBytes(b []byte, v []byte) []byte {
	return append(AppendVarint(b, uint64(len(v))), v...)
}

func consumeBytes(b []byte) (v []byte, n int) {
	m, n := ConsumeVarint(b)
	if n < 0 {
		return nil, n
	}
	if m > uint64(len(b[n:])) {
		return nil, errCodeTruncated
	}
	return b[n:][:m], n + int(m)
}

// DecodeTag decodes the field Number and wire Type from its unified form.
// The Number is -1 if the decoded field number overflows int32.
func DecodeTag(x uint64) (Number, Type) {
	if x>>3 > uint64(math.MaxInt32) {
		return -1, 0
	}
	return Number(x >> 3), Type(x & 7)
}

// EncodeTag encodes the field Number and wire Type into its unified form.
func EncodeTag(num Number, typ Type) uint64 {
	return uint64(num)<<3 | uint64(typ&7)
}

// Elem variants for repeated fields: a zero value is emitted as the field's
// zero encoding rather than skipped, so later elements keep their positions.

func AppendInt64FromTimeElem(b []byte, v time.Time, num Number) []byte {
	if v.IsZero() {
		return AppendInt64Elem(b, 0, num)
	}
	return AppendInt64Elem(b, v.UnixMilli(), num)
}

func ConsumeRepeatedElement[T any](b []byte, typ Type, consume func([]byte, Type) ([]byte, T, error)) ([]byte, T, error) {
	var item T
	var err error
	b, item, err = consume(b, typ)
	if err != nil {
		return nil, item, err
	}
	return b, item, nil
}

func ConsumeBytesCopy(b []byte, typ Type) ([]byte, []byte, error) {
	var v []byte
	var err error
	b, v, err = ConsumeBytes(b, typ)
	if err != nil {
		return nil, nil, err
	}
	return b, append([]byte(nil), v...), nil
}

func AppendStringField(b []byte, v string, num Number) []byte {
	if v == "" {
		return b
	}
	b = AppendTag(b, num, BytesType)
	return AppendBytes(b, []byte(v))
}

func AppendBytesField(b []byte, v []byte, num Number) []byte {
	if len(v) == 0 {
		return b
	}
	b = AppendTag(b, num, BytesType)
	return AppendBytes(b, v)
}

func AppendBoolField(b []byte, v bool, num Number) []byte {
	if !v {
		return b
	}
	b = AppendTag(b, num, VarintType)
	return AppendVarint(b, 1)
}

func AppendInt32Field(b []byte, v int32, num Number) []byte {
	if v == 0 {
		return b
	}
	b = AppendTag(b, num, VarintType)
	return AppendVarint(b, uint64(uint32(v)))
}

func AppendInt32FieldOpt(b []byte, v *int32, num Number) []byte {
	if v == nil {
		return b
	}
	b = AppendTag(b, num, VarintType)
	return AppendVarint(b, uint64(uint32(*v)))
}

func AppendUint32Field(b []byte, v uint32, num Number) []byte {
	if v == 0 {
		return b
	}
	b = AppendTag(b, num, VarintType)
	return AppendVarint(b, uint64(v))
}

func AppendUint32FieldOpt(b []byte, v *uint32, num Number) []byte {
	if v == nil {
		return b
	}
	b = AppendTag(b, num, VarintType)
	return AppendVarint(b, uint64(*v))
}

func AppendInt64Field(b []byte, v int64, num Number) []byte {
	if v == 0 {
		return b
	}
	b = AppendTag(b, num, VarintType)
	return AppendVarint(b, uint64(v))
}

func AppendUint64Field(b []byte, v uint64, num Number) []byte {
	if v == 0 {
		return b
	}
	b = AppendTag(b, num, VarintType)
	return AppendVarint(b, v)
}

// The Elem variants write one element of a non-packed repeated field. Unlike
// the Field helpers they never skip the zero value: every element occupies a
// position, and skipping one shifts all later elements against any parallel
// column.

func AppendStringElem(b []byte, v string, num Number) []byte {
	b = AppendTag(b, num, BytesType)
	return AppendBytes(b, []byte(v))
}

func AppendInt32Elem(b []byte, v int32, num Number) []byte {
	b = AppendTag(b, num, VarintType)
	return AppendInt32Compact(b, v)
}

func AppendInt64Elem(b []byte, v int64, num Number) []byte {
	b = AppendTag(b, num, VarintType)
	return AppendInt64Compact(b, v)
}

func AppendFieldDecorator[T any](appendField func([]byte, T, Number) []byte, num Number) func([]byte, T) []byte {
	return func(b []byte, value T) []byte {
		return appendField(b, value, num)
	}
}

func AppendInt32Compact(b []byte, v int32) []byte {
	return AppendVarint(b, uint64(uint32(v)))
}

func AppendInt64Compact(b []byte, v int64) []byte {
	return AppendVarint(b, uint64(v))
}

func AppendRepeated[T any](b []byte, values []T, appendValue func([]byte, T) []byte) []byte {
	for _, value := range values {
		b = appendValue(b, value)
	}
	return b
}

// ValidationError represents a buf.validate constraint failure on a request payload.
// The Path slice records the path to the offending field, joined with dots when
// rendered (e.g. "user.email" or "items[3].name").
type ValidationError struct {
	Path   []string
	Reason string
}

func (e *ValidationError) Error() string {
	return joinValidationPath(e.Path) + ": " + e.Reason
}

func joinValidationPath(parts []string) string {
	switch len(parts) {
	case 0:
		return ""
	case 1:
		return parts[0]
	}
	n := len(parts) - 1
	for _, p := range parts {
		n += len(p)
	}
	out := make([]byte, 0, n)
	for i, p := range parts {
		if i > 0 && len(p) > 0 && p[0] != '[' {
			out = append(out, '.')
		}
		out = append(out, p...)
	}
	return string(out)
}

func newValidationError(path []string, reason string) *ValidationError {
	return &ValidationError{Path: path, Reason: reason}
}

func wrapValidationError(err error, segment string) error {
	if err == nil {
		return nil
	}
	var ve *ValidationError
	if errors.As(err, &ve) {
		path := make([]string, 0, len(ve.Path)+1)
		path = append(path, segment)
		path = append(path, ve.Path...)
		ve.Path = path
		return ve
	}
	return err
}
