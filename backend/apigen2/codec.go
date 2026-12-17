// Package apigen2 contains the logical entities of datamodel/model.root.
// The SQLite log uses the same native records as the Rust engine.
package apigen2

import (
	"bytes"
	"encoding/binary"
	"errors"
	"fmt"
	"maps"
	"reflect"
	"slices"
	"strconv"
	"sync"
	"unicode/utf8"
)

var malformed = errors.New("malformed entity record")

// A split union selects the same arm on both sides. One arm body can be empty.
type field struct {
	tag  uint64
	side string
	arm  bool
}

var records sync.Map // reflect.Type -> []field

func fields(t reflect.Type) []field {
	if f, ok := records.Load(t); ok {
		return f.([]field)
	}
	fs := make([]field, t.NumField())
	for i := range fs {
		tags := t.Field(i).Tag
		tag, arm := tags.Lookup("arm")
		if !arm {
			tag = tags.Get("field")
		}
		n, err := strconv.ParseUint(tag, 10, 32)
		if err != nil {
			panic(err)
		}
		fs[i] = field{n, tags.Get("side"), arm}
	}
	records.Store(t, fs)
	return fs
}

func blob(out []byte, tag uint64, b []byte) []byte {
	if tag != 0 {
		out = binary.AppendUvarint(out, tag<<3|2)
	}
	out = binary.AppendUvarint(out, uint64(len(b)))
	return append(out, b...)
}

func Encode(e Entity) ([]byte, error) {
	v := reflect.ValueOf(e).Elem()
	if !e.EntityType().Split() {
		return record(v, "whole")
	}
	hidden, err := record(v, "redacted")
	if err != nil {
		return nil, err
	}
	visible, err := record(v, "unredacted")
	if err != nil {
		return nil, err
	}
	return blob(blob(nil, 2, hidden), 3, visible), nil
}

func record(v reflect.Value, side string) ([]byte, error) {
	var out []byte
	fs := fields(v.Type())
	for i, f := range fs {
		x := v.Field(i)
		if x.Kind() == reflect.Pointer && x.IsNil() {
			continue
		}
		child := "whole"
		if side != "whole" {
			if f.side == "both" {
				child = side
			} else if f.side != side {
				if f.arm {
					out = blob(out, f.tag, nil)
				}
				continue
			}
		}
		var err error
		out, err = put(out, f.tag, x, child)
		if err != nil {
			return nil, err
		}
	}
	if len(fs) > 0 && fs[0].arm {
		count := 0
		for i := range fs {
			if !v.Field(i).IsNil() {
				count++
			}
		}
		if count != 1 {
			return nil, fmt.Errorf("%s requires one alternative", v.Type())
		}
	}
	return out, nil
}

// Tag zero denotes a collection item. Options and union arms retain zeroes.
func put(out []byte, tag uint64, x reflect.Value, side string) ([]byte, error) {
	present := x.Kind() == reflect.Pointer || tag == 0
	if x.Kind() == reflect.Pointer {
		x = x.Elem()
	}
	var n uint64
	var b []byte
	var err error
	switch x.Kind() {
	case reflect.Uint8, reflect.Uint32, reflect.Uint64:
		n = x.Uint()
	case reflect.Int32, reflect.Int64:
		n = uint64(x.Int()<<1) ^ uint64(x.Int()>>63)
	case reflect.Bool:
		if x.Bool() {
			n = 1
		}
	default:
		switch x.Kind() {
		case reflect.String:
			b = []byte(x.String())
		case reflect.Array:
			if !present && x.IsZero() {
				return out, nil
			}
			b = x.Bytes()
		case reflect.Slice:
			if x.Type().Elem().Kind() == reflect.Uint8 {
				b = x.Bytes()
				break
			}
			for i := 0; i < x.Len(); i++ {
				b, err = put(b, 0, x.Index(i), "whole")
				if err != nil {
					return nil, err
				}
			}
		case reflect.Map:
			env := x.Interface().(map[string]ContainerRuntimeEnvVars)
			for _, k := range slices.Sorted(maps.Keys(env)) {
				b = blob(b, 0, []byte(k))
				b, err = put(b, 0, x.MapIndex(reflect.ValueOf(k)), "whole")
				if err != nil {
					return nil, err
				}
			}
		case reflect.Struct:
			b, err = record(x, side)
			if err != nil {
				return nil, err
			}
		default:
			panic(x.Type())
		}
		if !present && len(b) == 0 {
			return out, nil
		}
		return blob(out, tag, b), nil
	}
	if !present && n == 0 {
		return out, nil
	}
	if tag != 0 {
		out = binary.AppendUvarint(out, tag<<3)
	}
	return binary.AppendUvarint(out, n), nil
}

type reader []byte

func (r *reader) number() (uint64, error) {
	n, size := binary.Uvarint(*r)
	if size <= 0 {
		return 0, malformed
	}
	*r = (*r)[size:]
	return n, nil
}

func (r *reader) bytes() (reader, error) {
	n, err := r.number()
	if err != nil || n > uint64(len(*r)) {
		return nil, malformed
	}
	b := (*r)[:n:n]
	*r = (*r)[n:]
	return b, nil
}

func Parts(data []byte) (hidden, visible []byte, err error) {
	r := reader(data)
	if tag, _ := r.number(); tag != 18 {
		return nil, nil, malformed
	}
	if hidden, err = r.bytes(); err != nil {
		return
	}
	if tag, _ := r.number(); tag != 26 {
		return nil, nil, malformed
	}
	if visible, err = r.bytes(); len(r) != 0 {
		err = malformed
	}
	return
}

func Decode(t EntityType, data []byte) (Entity, error) {
	e := t.newEntity()
	if e == nil {
		return nil, fmt.Errorf("unknown entity type %d", t)
	}
	v := reflect.ValueOf(e).Elem()
	if t.Split() {
		hidden, visible, err := Parts(data)
		if err != nil {
			return nil, err
		}
		if err := readRecord(v, hidden, "redacted"); err != nil {
			return nil, err
		}
		if err := readRecord(v, visible, "unredacted"); err != nil {
			return nil, err
		}
	} else if err := readRecord(v, data, "whole"); err != nil {
		return nil, err
	}
	// Also rejects disagreeing partitions, duplicate fields and noncanonical maps.
	canonical, err := Encode(e)
	if err != nil || !bytes.Equal(canonical, data) {
		return nil, malformed
	}
	return e, nil
}

func readRecord(v reflect.Value, r reader, side string) error {
	fs := fields(v.Type())
	for len(r) > 0 {
		key, err := r.number()
		if err != nil {
			return err
		}
		i := slices.IndexFunc(fs, func(f field) bool { return f.tag == key>>3 })
		if i < 0 {
			return malformed
		}
		f, x := fs[i], v.Field(i)
		if x.Kind() == reflect.Pointer {
			if x.IsNil() {
				x.Set(reflect.New(x.Type().Elem()))
			}
			x = x.Elem()
		}
		child := "whole"
		if side != "whole" {
			if f.side == "both" {
				child = side
			} else if f.side != side {
				empty, err := r.bytes()
				if !f.arm || err != nil || len(empty) > 0 {
					return malformed
				}
				continue
			}
		}
		if err := r.get(x, child); err != nil {
			return err
		}
	}
	return nil
}

func (r *reader) get(x reflect.Value, side string) error {
	switch x.Kind() {
	case reflect.Uint8, reflect.Uint32, reflect.Uint64, reflect.Int32, reflect.Int64, reflect.Bool:
		n, err := r.number()
		if err != nil {
			return err
		}
		switch x.Kind() {
		case reflect.Int32, reflect.Int64:
			x.SetInt(int64(n>>1) ^ -int64(n&1))
		case reflect.Bool:
			x.SetBool(n != 0)
		default:
			x.SetUint(n)
		}
		return nil
	}
	b, err := r.bytes()
	if err != nil {
		return err
	}
	switch x.Kind() {
	case reflect.String:
		if !utf8.Valid(b) {
			return malformed
		}
		x.SetString(string(b))
	case reflect.Array:
		if len(b) != x.Len() {
			return malformed
		}
		copy(x.Bytes(), b)
	case reflect.Struct:
		return readRecord(x, b, side)
	case reflect.Slice:
		if x.Type().Elem().Kind() == reflect.Uint8 {
			x.SetBytes(bytes.Clone(b))
			break
		}
		for len(b) > 0 {
			item := reflect.New(x.Type().Elem()).Elem()
			if err := b.get(item, "whole"); err != nil {
				return err
			}
			x.Set(reflect.Append(x, item))
		}
	case reflect.Map:
		x.Set(reflect.MakeMap(x.Type()))
		for len(b) > 0 {
			key, err := b.bytes()
			if err != nil {
				return err
			}
			item := reflect.New(x.Type().Elem()).Elem()
			if err := b.get(item, "whole"); err != nil {
				return err
			}
			x.SetMapIndex(reflect.ValueOf(string(key)), item)
		}
	default:
		panic(x.Type())
	}
	return nil
}
