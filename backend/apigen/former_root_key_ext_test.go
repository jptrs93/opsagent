package apigen

import (
	"bytes"
	"testing"
)

func TestAKeyslotOfAFormerRootKeyDecodes(t *testing.T) {
	logged := []byte{0x08, 0x01, 0x10, 0x01, 0x1a, 0x01, 0xaa, 0x22, 0x01, 0xbb, 0x2a, 0x05, 0x12, 0x03, 0x0a, 0x01, 0xcc}
	slot, err := DecodeSecretKeyslot(logged)
	if err != nil {
		t.Fatal(err)
	}
	former := slot.Wrapping.Value.FormerRootKey
	if former == nil || !bytes.Equal(former.KdfSalt, []byte{0xcc}) || slot.ID != 1 || slot.SmkVersion != 1 ||
		!bytes.Equal(slot.WrappedSmk, []byte{0xaa}) || !bytes.Equal(slot.Nonce, []byte{0xbb}) {
		t.Fatalf("the keyslot a cluster logged before the RootKey entity decodes as %+v", slot)
	}
	if !bytes.Equal(slot.Encode(), logged) {
		t.Fatalf("the keyslot encodes as %x, want %x", slot.Encode(), logged)
	}
}
