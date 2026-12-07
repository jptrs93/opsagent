package webuihandler

import (
	"bytes"
	"context"
	"reflect"
	"testing"
	"time"

	"github.com/jptrs93/opsagent/backend/lib/statetree"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func fillValue(v reflect.Value, depth int) {
	if depth > 8 {
		return
	}
	switch v.Kind() {
	case reflect.Ptr:
		if v.IsNil() {
			v.Set(reflect.New(v.Type().Elem()))
		}
		fillValue(v.Elem(), depth+1)
	case reflect.Struct:
		if v.Type() == reflect.TypeOf(time.Time{}) {
			v.Set(reflect.ValueOf(time.Unix(1700000000, 0).UTC()))
			return
		}
		for i := 0; i < v.NumField(); i++ {
			if v.Type().Field(i).IsExported() {
				fillValue(v.Field(i), depth+1)
			}
		}
	case reflect.Slice:
		if v.Type().Elem().Kind() == reflect.Uint8 {
			v.SetBytes([]byte{7, 8, 9})
			return
		}
		s := reflect.MakeSlice(v.Type(), 1, 1)
		fillValue(s.Index(0), depth+1)
		v.Set(s)
	case reflect.Map:
		m := reflect.MakeMap(v.Type())
		k := reflect.New(v.Type().Key()).Elem()
		fillValue(k, depth+1)
		e := reflect.New(v.Type().Elem()).Elem()
		fillValue(e, depth+1)
		m.SetMapIndex(k, e)
		v.Set(m)
	case reflect.String:
		v.SetString("filled")
	case reflect.Bool:
		v.SetBool(true)
	case reflect.Int, reflect.Int8, reflect.Int16, reflect.Int32, reflect.Int64:
		v.SetInt(7)
	case reflect.Uint, reflect.Uint8, reflect.Uint16, reflect.Uint32, reflect.Uint64:
		v.SetUint(7)
	case reflect.Float32, reflect.Float64:
		v.SetFloat(7)
	}
}

func filledEntity(field int) *apigen.CoreEntity {
	e := &apigen.CoreEntity{}
	fillValue(reflect.ValueOf(&e.Value).Elem().Field(field), 0)
	return e
}

func expectedBrowserEntity(e *apigen.CoreEntity) *apigen.CoreEntity {
	if e.Value.Secret != nil {
		e.Value.Secret.Sealed = apigen.Maybe[apigen.SealedSecret]{}
	}
	if e.Value.User != nil {
		e.Value.User.Authentication = apigen.UserAuthentication{}
		e.Value.User.PasswordHash = apigen.Maybe[string]{}
	}
	if e.Value.AgentSession != nil && e.Value.AgentSession.Token.Present {
		e.Value.AgentSession.Token.Value.Hash = apigen.Maybe[[]byte]{}
	}
	if e.Value.UserSession != nil {
		e.Value.UserSession.TokenHash = apigen.Maybe[[]byte]{}
	}
	if e.Value.UserInvite != nil {
		e.Value.UserInvite.TokenHash = apigen.Maybe[[]byte]{}
	}
	if e.Value.UserRecovery != nil {
		e.Value.UserRecovery.TokenHash = apigen.Maybe[[]byte]{}
	}
	if e.Value.NodeInvite != nil {
		e.Value.NodeInvite.TokenHash = apigen.Maybe[[]byte]{}
	}
	if e.Value.AgentSessionInvite != nil {
		e.Value.AgentSessionInvite.TokenHash = apigen.Maybe[[]byte]{}
	}
	return e
}

var sensitiveEntityFields = map[string]bool{"Secret": true, "User": true, "AgentSession": true, "UserSession": true, "UserInvite": true, "UserRecovery": true, "NodeInvite": true, "AgentSessionInvite": true}

// A viewer receives every entity as the tree holds it but for the fields
// named here. The check runs over every kind of entity, so a new one is
// covered when it is added.
func TestAPublicLeafClearsOnlySensitiveFieldsOfEveryEntity(t *testing.T) {
	oneofType := reflect.TypeOf(apigen.CoreEntityValueOneof{})
	if oneofType.NumField() == 0 {
		t.Fatal("CoreEntityValueOneof has no fields")
	}
	for i := 0; i < oneofType.NumField(); i++ {
		name := oneofType.Field(i).Name
		if reflect.DeepEqual(filledEntity(i), &apigen.CoreEntity{}) {
			t.Fatalf("%s: fill produced an empty entity", name)
		}
		want := expectedBrowserEntity(filledEntity(i))
		if reflect.DeepEqual(want, filledEntity(i)) != !sensitiveEntityFields[name] {
			t.Fatalf("%s: sensitive field expectation does not match the fill", name)
		}
		meta := apigen.WriteMetadata{Acceptance: apigen.WriteAcceptance{BlockSeq: 7, Time: 9}, Authorship: apigen.WriteAuthorship{AuthorKind: apigen.AuthorKind_AUTHOR_KIND_USER, Author: 3}, CreatedTime: 5}
		leaf, ok := statetree.LeafOf(&apigen.EntityRow{Type: apigen.CoreEntityType(i + 1), ID: 42, Entity: *filledEntity(i), Metadata: meta})
		if !ok {
			t.Fatalf("%s: an entity has no leaf", name)
		}
		held := statetree.Encode(leaf)
		if changed := statetree.Public(&leaf); changed != sensitiveEntityFields[name] {
			t.Fatalf("%s: Public reports a change = %v", name, changed)
		}
		got, md, ok := statetree.EntityOf(&leaf)
		if !ok || !reflect.DeepEqual(&got, want) {
			t.Fatalf("%s: a viewer receives %+v, want %+v", name, got, want)
		}
		if !reflect.DeepEqual(md, apigen.WriteMetadata{}) && !reflect.DeepEqual(md, meta) {
			t.Fatalf("%s: the metadata changed: %+v", name, md)
		}
		sent := statetree.PublicLeaf(held)
		if bytes.Equal(sent, held) == sensitiveEntityFields[name] {
			t.Fatalf("%s: the bytes a viewer receives are the bytes the tree holds = %v", name, bytes.Equal(sent, held))
		}
		decoded, err := apigen.DecodeStateLeaf(sent)
		if err != nil {
			t.Fatal(err)
		}
		cleared, err := apigen.DecodeStateLeaf(statetree.Encode(leaf))
		if err != nil {
			t.Fatal(err)
		}
		if !reflect.DeepEqual(decoded, cleared) {
			t.Fatalf("%s: the bytes a viewer receives are not the leaf with its sensitive fields cleared", name)
		}
	}
}

func TestKeyslotsNeverReachTheBrowser(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	var held int
	h.Store.View(func() { held = len(h.Store.Trees().Forest.Children(statetree.Keyslots())) })
	if held == 0 {
		t.Fatal("the core tree holds no keyslot")
	}
	if got := visibleOpening(t, h, enforceCtx(1, false))[apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT]; len(got) != 0 {
		t.Fatal("a keyslot is in the snapshot of an admin")
	}
	unchecked := newGlobalStateTestHandler(t)
	if got := visibleOpening(t, unchecked, apigen.Context{Ctx: context.Background()})[apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT]; len(got) != 0 {
		t.Fatal("a keyslot is in the snapshot of a viewer that is not checked")
	}
}

func TestRootKeysNeverReachTheBrowser(t *testing.T) {
	h, _ := newEnforcementTestHandler(t)
	if _, err := h.Secrets.RotateRootKey(h.Store.Self()); err != nil {
		t.Fatal(err)
	}
	if _, err := h.Secrets.RotateRootKey(h.Store.Self()); err != nil {
		t.Fatal(err)
	}
	var held int
	h.Store.View(func() { held = len(h.Store.Trees().Forest.Children(statetree.RootKeys())) })
	if held != 2 {
		t.Fatalf("the core tree holds %d root keys, want the revoked one and the one that replaced it", held)
	}
	if got := visibleOpening(t, h, enforceCtx(1, false))[apigen.CoreEntityType_CORE_ENTITY_ROOT_KEY]; len(got) != 0 {
		t.Fatal("a root key is in the snapshot of an admin")
	}
	unchecked := newGlobalStateTestHandler(t)
	if _, err := unchecked.Secrets.RotateRootKey(unchecked.Store.Self()); err != nil {
		t.Fatal(err)
	}
	if got := visibleOpening(t, unchecked, apigen.Context{Ctx: context.Background()})[apigen.CoreEntityType_CORE_ENTITY_ROOT_KEY]; len(got) != 0 {
		t.Fatal("a root key is in the snapshot of a viewer that is not checked")
	}
}
