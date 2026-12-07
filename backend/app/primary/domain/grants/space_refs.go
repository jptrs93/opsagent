package grants

import (
	"context"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// GrantsNamingDeployment lists the grants that name one deployment: through
// an entity ref of a rule selector, through an entity ref bound to a template
// argument, or through a template whose rule names the deployment literally.
func GrantsNamingDeployment(ctx context.Context, q *pq.Queries, id uint64) ([]apigen.AuthzGrant, error) {
	names := func(refs []apigen.AuthzEntityRef) bool {
		return slices.ContainsFunc(refs, func(ref apigen.AuthzEntityRef) bool {
			target := ref.Target.Value.Value.Deployment
			return target != nil && *target == id
		})
	}
	selectorNames := func(sel apigen.AuthzEntityRefSelector) bool {
		return names(sel.ExactEntityRefs.Value.Values) || names(sel.AllEntityRefsExcluding.Value.Values)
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
		templates[template.ID] = slices.ContainsFunc(template.Spec.Rules, func(r apigen.AuthzTemplateRule) bool {
			s := r.Selector.EntityRefs.Value.Selector
			return s != nil && selectorNames(*s)
		})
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
		source := grant.Grant.Value
		switch {
		case source.Rule != nil:
			if selectorNames(source.Rule.Selector.EntityRefs) {
				out = append(out, grant)
			}
		case source.Template != nil:
			if templates[source.Template.TemplateID] || slices.ContainsFunc(source.Template.Args, func(b apigen.AuthzArgumentBinding) bool {
				return b.Values.Value.EntityRefs != nil && names(b.Values.Value.EntityRefs.Values)
			}) {
				out = append(out, grant)
			}
		}
	}
	return out, nil
}
