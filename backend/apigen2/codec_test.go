package apigen2

import (
	"bytes"
	"reflect"
	"testing"
)

func TestSplitRoundTrip(t *testing.T) {
	value := &PlainValue{ID: 7, Key: "name", Value: "private value", SpaceID: 5}
	data, err := Encode(value)
	if err != nil {
		t.Fatal(err)
	}
	hidden, visible, err := Parts(data)
	if err != nil || !bytes.Contains(hidden, []byte(value.Value)) || bytes.Contains(visible, []byte(value.Value)) {
		t.Fatal("wrong partition", err)
	}
	decoded, err := Decode(TypePlainValue, data)
	if err != nil || !reflect.DeepEqual(value, decoded) {
		t.Fatal("round trip", err)
	}
	if _, err := Decode(TypePlainValue, append(data, 0)); err == nil {
		t.Fatal("trailing data accepted")
	}
}

func TestUnionPresence(t *testing.T) {
	zero := uint64(0)
	header := EventHeader{AuthorKind: AuthorKindUser, Author: 1, Session: &EventHeaderSession{AgentSessionId: &zero}}
	b, err := header.Encode()
	if err != nil {
		t.Fatal(err)
	}
	result, err := DecodeHeader(b)
	if err != nil || !reflect.DeepEqual(header, result) {
		t.Fatal("lost zero-valued arm", err)
	}
	header.Session.UserSessionId = &zero
	if _, err = header.Encode(); err == nil {
		t.Fatal("two arms allowed")
	}
	header.Session = &EventHeaderSession{}
	if _, err = header.Encode(); err == nil {
		t.Fatal("empty union allowed")
	}
}
