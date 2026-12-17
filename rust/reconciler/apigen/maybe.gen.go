// Forked from cleanproto output. Maintained locally for the reconciler.
package apigen

import (
	"encoding/json"
	"reflect"
)

// Maybe separates absence from a present zero value. Its zero value is absent.
// Maybe is emitted once per generated package, keeping generated code standalone.
// Value is ignored when Present is false.
type Maybe[T any] struct {
	Value   T
	Present bool
}

// IsZero supports encoding/json's omitzero option.
func (m Maybe[T]) IsZero() bool { return !m.Present }
func (m Maybe[T]) MarshalJSON() ([]byte, error) {
	if !m.Present {
		return []byte("null"), nil
	}
	// Custom marshalers start a fresh encoding/json traversal. Validate generated
	// payloads first, including recursive pointers, so a cycle cannot recurse
	// through successive Maybe marshalers indefinitely.
	if v, ok := any(m.Value).(interface{ Validate() error }); ok {
		if err := v.Validate(); err != nil {
			return nil, err
		}
	} else if v, ok := any(&m.Value).(interface{ Validate() error }); ok {
		if err := v.Validate(); err != nil {
			return nil, err
		}
	}
	v := reflect.ValueOf(m.Value)
	if v.IsValid() && v.Kind() == reflect.Slice && v.IsNil() {
		return json.Marshal(reflect.MakeSlice(v.Type(), 0, 0).Interface())
	}
	if v.IsValid() && v.Kind() == reflect.Map && v.IsNil() {
		return json.Marshal(reflect.MakeMap(v.Type()).Interface())
	}
	return json.Marshal(m.Value)
}

// JSON null denotes absence. Use a wrapper message to model a selected null payload.
func (m *Maybe[T]) UnmarshalJSON(b []byte) error {
	if string(b) == "null" {
		*m = Maybe[T]{}
		return nil
	}
	var v T
	if err := json.Unmarshal(b, &v); err != nil {
		return err
	}
	*m = Maybe[T]{Value: v, Present: true}
	return nil
}
