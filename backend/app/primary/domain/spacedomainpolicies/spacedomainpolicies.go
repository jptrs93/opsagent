// Package spacedomainpolicies stores the cluster's space domain policies and
// keeps them consistent with the ingress routes deployments already hold: a
// policy write that would leave a route unpermitted is refused, for the
// current version of a deployment and for a version an instance still runs.
package spacedomainpolicies

import (
	"bytes"
	"context"
	"database/sql"
	"errors"
	"fmt"
	"net/http"
	"strings"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/lib/domainpolicy"
	"github.com/jptrs93/opsagent/backend/lib/engine/internaldeploy"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

var InvalidErr = apigen.NewApiErr("Invalid domain policy", "invalid_space_domain_policy", http.StatusBadRequest)
var NotFoundErr = apigen.NewApiErr("Domain policy not found", "space_domain_policy_not_found", http.StatusNotFound)
var VersionConflictErr = apigen.NewApiErr("Domain policy was modified concurrently", "space_domain_policy_version_conflict", http.StatusConflict)
var DuplicateNameErr = apigen.NewApiErr("A domain policy with this name already exists", "space_domain_policy_duplicate_name", http.StatusConflict)
var SpaceNotFoundErr = apigen.NewApiErr("Domain policy names a space that does not exist", "space_domain_policy_space_not_found", http.StatusNotFound)
var RoutesInUseErr = apigen.NewApiErr("Domain policies must keep every published hostname allowed", "space_domain_policy_routes_in_use", http.StatusConflict)

func invalidf(format string, args ...any) error {
	e := InvalidErr
	e.DisplayErr = "Invalid domain policy: " + fmt.Sprintf(format, args...)
	return e
}

// Normalize checks the policy's shape and puts its lists in canonical form.
func Normalize(policy *apigen.SpaceDomainPolicy) error {
	policy.Name = strings.TrimSpace(policy.Name)
	if policy.Name == "" || len(policy.Name) > 64 {
		return invalidf("name must be 1 to 64 characters")
	}
	if err := domainpolicy.Normalize(&policy.Rule); err != nil {
		return invalidf("%s", err)
	}
	return nil
}

func ByID(q *pq.Queries, id uint64) *pq.SpaceDomainPolicyEvent {
	row, err := q.GetSpaceDomainPolicy(context.Background(), id)
	if errors.Is(err, sql.ErrNoRows) {
		return nil
	}
	if err != nil {
		panic(err)
	}
	return row
}

// Values lists the live policies in id order.
func Values(ctx context.Context, q *pq.Queries) ([]apigen.SpaceDomainPolicy, error) {
	rows, err := q.ListSpaceDomainPolicies(ctx)
	if err != nil {
		return nil, err
	}
	out := make([]apigen.SpaceDomainPolicy, 0, len(rows))
	for _, row := range rows {
		out = append(out, row.Value)
	}
	return out, nil
}

// RequireNormal refuses a policy that Normalize would change: a write states
// the policy as it is stored.
func RequireNormal(policy *apigen.SpaceDomainPolicy) error {
	stated, err := policy.EncodeChecked()
	if err != nil {
		return invalidf("%s", err)
	}
	normal, err := apigen.DecodeSpaceDomainPolicy(stated)
	if err != nil {
		return err
	}
	if err := Normalize(normal); err != nil {
		return err
	}
	if !bytes.Equal(normal.Encode(), stated) {
		return invalidf("the name has surrounding space, or a list is not in canonical form")
	}
	return nil
}

// RequireRoutesAllowed refuses a policy set under which a hostname would no
// longer be allowed to a deployment that holds it: the current version of
// every deployment, which the caller gives, and the version every instance
// that is not final runs.
func RequireRoutesAllowed(ctx context.Context, q *pq.Queries, policies []apigen.SpaceDomainPolicy, deployments []*apigen.DeploymentRecord) error {
	type versionKey struct {
		deploymentID uint64
		version      uint32
	}
	seen := make(map[versionKey]struct{}, len(deployments))
	for _, record := range deployments {
		seen[versionKey{record.Deployment.ID, record.Version()}] = struct{}{}
	}
	pinned := map[versionKey]struct{}{}
	instances, err := q.ListNonFinalInstances(ctx)
	if err != nil {
		return err
	}
	for _, instance := range instances {
		key := versionKey{instance.Value.Deployment.DeploymentID, instance.Value.Deployment.Version}
		if _, ok := seen[key]; ok {
			continue
		}
		seen[key] = struct{}{}
		pinned[key] = struct{}{}
		record, err := q.GetDeploymentVersion(ctx, key.deploymentID, key.version)
		if err != nil {
			return err
		}
		deployments = append(deployments, record)
	}
	spaceNames := map[uint64]string{}
	var stranded []string
	for _, record := range deployments {
		if internaldeploy.IsInternalConfig(record) {
			continue
		}
		dep := &record.Deployment
		for _, hostname := range domainpolicy.Hostnames(&dep.Spec) {
			decision := domainpolicy.Decide(policies, dep.SpaceID, hostname)
			if decision.Allowed {
				continue
			}
			name, ok := spaceNames[dep.SpaceID]
			if !ok {
				space, err := q.GetSpace(ctx, dep.SpaceID)
				if err != nil {
					return err
				}
				name = space.Name
				spaceNames[dep.SpaceID] = name
			}
			held := fmt.Sprintf("%s of deployment %q in space %q", hostname, dep.Name, name)
			if _, ok := pinned[versionKey{dep.ID, record.Version()}]; ok {
				held += fmt.Sprintf(" (version %d, which an instance still runs)", record.Version())
			}
			stranded = append(stranded, held)
		}
	}
	if len(stranded) == 0 {
		return nil
	}
	const maxShown = 5
	total := len(stranded)
	if total > maxShown {
		stranded = append(stranded[:maxShown:maxShown], fmt.Sprintf("%d more", total-maxShown))
	}
	e := RoutesInUseErr
	e.DisplayErr = "This change would leave published hostnames without permission: " + strings.Join(stranded, "; ")
	return e
}
