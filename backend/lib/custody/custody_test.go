package custody

import (
	"bytes"
	"crypto/ecdh"
	"crypto/ed25519"
	"encoding/hex"
	"errors"
	"os"
	"path/filepath"
	"testing"

	"github.com/gtank/ristretto255"

	"github.com/jptrs93/opsagent/backend/lib/founding"
)

const (
	vectorCode   = "AAAAA-BBBBB-CCCCC-DDDDD-EEEEE-FFFFF-GGGGG-HHHHH-IIIII-JJJJJ-KK"
	vectorTenant = "2c6d09acab7d3b2b6045c510600f331bcd4e7aeafec2cf78705a52038d4c740a"
	vectorLeader = 2
	vectorTime   = 1_765_324_800_000
)

func fill(b byte, n int) []byte { return bytes.Repeat([]byte{b}, n) }

func unhex(t *testing.T, s string) []byte {
	t.Helper()
	b, err := hex.DecodeString(s)
	if err != nil {
		t.Fatal(err)
	}
	return b
}

func vectorMaster() founding.Master {
	return founding.Master{Key: fill(0x11, 32), Keeper: fill(0x22, 32), Machine: fill(0x33, 32), Identity: fill(0x44, 32)}
}

func vectorSalt() []byte {
	salt := make([]byte, founding.SaltLen)
	for i := range salt {
		salt[i] = byte(i + 1)
	}
	return salt
}

func vectorRoot() ([]byte, founding.Root) {
	secret := founding.RootSecret(vectorCode, vectorSalt())
	return secret, founding.DeriveRoot(secret, vectorSalt())
}

func vectorKey(t *testing.T, id uint64, space *uint64) Key {
	return Key{Cluster: unhex(t, vectorTenant), ID: id, SpaceID: space, Epoch: 1}
}

func vectorMint(t *testing.T, root founding.Root) ([]byte, Minted) {
	ephemeral, err := ecdh.X25519().NewPrivateKey(fill(0x56, 32))
	if err != nil {
		t.Fatal(err)
	}
	space := uint64(3)
	return mint(vectorMaster(), root, vectorKey(t, 7, &space), vectorLeader, 1, 1, mintEntropy{
		share: fill(0x51, 64), attempt: fill(0x52, 32), commitment: fill(0x53, 64),
		recovery: recoveryEntropy{secret: fill(0x54, 32), nonce: fill(0x55, 24), ephemeral: ephemeral},
	})
}

func vectorEntropy() entropy {
	return entropy{dek: fill(0x62, 32), valueNonce: fill(0x63, 24), ephemeral: fill(0x64, 64), wrapNonce: fill(0x65, 24), commitment: fill(0x66, 64)}
}

func provesPossession(p ShareProof, public, context []byte) bool {
	u, onCurve := point(public)
	c, canonicalChallenge := scalar(p.Challenge)
	z, canonicalResponse := scalar(p.Response)
	if !onCurve || !canonicalChallenge || !canonicalResponse {
		return false
	}
	t := ristretto255.NewElement().Subtract(base(z), mul(c, u))
	return challenge("possession", context, u, t).Equal(c) == 1
}

// rust/crates/auth/tests/go_custody.rs holds the same constants and opens
// every record here with the Rust vault and custody crate.
func TestRecordsMatchTheRustSuite(t *testing.T) {
	m := vectorMaster()
	_, root := vectorRoot()
	share, minted := vectorMint(t, root)
	key, c := minted.Key, minted.Contribution
	parts := encrypt(key, fill(0x61, 32), []byte("the value of a space secret"), vectorEntropy())
	sealed := protect(m, 12, parts, fill(0x67, 24))
	system := vectorKey(t, 8, nil)
	system.PublicKey = key.PublicKey
	unbound := protect(m, 14, encrypt(system, make([]byte, 32), []byte("an issued private key"), vectorEntropy()), fill(0x67, 24))
	primary := sealSystem(m, 13, []byte("a system credential"), fill(0x68, 24))
	name, file := shareFile(m, share, fill(0x69, 24))
	if name != hex.EncodeToString(key.PublicKey) {
		t.Errorf("share file name = %s", name)
	}
	tenant := unhex(t, vectorTenant)
	partHashes := PartHashes(sealed.KeyID, sealed.EncryptedValue, sealed.WrapHash)
	origin := Origin(unhex(t, "080110051a020809208080f6d8e06628b58004"), unhex(t, "6a48638d3227b8ae830ec50a87842cf4519dbf1854121dd8b046784604b3e83a"))
	for _, v := range []struct {
		name string
		got  []byte
		want string
	}{
		{"share", share, "0041e02a4299adc71c833f2d3575fe29f3b4f35ee53f6ff6679a39ee3ba22401"},
		{"public key", key.PublicKey, "aa52509282ed84a2ad6ff67bc6a66d94e90abb0b17214653f196affecd458e59"},
		{"key context", key.Encode(), "0a202c6d09acab7d3b2b6045c510600f331bcd4e7aeafec2cf78705a52038d4c740a10011a2c080710031801222412220a20aa52509282ed84a2ad6ff67bc6a66d94e90abb0b17214653f196affecd458e59"},
		{"system key context", system.Encode(), "0a202c6d09acab7d3b2b6045c510600f331bcd4e7aeafec2cf78705a52038d4c740a10011a2a08081801222412220a20aa52509282ed84a2ad6ff67bc6a66d94e90abb0b17214653f196affecd458e59"},
		{"encrypted value", sealed.EncryptedValue, "636363636363636363636363636363636363636363636363c4fed6cbcd04bac59d87951d68559f9a8f535a0060a2cc7c954b3bbf5a43f207a1c8ab925a0f569bc40dad"},
		{"wrap", parts.Wrap.Encode(), "0a203423e96f4a01eb9aed619f55495c4a8c0c04a3995ccdfeb009af0f24fa54730c124865656565656565656565656565656565656565656565656548f113695443ad95adb1866cfca75313738f604dff8f5a889bda5ba56cebdf165d2de6c091fdc657b92d0eb4ede1b8291a2076d6f6478a1b3004e9dc34f4dc367335a4e5db918861625da624612294ce020622200caeaee3bd1ae02db5ad9fbc10b6ac00092bc9ef291f5fcf6edb19b2d457b80532206161616161616161616161616161616161616161616161616161616161616161"},
		{"wrap hash", sealed.WrapHash, "03374a87e2ef7507cd8d797877db967f61acf54dd43af91873c1b469c5e7e863"},
		{"key part hash", partHashes[0], "ca358758f6d27e6cf45272937977a748fd88391db679ceda7dc7bf1f005ee879"},
		{"value part hash", partHashes[1], "5c3b52fb9736afec6b1bcdde9a9fedc11546f233f15c9d3f00c4572b53f3b648"},
		{"content hash", ContentHash(sealed.KeyID, sealed.EncryptedValue, sealed.WrapHash), "99dd7f0d4776651231747fd6a20d18324518b6dd18d53fa232bd3f17136c8f5d"},
		{"keeper seal", sealed.SealedDekWrap.Ciphertext, "c88423c9a0b983fd31dff27aca7536d68b89ffbe07c56a47b9336327ba37a2f77d5fd01321cf3e28d573111b9d4a52a05998e68ec50d37be160d5ed4263c6fca0f22c963d121fed19a8bd06d0f673d83090a7da5aaa4b2f124c34c4b54c1b483c6753f55943127614142fd4e9778e78fad8a3ad137a26f27b27a417ae0e1eb442691f76e120ef7e404ebb321fc3850b16267593249d9ba7bc7b78a9b46200c4d21e5709c0ed80b220c756ed5fc51a2c94566345dcd26bf1c20f3335255b21fb98bc70836b0ce01f6a8081c5faca9c1c6981fb1b1ecd43b1946c1024581fd3cfd6bc5"},
		{"system scope value", unbound.EncryptedValue, "636363636363636363636363636363636363636363636363d1f89382c816a3d59c878a092142de9d9a12520039a5163f9206fe5b1943a626de243aad1a"},
		{"system scope wrap hash", unbound.WrapHash, "f1ad98c5db881daa60ce81bec4fb65317f33bc15e33e51cb9a84fa8f8302b0d4"},
		{"system scope keeper seal", unbound.SealedDekWrap.Ciphertext, "c88423c9a0b983fd31dff27aca7536d68b89ffbe07c56a47b9336327ba37a2f77d5fd01321cf3e28d573111b9d4a52a05998e68ec50d37be160d5ed46f04e37fd1c39f7ecf11f575cac522406bc9bebb8e2f94908e8c55820814e9ef72dd0c1eda8b4c5f9b35fec1a6af6e2d9778c63587a6495b88615ba11aab1b29f8faec6f3ec91d9bdce42932633eb5a1fa3b50b1dc5a87f384b075ca1292ef5844002ab488ce67f8e80d826a5bc4b493213479c498c6fec42f4337903d3994ceff2ed3d4"},
		{"primary sealed", primary.Ciphertext, "e840452a63f69c48adef27a55f51d5cb1d09cf8ef16535dbd42380d325ff5e8e12ea33"},
		{"recovery encapsulation", minted.Recovery.Encapsulation, "dccf9fc001b345c77474e76e1021bde04f7ea0ed8ee61f7f6f1a4e47a5af2f5493b58e92d141646a0bdab9d44eba5e08664ec05dcadfa9242f74d7821c336a8962f3f9faf2ddfed037da671b958b28b7"},
		{"recovery ciphertext", minted.Recovery.Ciphertext, "c112b004ba3125120563fa69f18db2cdf44ddc51bc1cae2f0b52313a2f16521e022a63dc0532630229fce301800c7115"},
		{"recovery hash", c.RecoveryHash, "ee10947a556f1088330f7449f5d11abd71496eccd964dd6418814c802a5182b5"},
		{"share file", file, "0a1869696969696969696969696969696969696969696969696912305663eb10c1d3c1dcc93ce35cc2ec0e6f1e6449c583042a08c52fd421e35186d466be3da8a86021d23af4cc14f117b622"},
		{"primary master machine slot", machineSlot(tenant, vectorLeader, m, founding.PurposePrimaryMaster, fill(0x6a, 24)).Ciphertext, "6a60db857de6c879fe751c1dfa2a33a3d160983124bb0d2ddbb9d0101f21b8a86e0d97cdad39497894a368bc73cb2336ab9bb783f20ffceb154ebe9909febadc3976c3cd003615f0556328a58c03e39c"},
		{"keeper machine slot", machineSlot(tenant, vectorLeader, m, founding.PurposeKeeper, fill(0x6b, 24)).Ciphertext, "f74a08744da948b239db0afc1af9a25638e4721b51796ae39509b6c3cf4ca23fd6284db31569f8045f77a9539c57a89b"},
		{"mint terms", c.Terms.Encode(), "0a202c6d09acab7d3b2b6045c510600f331bcd4e7aeafec2cf78705a52038d4c740a10021801200128013007380340014801522029561ae2c999c358718abe9915fc1933a4d554ce40c394b9b68c440cb23d11f962205252525252525252525252525252525252525252525252525252525252525252"},
		{"mint terms digest", c.Terms.Digest(), "8a0d488587a904aa9965850224547fb6e7e73f50b0145632ec4f3640c125e6c5"},
		{"offer signature", c.OfferSignature, "fc7b041634b5646fb65ab42ffa76d6f665f20209a51a9118ac078f43a4b2f3ca88be8dab3b889f28a44a3919d7ede969675c419ee58051b5c8b0f92bc06f6901"},
		{"possession challenge", c.Proof.Challenge, "3d2f4ff28c11d7923faed1e897d15d4b98fbf6ac8c92104b124ea5977804e107"},
		{"possession response", c.Proof.Response, "d09e921dcc88ede6d010dc45cff266a3f826ae4e4aed03eb108a6bbf23ef5903"},
		{"contribution", c.Encode(), "12ba010a760a202c6d09acab7d3b2b6045c510600f331bcd4e7aeafec2cf78705a52038d4c740a10021801200128013007380340014801522029561ae2c999c358718abe9915fc1933a4d554ce40c394b9b68c440cb23d11f9622052525252525252525252525252525252525252525252525252525252525252521240fc7b041634b5646fb65ab42ffa76d6f665f20209a51a9118ac078f43a4b2f3ca88be8dab3b889f28a44a3919d7ede969675c419ee58051b5c8b0f92bc06f69011a20aa52509282ed84a2ad6ff67bc6a66d94e90abb0b17214653f196affecd458e5922440a203d2f4ff28c11d7923faed1e897d15d4b98fbf6ac8c92104b124ea5977804e1071220d09e921dcc88ede6d010dc45cff266a3f826ae4e4aed03eb108a6bbf23ef59032a20ee10947a556f1088330f7449f5d11abd71496eccd964dd6418814c802a5182b5"},
		{"contribution write digest", c.writeDigest(vectorLeader, vectorTime), "cc54eaa1d890450563e2de3edf8cf664ac61e1c57b8c762c104f3c233d7e500e"},
		{"contribution signature", SignContribution(m, c, vectorLeader, vectorTime), "c5369fda23ec635ad0ef33fb2b4d8b6f9cc14a3a8fdf694738498f7f038906aa9c01fe9dee73a3c730821743c399125e01640092b50b4a359b5ec150053c850b"},
		{"origin", origin, "837d5cc567cdd1892eb3d7eb44b0af1dc9ea7afb5006160715a5ba0688c4bfa0"},
	} {
		if got := hex.EncodeToString(v.got); got != v.want {
			t.Errorf("%s = %s, want %s", v.name, got, v.want)
		}
	}
}

// print_values_sealed_by_rust in rust/crates/auth/tests/go_custody.rs made
// these with the keys of the vectors above and random nonces and scalars.
func TestValuesSealedByRustOpen(t *testing.T) {
	m := vectorMaster()
	secret, root := vectorRoot()
	share, minted := vectorMint(t, root)
	key := minted.Key
	sealed := CustodialSealed{
		KeyID:          7,
		EncryptedValue: unhex(t, "7aec0791f927557260ce604872a8676fb223ce208227698712f50dcefc31549981ddcbe160e8400cf0a24b41e358a870bf07ee524dc0888114cdd3237716a154cc65"),
		WrapHash:       unhex(t, "34fdf607aaf98fa679d39823ec2e528d7d3f74d479a4a5899468379f0c42abc1"),
		SealedDekWrap: KeeperSeal{
			KeeperKeyVersion: 1,
			Ciphertext:       unhex(t, "ccf6f1a73df33316bfbe3c9cb7520a5cad797c35dfb4f55d87ac5e9b1447ccead50e88d0eb046c7bb2d191daa0d39facc75a2dbcc3ed225b31c90c3a5bdabe3093462da1368e35693e36563b918924f131958d4ba42eaaab8753f6828e647cd20f6f97938c7b03e7ebcb72f24b5fb2e40bf3293cb5d26461988b60d7c98fc4a4701504e5f22b629ed6681caad96a33fa11dc38d6a3337f74f78022c28b7614449c531099fa97909332efe9eca59b6b04ec547fbc34d8cfa02cff35bc375671ba44a7aef003ef92fb27e783eb3415e2157383bdecd06abfa1a0ba26392042f649be34"),
			Nonce:            unhex(t, "b2bca5cef4c2f653353daebc1da1539b71fd0f54141935b1"),
		},
	}
	parts, err := Unwrap(m, 21, key, sealed)
	if err != nil {
		t.Fatal(err)
	}
	if !bytes.Equal(parts.Wrap.Origin, fill(0x71, 32)) {
		t.Errorf("origin = %x", parts.Wrap.Origin)
	}
	if value, err := OpenSecret(m, share, key, 21, sealed); err != nil || string(value) != "sealed by the rust primary" {
		t.Errorf("custodial value = %q: %v", value, err)
	}
	primary := PrimarySealed{MasterKeyVersion: 1, Ciphertext: unhex(t, "887744cb4471bf92542fa6e88731ba40cf5268d88bba647f0b7d706bd180d703ead143b743e5dc47358fc0"), Nonce: unhex(t, "b858d296966d036dcb3025872a7bda46ecaa8d710aac47ae")}
	if value, err := OpenSystem(m, 22, primary); err != nil || string(value) != "a credential sealed by rust" {
		t.Errorf("system value = %q: %v", value, err)
	}
	file := unhex(t, "0a18e40a8fc42613f5363aea41f0d7eac61f04f885d48c6922b9123066e001afd0d3d774f5499586a187d1661e255ee605250ab82a2c4cc89f85233790670d28c015d2f11bc1992ed8708455")
	if held, err := OpenShareFile(m, hex.EncodeToString(key.PublicKey), file); err != nil || !bytes.Equal(held, share) {
		t.Errorf("share file = %x: %v", held, err)
	}
	copied := AsymmetricWrap{
		Encapsulation: unhex(t, "375999e2b3a961d03396a309ae4ff5e26169806e52e5129a3433727f220b9765e04a26931ccc08dd5e4a19c391fa43bccb7588a844b02b4fb2c1121d139ffe7f76693bc16718ea56619d3a01512ba67a"),
		Nonce:         unhex(t, "c728db2a25fcabd92421101ac65c16a6bd4f9de881fd89f7"),
		Ciphertext:    unhex(t, "55b0fec544d4842417ec6470960c7a55ae603da216d8b5c4edf7c5cba90e48a78731dc9052d34e74a1a5e8b6d8e3070a"),
	}
	if recovered, err := OpenRecoveryCopy(secret, root, key, copied); err != nil || !bytes.Equal(recovered, share) {
		t.Errorf("recovery copy = %x: %v", recovered, err)
	}
}

func TestSecretOpensForItsRecordAndKeyAlone(t *testing.T) {
	m := founding.GenerateMaster()
	share, other := GenerateShare(), GenerateShare()
	space := uint64(4)
	key := Key{Cluster: fill(9, 32), ID: 5, SpaceID: &space, Epoch: 2, PublicKey: PublicKey(share)}
	value := []byte("value")
	sealed, err := SealSecret(m, key, 30, fill(1, 32), value)
	if err != nil {
		t.Fatal(err)
	}
	if got, err := OpenSecret(m, share, key, 30, sealed); err != nil || !bytes.Equal(got, value) {
		t.Fatalf("opened %q: %v", got, err)
	}
	if _, err := OpenSecret(m, share, key, 31, sealed); !errors.Is(err, ErrSeal) {
		t.Errorf("another secret id: %v", err)
	}
	if _, err := OpenSecret(founding.GenerateMaster(), share, key, 30, sealed); !errors.Is(err, ErrSeal) {
		t.Errorf("another keeper: %v", err)
	}
	if _, err := OpenSecret(m, other, key, 30, sealed); !errors.Is(err, ErrShare) {
		t.Errorf("another share: %v", err)
	}
	changed := sealed
	changed.EncryptedValue = append([]byte(nil), sealed.EncryptedValue...)
	changed.EncryptedValue[30] ^= 1
	if _, err := OpenSecret(m, share, key, 30, changed); !errors.Is(err, ErrSeal) {
		t.Errorf("a changed value: %v", err)
	}
	if _, err := SealSecret(m, key, 30, fill(1, 32), nil); !errors.Is(err, ErrEmptyValue) {
		t.Errorf("an empty value: %v", err)
	}

	parts, err := Unwrap(m, 30, key, sealed)
	if err != nil || !parts.Valid() {
		t.Fatalf("parts: %v", err)
	}
	for name, change := range map[string]func(*Parts){
		"origin":    func(p *Parts) { p.Wrap.Origin = fill(2, 32) },
		"epoch":     func(p *Parts) { p.Key.Epoch++ },
		"scope":     func(p *Parts) { p.Key.SpaceID = nil },
		"cluster":   func(p *Parts) { p.Key.Cluster = fill(8, 32) },
		"point":     func(p *Parts) { p.Wrap.Point = PublicKey(other) },
		"identity":  func(p *Parts) { p.Wrap.Point = make([]byte, 32) },
		"challenge": func(p *Parts) { p.Wrap.Challenge = other },
		"response":  func(p *Parts) { p.Wrap.Response = fill(0xff, 32) },
		"wrapped":   func(p *Parts) { p.Wrap.Ciphertext = append([]byte{p.Wrap.Ciphertext[0] ^ 1}, p.Wrap.Ciphertext[1:]...) },
		"value":     func(p *Parts) { p.EncryptedValue = append([]byte{p.EncryptedValue[0] ^ 1}, p.EncryptedValue[1:]...) },
	} {
		bad := parts
		change(&bad)
		if _, err := bad.Open(share); !errors.Is(err, ErrWrap) || bad.Valid() {
			t.Errorf("a changed %s: %v", name, err)
		}
	}

	system := SealSystem(m, 40, value)
	if got, err := OpenSystem(m, 40, system); err != nil || !bytes.Equal(got, value) {
		t.Errorf("system secret opened %q: %v", got, err)
	}
	if _, err := OpenSystem(m, 41, system); !errors.Is(err, ErrSeal) {
		t.Errorf("system secret under another id: %v", err)
	}
}

func TestWrapIsReadInItsCanonicalFormAlone(t *testing.T) {
	w := encrypt(Key{Cluster: fill(9, 32), ID: 5, Epoch: 1, PublicKey: PublicKey(GenerateShare())}, make([]byte, 32), []byte("value"), freshEntropy()).Wrap
	encoded := w.Encode()
	if f, _ := fields(encoded); f[6] != nil {
		t.Error("an all-zero origin has a field")
	}
	if got, ok := decodeWrap(encoded); !ok || !bytes.Equal(got.Origin, make([]byte, 32)) || !bytes.Equal(got.Encode(), encoded) {
		t.Error("the wrap does not survive its encoding")
	}
	for name, bad := range map[string][]byte{
		"zero origin field": blob(encoded, 6, make([]byte, 32)),
		"second point":      blob(encoded, 5, w.Point),
		"unknown field":     blob(encoded, 7, w.Point),
		"short point":       blob(nil, 1, w.Point[:31]),
		"cut":               encoded[:len(encoded)-1],
		"repeated field":    append(blob(nil, 1, w.Point), encoded...),
	} {
		if _, ok := decodeWrap(bad); ok {
			t.Errorf("a wrap with a %s was read", name)
		}
	}
}

func TestMintedKeyIsHeldRecoverableAndProved(t *testing.T) {
	m := founding.GenerateMaster()
	secret, root := vectorRoot()
	pending := Key{Cluster: fill(9, 32), ID: 3, Epoch: 1}
	share, minted := Mint(m, root, pending, vectorLeader, 1, 6)
	key, c := minted.Key, minted.Contribution
	if !bytes.Equal(PublicKey(share), key.PublicKey) || !bytes.Equal(c.CustodianPoint, key.PublicKey) {
		t.Error("the public key is not the key of the share")
	}
	if recovered, err := OpenRecoveryCopy(secret, root, key, minted.Recovery); err != nil || !bytes.Equal(recovered, share) {
		t.Errorf("recovered %x: %v", recovered, err)
	}
	if _, err := OpenRecoveryCopy(fill(1, 32), root, key, minted.Recovery); !errors.Is(err, ErrSeal) {
		t.Errorf("another root secret: %v", err)
	}
	later := key
	later.Epoch++
	if _, err := OpenRecoveryCopy(secret, root, later, minted.Recovery); !errors.Is(err, ErrSeal) {
		t.Errorf("another epoch: %v", err)
	}
	if !provesPossession(c.Proof, key.PublicKey, c.Terms.Attempt) || provesPossession(c.Proof, key.PublicKey, fill(1, 32)) {
		t.Error("the proof of possession does not hold for its attempt alone")
	}
	if !ed25519.Verify(m.SigningPublicKey(), c.Terms.Digest(), c.OfferSignature) {
		t.Error("the offer is not signed by the leader")
	}
	if !ed25519.Verify(m.SigningPublicKey(), c.writeDigest(vectorLeader, vectorTime), SignContribution(m, c, vectorLeader, vectorTime)) {
		t.Error("the contribution is not signed by its node")
	}
	if !bytes.Equal(c.RecoveryHash, minted.Recovery.Hash()) || c.Terms.AssignmentID != 6 || c.Terms.KeyID != 3 {
		t.Error("the contribution does not name its key, assignment and recovery copy")
	}
	_, again := Mint(m, root, pending, vectorLeader, 1, 6)
	if bytes.Equal(again.Key.PublicKey, key.PublicKey) {
		t.Error("two mints made the same key")
	}
}

func TestLocalFilesAreWhereTheRustPrimaryReadsThem(t *testing.T) {
	dir := t.TempDir()
	m := founding.GenerateMaster()
	shares := [][]byte{GenerateShare(), GenerateShare()}
	if err := WriteLocal(dir, m, shares); err != nil {
		t.Fatal(err)
	}
	machine, err := os.ReadFile(filepath.Join(dir, "master.key"))
	if err != nil || !bytes.Equal(machine, m.Machine) {
		t.Fatalf("master.key = %x: %v", machine, err)
	}
	if info, _ := os.Stat(filepath.Join(dir, "master.key")); info.Mode().Perm() != 0o600 {
		t.Errorf("mode %v", info.Mode().Perm())
	}
	entries, err := os.ReadDir(filepath.Join(dir, "custody"))
	if err != nil || len(entries) != len(shares) {
		t.Fatalf("%d share files: %v", len(entries), err)
	}
	for _, share := range shares {
		name := hex.EncodeToString(PublicKey(share))
		content, err := os.ReadFile(filepath.Join(dir, "custody", name))
		if err != nil {
			t.Fatal(err)
		}
		if held, err := OpenShareFile(m, name, content); err != nil || !bytes.Equal(held, share) {
			t.Errorf("share file holds %x: %v", held, err)
		}
		if _, err := OpenShareFile(founding.GenerateMaster(), name, content); !errors.Is(err, ErrSeal) {
			t.Errorf("another machine key: %v", err)
		}
		if _, err := OpenShareFile(m, hex.EncodeToString(PublicKey(GenerateShare())), content); !errors.Is(err, ErrSeal) {
			t.Errorf("another name: %v", err)
		}
	}
	tenant := fill(7, 32)
	slots := MachineSlots(tenant, vectorLeader, m)
	if len(slots) != 2 || slots[0].Purpose != founding.PurposePrimaryMaster || slots[1].Purpose != founding.PurposeKeeper {
		t.Fatalf("slots %+v", slots)
	}
	for _, s := range slots {
		if !bytes.Equal(s.Ciphertext, machineSlot(tenant, vectorLeader, m, s.Purpose, s.Nonce).Ciphertext) || s.KeyVersion != founding.KeyVersion {
			t.Errorf("slot of purpose %d is not sealed under its nonce", s.Purpose)
		}
	}
}
