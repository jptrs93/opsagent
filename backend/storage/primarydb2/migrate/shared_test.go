package migrate

import (
	"path/filepath"
	"reflect"
	"testing"

	old "github.com/jptrs93/opsagent/backend/apigen"
	dm "github.com/jptrs93/opsagent/backend/apigen2"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

func https(host, prefix string) old.Ingress {
	route := old.Ingress{Hostname: host}
	route.Config.Value.Https = &old.HttpsConfig{ContainerPort: 8080, BackendProtocol: 2, PathPrefix: prefix}
	return route
}

func ingresses(b *dm.Block) (created, deleted []uint64, hosts []string) {
	for _, e := range b.Core {
		for _, m := range e.Mutations {
			if dm.EntityType(m.Header.EntityType) != dm.TypeIngress {
				continue
			}
			if m.Header.Kind == dm.MutationKindDelete {
				deleted = append(deleted, m.Header.EntityID)
				continue
			}
			v := m.Value.(*dm.Ingress)
			created = append(created, v.Config.HttpsConfig.Routes[0].Target.DeploymentID)
			hosts = append(hosts, v.Hostname)
		}
	}
	return created, deleted, hosts
}

func TestAHostnameSharedByTwoDeploymentsHasOneHolder(t *testing.T) {
	ctx := t.Context()
	src, _ := fixture(t)
	q := pq.Open(src)
	defer q.Close()
	prior, err := q.GetDeploymentVersion(ctx, 42, 1)
	if err != nil {
		t.Fatal(err)
	}
	first, second := prior.Deployment, prior.Deployment
	first.Spec.Networking.Ingress = []old.Ingress{https("app.example.org", "/")}
	second.ID, second.Name = 43, "second"
	second.Spec.Networking.Ingress = []old.Ingress{https("app.example.org", "/api"), https("own.example.org", "/")}
	committed := func(*old.Block) error { return nil }
	if err = write(t, q, 9000, committed, pq.DeploymentMutation(pq.Update, &first), pq.DeploymentMutation(pq.Create, &second)); err != nil {
		t.Fatal(err)
	}
	db := newLog(t, filepath.Join(t.TempDir(), "log.db"))
	s, err := Open(ctx, q, db, testFounding(), nil)
	if err != nil {
		t.Fatal(err)
	}
	want := []Shared{{Hostname: "app.example.org", Holder: 42, Withheld: []uint64{43}}}
	if got := s.Shared(); !reflect.DeepEqual(got, want) || s.Report().Ingresses != 2 {
		t.Fatalf("shared %+v, report %+v", got, s.Report())
	}

	// The holder lets the hostname go and the deployment that waited
	// publishes it in the same block.
	first.Spec.Networking.Ingress = nil
	var pending *Pending
	err = write(t, q, 9100, func(b *old.Block) (err error) {
		pending, err = s.Prepare(ctx, b)
		return err
	}, pq.DeploymentMutation(pq.Update, &first))
	if err != nil {
		t.Fatal(err)
	}
	sealed, err := pending.Commit()
	if err != nil {
		t.Fatal(err)
	}
	created, deleted, hosts := ingresses(sealed)
	if !reflect.DeepEqual(created, []uint64{43}) || len(deleted) != 1 || !reflect.DeepEqual(hosts, []string{"app.example.org"}) || len(s.Shared()) != 0 {
		t.Fatalf("created for %v, deleted %v, hosts %v, shared %+v", created, deleted, hosts, s.Shared())
	}
	if err = s.Check(ctx); err != nil {
		t.Fatal(err)
	}

	// A deployment that claims the hostname again waits in its turn, and a
	// restart rebuilds who holds what.
	first.Spec.Networking.Ingress = []old.Ingress{https("app.example.org", "/")}
	if err = write(t, q, 9200, committed, pq.DeploymentMutation(pq.Update, &first)); err != nil {
		t.Fatal(err)
	}
	reopened, err := Open(ctx, q, db, testFounding(), nil)
	if err != nil {
		t.Fatal(err)
	}
	want = []Shared{{Hostname: "app.example.org", Holder: 43, Withheld: []uint64{42}}}
	if got := reopened.Shared(); !reflect.DeepEqual(got, want) || reopened.Report().Ingresses != 3 {
		t.Fatalf("shared %+v, report %+v", got, reopened.Report())
	}
}
