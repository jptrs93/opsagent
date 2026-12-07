package statetree

import (
	"bytes"
	"fmt"
	"math/rand"
	"reflect"
	"slices"
	"testing"

	"github.com/jptrs93/opsagent/backend/apigen"
)

func TestAPathNamesItsEntity(t *testing.T) {
	entity, element, key := apigen.StatePlaceEntity, apigen.StatePlaceElement, apigen.StatePlaceKey
	cases := []struct {
		ref  Ref
		want apigen.StatePlace
	}{
		{SystemConfig(), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_SYSTEM_CONFIG, EntityID: 1}},
		{Node(4), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_NODE, EntityID: 4}},
		{NetworkPolicy(4), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_NETWORK_POLICY, EntityID: 4}},
		{SpaceDomainPolicy(4), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_SPACE_DOMAIN_POLICY, EntityID: 4}},
		{NodeAccessPolicy(4), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_NODE_ACCESS_POLICY, EntityID: 4}},
		{GrantTemplate(4), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT_TEMPLATE, EntityID: 4}},
		{Grant(4), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_AUTHZ_GRANT, EntityID: 4}},
		{NixStoreReset(4), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_NIX_STORE_RESET, EntityID: 4}},
		{Keyslot(4), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_SECRET_KEYSLOT, EntityID: 4}},
		{RootKey(4), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_ROOT_KEY, EntityID: 4}},
		{AcmeHostname("a.example"), apigen.StatePlace{Kind: key}},
		{AcmeAttempt("a.example", 4), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_ACME_ISSUANCE_ATTEMPT, EntityID: 4}},
		{Space(7), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_SPACE, EntityID: 7}},
		{Deployment(7, 4), apigen.StatePlace{Kind: element, EntityType: apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, EntityID: 4}},
		{DeploymentID(7, 4), apigen.StatePlace{Kind: key, EntityType: apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, EntityID: 4}},
		{DeploymentVersionsDescriptor(7, 4), apigen.StatePlace{Kind: key, EntityType: apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, EntityID: 4}},
		{DeploymentInstancesDescriptor(7, 4), apigen.StatePlace{Kind: key, EntityType: apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, EntityID: 4}},
		{DeploymentVersion(7, 4, 3), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, EntityID: 4, Version: 3}},
		{Instance(7, 4, 9), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_INSTANCE, EntityID: 9}},
		{Value(Secrets, 7, 4), apigen.StatePlace{Kind: element, EntityType: apigen.CoreEntityType_CORE_ENTITY_SECRET, EntityID: 4}},
		{ValueID(PlainValues, 7, 4), apigen.StatePlace{Kind: key, EntityType: apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE, EntityID: 4}},
		{ValueVersion(Assets, 7, 4, 2), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_ASSET, EntityID: 4, Version: 2}},
		{VaultDirectory(7, 4), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_VAULT_DIRECTORY, EntityID: 4}},
		{AssetDirectory(7, 4), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_ASSET_DIRECTORY, EntityID: 4}},
		{User(4), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_USER, EntityID: 4}},
		{ReportedSpaceID(7), apigen.StatePlace{Kind: key}},
		{ReportedDeploymentID(7, 4), apigen.StatePlace{Kind: key}},
		{InstanceStatus(7, 4, 9), apigen.StatePlace{Kind: element, EntityType: apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, EntityID: 9}},
		{StatusID(InstanceStatus(7, 4, 9)), apigen.StatePlace{Kind: key, EntityType: apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, EntityID: 9}},
		{StatusVersionsDescriptor(InstanceStatus(7, 4, 9)), apigen.StatePlace{Kind: key, EntityType: apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, EntityID: 9}},
		{StatusVersion(InstanceStatus(7, 4, 9), 5), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_INSTANCE_STATUS, EntityID: 9, Version: 5}},
		{NodeObservedStatus(4), apigen.StatePlace{Kind: element, EntityType: apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS, EntityID: 4}},
		{StatusID(NodeObservedStatus(4)), apigen.StatePlace{Kind: key, EntityType: apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS, EntityID: 4}},
		{StatusVersionsDescriptor(NodeObservedStatus(4)), apigen.StatePlace{Kind: key, EntityType: apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS, EntityID: 4}},
		{StatusVersion(NodeObservedStatus(4), 5), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_NODE_OBSERVED_STATUS, EntityID: 4, Version: 5}},
		{LogChunk(4), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_LOG_CHUNK, EntityID: 4}},
		{DeploymentMetricsChunk(4), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT_METRICS_CHUNK, EntityID: 4}},
		{NodeMetricsChunk(4), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_NODE_METRICS_CHUNK, EntityID: 4}},
		{SessionUserID(4), apigen.StatePlace{Kind: key}},
		{AgentSession(4, 9), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION, EntityID: 9}},
		{UserSession(4, 9), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_USER_SESSION, EntityID: 9}},
		{AgentSessionInvite(4, 9), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_AGENT_SESSION_INVITE, EntityID: 9}},
		{UserInvite(9), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_USER_INVITE, EntityID: 9}},
		{UserRecovery(9), apigen.StatePlace{Kind: entity, EntityType: apigen.CoreEntityType_CORE_ENTITY_USER_RECOVERY, EntityID: 9}},
		{Deployments(7), apigen.StatePlace{}},
		{SpaceElement(7), apigen.StatePlace{}},
		{Grants(), apigen.StatePlace{}},
		{AcmeGroup("a.example"), apigen.StatePlace{}},
		{SessionUser(4), apigen.StatePlace{}},
		{ReportedDeployment(7, 4), apigen.StatePlace{}},
	}
	for _, tc := range cases {
		if got := apigen.PlaceOf(tc.ref.Tree, tc.ref.Path); got != tc.want {
			t.Errorf("%v %v: %+v, want %+v", tc.ref.Tree, []uint64(tc.ref.Path), got, tc.want)
		}
	}
}

func TestALeafHoldsTheEntityItWasMadeFrom(t *testing.T) {
	author := apigen.UserAuthor(7).InAgentSession(9)
	want := apigen.WriteMetadata{
		Acceptance:  apigen.WriteAcceptance{BlockSeq: 3, Time: 20},
		Authorship:  apigen.WriteAuthorship{AuthorKind: author.Kind, Author: author.ID, Session: author.Session, Version: 4},
		CreatedTime: 10,
	}
	in := &apigen.EntityRow{Type: apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT, ID: 5, Metadata: want,
		Entity: apigen.CoreEntity{Value: apigen.CoreEntityValueOneof{Deployment: &apigen.Deployment{ID: 5, Name: "app", SpaceID: 1}}}}
	leaf, ok := LeafOf(in)
	if !ok {
		t.Fatal("a deployment has no leaf")
	}
	decoded, err := apigen.DecodeStateLeaf(Encode(leaf))
	if err != nil {
		t.Fatal(err)
	}
	entity, md, ok := EntityOf(&decoded.Value)
	if !ok || entity.Value.Deployment == nil || entity.Value.Deployment.Name != "app" || !reflect.DeepEqual(md, want) {
		t.Fatalf("leaf decodes to %+v with %+v", entity.Value.Deployment, md)
	}
	in.Deleted = true
	leaf, _ = LeafOf(in)
	decoded, err = apigen.DecodeStateLeaf(Encode(leaf))
	if err != nil {
		t.Fatal(err)
	}
	entity, _, ok = EntityOf(&decoded.Value)
	if !ok || entity.Value.Deployment != nil || decoded.Value.Deployment == nil || decoded.Value.Deployment.Deployment.Present {
		t.Fatalf("the version that deletes a deployment holds a deployment: %+v", decoded.Value.Deployment)
	}
	if _, _, ok := EntityOf(&apigen.StateLeafValueOneof{ID: new(uint64)}); ok {
		t.Fatal("a key leaf holds an entity")
	}
}

func TestAViewerReceivesNoSealedBytesOrHashes(t *testing.T) {
	sealed := apigen.Some(apigen.SealedSecret{Ciphertext: []byte{1, 2, 3}})
	secret := Encode(apigen.StateLeafValueOneof{Secret: &apigen.SecretWrapper{Secret: apigen.Secret{Fs: apigen.SecretFs{Key: "db"}, Sealed: sealed}}})
	decoded, err := apigen.DecodeStateLeaf(PublicLeaf(secret))
	if err != nil || decoded.Value.Secret.Secret.Sealed.Present || decoded.Value.Secret.Secret.Fs.Key != "db" {
		t.Fatalf("public secret leaf: %+v %v", decoded.Value.Secret, err)
	}
	user := Encode(apigen.StateLeafValueOneof{User: &apigen.UserWrapper{User: apigen.User{ID: 4, Name: apigen.Some("ann"), PasswordHash: apigen.Some("hash")}}})
	decoded, err = apigen.DecodeStateLeaf(PublicLeaf(user))
	if err != nil || decoded.Value.User.User.PasswordHash.Present || decoded.Value.User.User.Name.Value != "ann" {
		t.Fatalf("public user leaf: %+v %v", decoded.Value.User, err)
	}
	session := Encode(apigen.StateLeafValueOneof{UserSession: &apigen.UserSessionWrapper{Session: apigen.UserSession{ID: 4, TokenHash: apigen.Some([]byte{9})}}})
	decoded, err = apigen.DecodeStateLeaf(PublicLeaf(session))
	if err != nil || decoded.Value.UserSession.Session.TokenHash.Present {
		t.Fatalf("public session leaf: %+v %v", decoded.Value.UserSession, err)
	}
	plain := IDLeaf(9)
	if got := PublicLeaf(plain); !bytes.Equal(got, plain) {
		t.Fatal("a leaf with nothing to clear was changed")
	}
}

func TestTakeListsChangedLeavesAndTheHighestPathThatIsGone(t *testing.T) {
	f := NewForest()
	f.Put(DeploymentID(1, 5), IDLeaf(5))
	f.Put(DeploymentVersion(1, 5, 1), IDLeaf(1))
	f.Put(DeploymentVersion(1, 5, 2), IDLeaf(2))
	f.Put(Space(1), IDLeaf(1))
	f.Put(Grant(3), IDLeaf(3))
	if got := f.Take(); len(got) != 5 {
		t.Fatalf("first take: %d changes", len(got))
	}
	if got := f.Take(); len(got) != 0 {
		t.Fatalf("a take with no edit: %+v", got)
	}
	f.Put(Space(1), IDLeaf(1))
	if got := f.Take(); len(got) != 0 {
		t.Fatalf("a put of the same bytes is a change: %+v", got)
	}
	f.Delete(DeploymentVersion(1, 5, 1))
	f.Put(Grant(3), IDLeaf(30))
	got := f.Take()
	want := []Change{
		{Ref: Grant(3), Leaf: IDLeaf(30), Public: IDLeaf(30)},
		{Ref: DeploymentVersion(1, 5, 1), Removed: true},
	}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("one version removed: %+v", got)
	}
	f.Sync(Deployment(1, 5), Leaves{})
	if got := f.Take(); len(got) != 1 || !got[0].Removed || !slices.Equal(got[0].Path, Deployments(1).Path) {
		t.Fatalf("the last deployment of a space removed: %+v", got)
	}
	f.Delete(Space(1))
	if got := f.Take(); len(got) != 1 || !got[0].Removed || !slices.Equal(got[0].Path, Path{coreSpaces}) {
		t.Fatalf("the last leaf under the spaces removed: %+v", got)
	}
	f.Put(Space(2), IDLeaf(2))
	f.Delete(Space(2))
	if got := f.Take(); len(got) != 0 {
		t.Fatalf("a leaf put and deleted between two takes: %+v", got)
	}
}

func TestTheLongestPathOfAScopeDecides(t *testing.T) {
	s := NewScope()
	s.Take(Deployments(1))
	s.Except(Deployment(1, 5))
	s.Take(DeploymentVersion(1, 5, 2))
	s.Take(Deployment(2, 8))
	for ref, want := range map[*Ref]bool{
		ptr(DeploymentVersion(1, 4, 1)): true,
		ptr(DeploymentVersion(1, 5, 1)): false,
		ptr(DeploymentVersion(1, 5, 2)): true,
		ptr(Space(1)):                   false,
		ptr(DeploymentID(2, 8)):         true,
		ptr(DeploymentID(2, 9)):         false,
		ptr(Grant(1)):                   false,
	} {
		if got := s.Covers(*ref); got != want {
			t.Errorf("%v: covered = %v", []uint64(ref.Path), got)
		}
	}
	if !s.reaches(SpaceElement(2)) || !s.reaches(Deployment(1, 5)) || s.reaches(SpaceElement(3)) || s.reaches(Values(Secrets, 1)) {
		t.Fatal("a scope reaches the paths above what it takes and no other")
	}
}

func ptr[T any](v T) *T { return &v }

type world struct {
	leaves []Ref
	rules  []Ref
}

func newWorld() world {
	var w world
	for s := uint64(1); s <= 3; s++ {
		w.leaves = append(w.leaves, Space(s), ReportedSpaceID(s))
		w.rules = append(w.rules, SpaceElement(s), Space(s), Deployments(s), Values(Secrets, s), ReportedSpace(s))
		for d := uint64(1); d <= 3; d++ {
			id := s*10 + d
			w.leaves = append(w.leaves, DeploymentID(s, id), DeploymentVersionsDescriptor(s, id), DeploymentInstancesDescriptor(s, id), DeploymentVersion(s, id, 1), DeploymentVersion(s, id, 2),
				Instance(s, id, 1), Instance(s, id, 2), ReportedDeploymentID(s, id),
				StatusID(InstanceStatus(s, id, 1)), StatusVersionsDescriptor(InstanceStatus(s, id, 1)), StatusVersion(InstanceStatus(s, id, 1), 3),
				StatusID(InstanceStatus(s, id, 2)), StatusVersionsDescriptor(InstanceStatus(s, id, 2)), StatusVersion(InstanceStatus(s, id, 2), 1),
				ValueID(Secrets, s, id), ValueVersion(Secrets, s, id, 1), ValueVersion(Secrets, s, id, 2))
			w.rules = append(w.rules, Deployment(s, id), DeploymentVersion(s, id, 1), ReportedDeployment(s, id), Value(Secrets, s, id))
		}
	}
	for i := uint64(1); i <= 4; i++ {
		w.leaves = append(w.leaves, Grant(i), User(i), StatusID(NodeObservedStatus(i)), StatusVersionsDescriptor(NodeObservedStatus(i)), StatusVersion(NodeObservedStatus(i), 2), AgentSession(i, 1), UserSession(i, 1), SessionUserID(i))
		w.rules = append(w.rules, Grant(i), User(i), NodeObservedStatus(i), SessionUser(i), UserSession(i, 1))
	}
	w.rules = append(w.rules, Grants(), Users(), Spaces(), NodeObservedStatuses(), Ref{Tree: Core}, Ref{Tree: Reported}, at(Core, coreSessions))
	return w
}

func (w world) scope(r *rand.Rand) *Scope {
	s := NewScope()
	for range r.Intn(8) {
		rule := w.rules[r.Intn(len(w.rules))]
		if r.Intn(4) == 0 {
			s.Except(rule)
		} else {
			s.Take(rule)
		}
	}
	return s
}

func (w world) edit(r *rand.Rand, f *Forest) {
	for range r.Intn(6) {
		at := w.leaves[r.Intn(len(w.leaves))]
		switch r.Intn(5) {
		case 0, 1:
			f.Put(at, IDLeaf(uint64(r.Intn(4))))
		case 2:
			f.Delete(at)
		case 3:
			f.Sync(w.rules[r.Intn(len(w.rules)-3)], Leaves{})
		case 4:
			rule := w.rules[r.Intn(len(w.rules)-3)]
			leaves := Leaves{}
			for _, leaf := range w.leaves {
				if leaf.Tree == rule.Tree && leaf.Path.HasPrefix(rule.Path) && r.Intn(2) == 0 {
					leaves.Set(leaf, IDLeaf(uint64(r.Intn(4))))
				}
			}
			f.Sync(rule, leaves)
		}
	}
}

func describeHeld(h Held) string {
	out := ""
	h.Each(func(r Ref, leaf []byte) { out += fmt.Sprintf("\n  %v %v = %x", r.Tree, []uint64(r.Path), leaf) })
	return out
}

// A viewer that applies the frame of every commit holds what a viewer that
// opens after the commit is sent, whatever the commit changed and whatever
// became of its scope.
func TestAFollowerHoldsWhatAFreshViewerIsSent(t *testing.T) {
	w := newWorld()
	for seed := int64(0); seed < 300; seed++ {
		r := rand.New(rand.NewSource(seed))
		f := NewForest()
		w.edit(r, f)
		f.Discard()
		scope := w.scope(r)
		held := f.HeldOf(scope)
		for step := range 40 {
			w.edit(r, f)
			next := scope
			if r.Intn(2) == 0 {
				next = w.scope(r)
			}
			frame := &Sent{}
			f.Step(f.Take(), scope, next, frame)
			held.Apply(frame)
			if want := f.HeldOf(next); !reflect.DeepEqual(map[string][]byte(held), map[string][]byte(want)) {
				t.Fatalf("seed %d step %d: the follower holds%s\na fresh viewer holds%s", seed, step, describeHeld(held), describeHeld(want))
			}
			scope = next
		}
	}
}

// A receipt of a write to a versioned entity states the whole element, so a
// viewer that applies it holds no version the element lost.
func TestAnElementReplacesWhatAViewerHeld(t *testing.T) {
	f := NewForest()
	f.Put(DeploymentID(1, 5), IDLeaf(5))
	f.Put(DeploymentVersion(1, 5, 1), IDLeaf(1))
	f.Put(DeploymentVersion(1, 5, 2), IDLeaf(2))
	scope := NewScope()
	scope.Take(Deployments(1))
	held := f.HeldOf(scope)
	f.Delete(DeploymentVersion(1, 5, 1))
	f.Put(DeploymentVersion(1, 5, 3), IDLeaf(3))
	receipt := &Sent{}
	f.Element(Deployment(1, 5), scope, true, receipt)
	held.Apply(receipt)
	if want := f.HeldOf(scope); !reflect.DeepEqual(map[string][]byte(held), map[string][]byte(want)) {
		t.Fatalf("after the receipt the viewer holds%s", describeHeld(held))
	}
	other := NewScope()
	other.Take(Deployments(2))
	unseen := &Sent{}
	f.Element(Deployment(1, 5), other, true, unseen)
	if unseen.Len() != 0 {
		t.Fatalf("a viewer that takes nothing of the element is sent %+v", unseen)
	}
	empty := &Sent{}
	f.Element(Grant(1), nil, false, empty)
	if empty.Len() != 0 {
		t.Fatalf("an element with no leaf: %+v", empty)
	}
}

func TestAnAcmeGroupKeyIsANumberABrowserReads(t *testing.T) {
	seen := map[uint64]string{}
	for i := range 2000 {
		hostname := fmt.Sprintf("app-%d.example.test", i)
		key := AcmeGroupKey(hostname)
		if key > 1<<53-1 {
			t.Fatalf("%s has the key %d, above 2^53-1", hostname, key)
		}
		if other, ok := seen[key]; ok {
			t.Fatalf("%s and %s share the key %d", hostname, other, key)
		}
		seen[key] = hostname
	}
	if AcmeGroupKey("a.example") != AcmeGroupKey("a.example") || AcmeGroupKey("a.example") == AcmeGroupKey("b.example") {
		t.Fatal("a key is not a function of its hostname")
	}
}
