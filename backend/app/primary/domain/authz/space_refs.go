package authz

import (
	"context"
	"slices"

	"github.com/jptrs93/opsagent/backend/apigen"
	"github.com/jptrs93/opsagent/backend/storage/primarydb/pq"
)

// SpaceReferences counts the live access rows that name one space by id:
// grants through a rule selector, an entity ref, or a template binding, and
// templates through a literal selector in one of their rules.
type SpaceReferences struct {
	Grants    int
	Templates int
}

func CountSpaceReferences(ctx context.Context, q *pq.Queries, spaceID uint64) (SpaceReferences, error) {
	var refs SpaceReferences
	grants, err := q.ListAuthzGrants(ctx)
	if err != nil {
		return refs, err
	}
	for _, row := range grants {
		grant, err := pq.AuthzGrantEntity(row)
		if err != nil {
			return refs, err
		}
		if grantNamesSpace(grant.Grant, spaceID) {
			refs.Grants++
		}
	}
	templates, err := q.ListAuthzGrantTemplates(ctx)
	if err != nil {
		return refs, err
	}
	for _, row := range templates {
		template, err := pq.AuthzGrantTemplateEntity(row)
		if err != nil {
			return refs, err
		}
		if slices.ContainsFunc(template.Spec.Rules, func(r apigen.AuthzTemplateRule) bool {
			return templateSelectorNamesSpace(r.Selector, spaceID)
		}) {
			refs.Templates++
		}
	}
	return refs, nil
}

func grantNamesSpace(source apigen.AuthzGrantSource, spaceID uint64) bool {
	if source.Value.Rule != nil {
		return selectorNamesSpace(source.Value.Rule.Selector, spaceID)
	}
	if source.Value.Template == nil {
		return false
	}
	for _, binding := range source.Value.Template.Args {
		v := binding.Values.Value
		if v.Spaces != nil && slices.Contains(v.Spaces.Values, spaceID) {
			return true
		}
		if v.EntityRefs != nil && entityRefsNameSpace(v.EntityRefs.Values, spaceID) {
			return true
		}
	}
	return false
}

func selectorNamesSpace(sel apigen.AuthzSelector, spaceID uint64) bool {
	return spaceSelectorNamesSpace(sel.Spaces, spaceID) || entityRefSelectorNamesSpace(sel.EntityRefs, spaceID)
}

func templateSelectorNamesSpace(sel apigen.AuthzTemplateSelector, spaceID uint64) bool {
	if s := sel.Spaces.Value.Selector; s != nil && spaceSelectorNamesSpace(*s, spaceID) {
		return true
	}
	if s := sel.EntityRefs.Value.Selector; s != nil && entityRefSelectorNamesSpace(*s, spaceID) {
		return true
	}
	return false
}

func spaceSelectorNamesSpace(sel apigen.AuthzSpaceSelector, spaceID uint64) bool {
	return slices.Contains(sel.ExactSpaces.Value.Values, spaceID) || slices.Contains(sel.AllSpacesExcluding.Value.Values, spaceID)
}

func entityRefSelectorNamesSpace(sel apigen.AuthzEntityRefSelector, spaceID uint64) bool {
	return entityRefsNameSpace(sel.ExactEntityRefs.Value.Values, spaceID) || entityRefsNameSpace(sel.AllEntityRefsExcluding.Value.Values, spaceID)
}

func entityRefsNameSpace(refs []apigen.AuthzEntityRef, spaceID uint64) bool {
	return slices.ContainsFunc(refs, func(ref apigen.AuthzEntityRef) bool {
		return ref.Target.Value.Space != nil && *ref.Target.Value.Space == spaceID
	})
}

// GrantsNamingEntity lists the grants that name one entity by id: through an
// entity ref of a rule selector, through an entity ref bound to a template
// argument, or through a template whose rule names the entity literally.
func GrantsNamingEntity(ctx context.Context, q *pq.Queries, t apigen.CoreEntityType, id uint64) ([]apigen.AuthzGrant, error) {
	names := func(refs []apigen.AuthzEntityRef) bool {
		return slices.ContainsFunc(refs, func(ref apigen.AuthzEntityRef) bool {
			target := entityRefTarget(ref, t)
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

func entityRefTarget(ref apigen.AuthzEntityRef, t apigen.CoreEntityType) *uint64 {
	switch target := ref.Target.Value; t {
	case apigen.CoreEntityType_CORE_ENTITY_DEPLOYMENT:
		return target.Deployment
	case apigen.CoreEntityType_CORE_ENTITY_SECRET:
		return target.Secret
	case apigen.CoreEntityType_CORE_ENTITY_PLAIN_VALUE:
		return target.PlainValue
	case apigen.CoreEntityType_CORE_ENTITY_ASSET:
		return target.Asset
	}
	return nil
}
