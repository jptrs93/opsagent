package grants

import (
	"context"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// GrantsNamingDeployment finds a deployment in direct rules, template
// arguments and the literal scopes of the referenced template.
func GrantsNamingDeployment(ctx context.Context, q *pq.Queries, id uint64) ([]apigen.AuthzGrant, error) {
	names := func(e apigen.CoreEntityValueOneof) bool {
		entity := apigen.CoreEntity{Value: e}
		return slices.ContainsFunc(entity.References(), func(r apigen.Reference) bool {
			return r.Type == apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT && r.ID == id
		})
	}
	templates := map[uint64]bool{}
	templateRows, err := q.ListAuthzGrantTemplates(ctx)
	if err != nil {
		return nil, err
	}
	for _, row := range templateRows {
		template, err := pq.AuthzGrantTemplateEntity(row)
		if err != nil {
			return nil, err
		}
		templates[template.ID] = names(apigen.CoreEntityValueOneof{AuthzGrantTemplate: &template})
	}
	rows, err := q.ListAuthzGrants(ctx)
	if err != nil {
		return nil, err
	}
	var out []apigen.AuthzGrant
	for _, row := range rows {
		grant, err := pq.AuthzGrantEntity(row)
		if err != nil {
			return nil, err
		}
		t := grant.Grant.Value.Template
		if names(apigen.CoreEntityValueOneof{AuthzGrant: &grant}) || t != nil && templates[t.TemplateID] {
			out = append(out, grant)
		}
	}
	return out, nil
}
