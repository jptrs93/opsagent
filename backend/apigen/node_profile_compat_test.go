package apigen

import (
	"bytes"
	"testing"
)

// Up to v0.0.647 an item of the SSH section held one account, the string
// user in field 1. The write log of a cluster holds those bytes.
func TestAnSshAccountOfV647ReadsAsAGroupOfOneUserAndWritesTheSameBytes(t *testing.T) {
	key := AuthorizedKey{Key: "ssh-ed25519 AAAA", Comment: "ops@laptop"}
	var stored []byte
	stored = AppendStringField(stored, "ops", 1)
	stored = AppendTag(stored, 2, BytesType)
	stored = AppendBytes(stored, key.Encode())

	got, err := DecodeSshAccess(stored)
	if err != nil {
		t.Fatal(err)
	}
	if len(got.Users) != 1 || got.Users[0] != "ops" || len(got.AuthorizedKeys) != 1 || got.AuthorizedKeys[0].Comment != "ops@laptop" {
		t.Fatalf("the stored account reads as %+v, want the user ops with its key", got)
	}
	if again := got.Encode(); !bytes.Equal(again, stored) {
		t.Fatalf("the group writes %x, want the stored bytes %x", again, stored)
	}
}
