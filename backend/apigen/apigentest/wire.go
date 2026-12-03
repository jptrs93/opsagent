// Package apigentest builds encoded messages a current writer cannot produce,
// for tests that read data written by an earlier release.
package apigentest

import (
	"fmt"

	"github.com/jptrs93/opsagent/backend/apigen"
)

// WithVarint returns the encoded message b with a varint field added to the
// embedded message at path, as a writer that still knew the field encoded it.
func WithVarint(b []byte, field apigen.Number, value uint64, path ...apigen.Number) []byte {
	return with(b, apigen.AppendVarint(apigen.AppendTag(nil, field, apigen.VarintType), value), path)
}

// WithBytes returns the encoded message b with a length-delimited field
// added to the embedded message at path.
func WithBytes(b []byte, field apigen.Number, value []byte, path ...apigen.Number) []byte {
	return with(b, apigen.AppendBytes(apigen.AppendTag(nil, field, apigen.BytesType), value), path)
}

func with(b, added []byte, path []apigen.Number) []byte {
	if len(path) == 0 {
		return append(added, b...)
	}
	var out []byte
	found := false
	for len(b) > 0 {
		rest, num, typ, err := apigen.ConsumeTag(b)
		if err != nil {
			panic(err)
		}
		if num == path[0] && typ == apigen.BytesType {
			after, sub, err := apigen.ConsumeMessage(rest, typ)
			if err != nil {
				panic(err)
			}
			out = apigen.AppendBytes(apigen.AppendTag(out, num, typ), with(sub, added, path[1:]))
			b, found = after, true
			continue
		}
		after, err := apigen.SkipFieldValue(rest, num, typ)
		if err != nil {
			panic(err)
		}
		out = append(out, b[:len(b)-len(after)]...)
		b = after
	}
	if !found {
		panic(fmt.Sprintf("message has no embedded field %d", path[0]))
	}
	return out
}
