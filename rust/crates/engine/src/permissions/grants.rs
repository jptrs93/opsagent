//! Validate grants against the proposed access configuration. Template expansion
//! is shared with evaluation so the same rules determine administrative access.
use super::rules::{gives_admin, kind_matches};
use crate::{Error, Result, View, series::*};
use datamodel::entities::core::*;
use std::collections::{BTreeMap, BTreeSet};

fn identifier(name: &Identifier) -> Result<()> {
    let s = &name.0;
    if s.len() > 64
        || !s.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        || !s
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return Err(Error::Invalid("invalid access identifier"));
    }
    Ok(())
}

fn selector<T>(exact: &Option<Vec<T>>, excluding: &Option<Vec<T>>) -> Result<()> {
    match (exact, excluding) {
        (Some(values), None) if !values.is_empty() => Ok(()),
        (None, Some(_)) => Ok(()),
        _ => Err(Error::Invalid(
            "expected one permission selector alternative",
        )),
    }
}

fn kinds(s: &AuthzEntityTypeSelector, deny: bool) -> Result<()> {
    selector(&s.exact_entity_types, &s.all_entity_types_excluding)?;
    if deny && kind_matches(s, AuthzEntityKind::Access) {
        return Err(Error::Invalid("cannot deny access management"));
    }
    Ok(())
}

fn rule(r: &AuthzRule) -> Result<()> {
    let s = &r.selector;
    selector(
        &s.permissions.exact_verbs,
        &s.permissions.all_verbs_excluding,
    )?;
    selector(&s.spaces.exact_spaces, &s.spaces.all_spaces_excluding)?;
    selector(
        &s.entity_refs.exact_entity_refs,
        &s.entity_refs.all_entity_refs_excluding,
    )?;
    kinds(
        &s.entity_types,
        matches!(r.effect, AuthzRuleEffect::AuthzDeny(_)),
    )
}

pub(crate) fn grant(g: &AuthzGrant) -> Result<()> {
    if let Some(name) = &g.name {
        identifier(name)?;
    }
    if g.disabled && g.builtin != AuthzGrantBuiltin::None {
        return Err(Error::Invalid("disabled built-in grant"));
    }
    let ids = match (
        &g.users.exact_users,
        &g.users.all_users_excluding,
        &g.users.exact_service_accounts,
    ) {
        (Some(v), None, None) | (None, None, Some(v)) if !v.is_empty() => v,
        (None, Some(v), None) => v,
        _ => return Err(Error::Invalid("expected one grant subject selector")),
    };
    if ids.iter().collect::<BTreeSet<_>>().len() != ids.len() {
        return Err(Error::Invalid("duplicate grant subject"));
    }
    if let AuthzGrantGrant::AuthzRule(r) = &g.grant {
        rule(r)?;
    }
    Ok(())
}

pub(crate) fn template(t: &AuthzGrantTemplate) -> Result<()> {
    identifier(&t.name)?;
    if t.spec.rules.is_empty() {
        return Err(Error::Invalid("empty grant template"));
    }
    let mut declared = BTreeMap::new();
    let mut names = BTreeSet::new();
    for arg in &t.spec.arguments {
        identifier(&arg.name)?;
        if arg.id.0 == 0
            || declared.insert(arg.id.0, arg.kind).is_some()
            || !names.insert(&arg.name.0)
        {
            return Err(Error::Invalid("invalid template argument declaration"));
        }
    }
    let mut used = BTreeSet::new();
    let mut check = |arg: &AuthzArgument, kind| {
        if declared.get(&arg.argument_id.0) != Some(&kind) {
            return Err(Error::Invalid("undeclared or mistyped template argument"));
        }
        used.insert(arg.argument_id.0);
        Ok(())
    };
    use AuthzArgumentKind as K;
    for r in &t.spec.rules {
        let s = &r.selector;
        match &s.permissions {
            AuthzTemplateSelectorPermissions::AuthzArgument(a) => check(a, K::Permission)?,
            AuthzTemplateSelectorPermissions::AuthzPermissionSelector(v) => {
                selector(&v.exact_verbs, &v.all_verbs_excluding)?
            }
        }
        match &s.spaces {
            AuthzTemplateSelectorSpaces::AuthzArgument(a) => check(a, K::Space)?,
            AuthzTemplateSelectorSpaces::AuthzSpaceSelector(v) => {
                selector(&v.exact_spaces, &v.all_spaces_excluding)?
            }
        }
        match &s.entity_types {
            AuthzTemplateSelectorEntityTypes::AuthzArgument(a) => check(a, K::EntityType)?,
            AuthzTemplateSelectorEntityTypes::AuthzEntityTypeSelector(v) => {
                kinds(v, matches!(r.effect, AuthzTemplateRuleEffect::AuthzDeny(_)))?
            }
        }
        match &s.entity_refs {
            AuthzTemplateSelectorEntityRefs::AuthzArgument(a) => check(a, K::EntityRef)?,
            AuthzTemplateSelectorEntityRefs::AuthzEntityRefSelector(v) => {
                selector(&v.exact_entity_refs, &v.all_entity_refs_excluding)?
            }
        }
    }
    if used.len() != declared.len() {
        return Err(Error::Invalid("unused template argument"));
    }
    Ok(())
}

pub(super) fn expand(
    t: &AuthzGrantTemplate,
    binding: &AuthzTemplateGrant,
) -> Result<Vec<AuthzRule>> {
    let mut args = BTreeMap::new();
    for b in &binding.args {
        if args.insert(b.argument_id.0, &b.values).is_some() {
            return Err(Error::Invalid("duplicate template binding"));
        }
    }
    if args.len() != t.spec.arguments.len() {
        return Err(Error::Invalid("wrong number of template bindings"));
    }
    let invalid = Error::Invalid("missing or mistyped template binding");
    use AuthzArgumentBindingValues as Values;
    let mut rules = Vec::with_capacity(t.spec.rules.len());
    for r in &t.spec.rules {
        let s = &r.selector;
        let permissions = match &s.permissions {
            AuthzTemplateSelectorPermissions::AuthzPermissionSelector(v) => v.clone(),
            AuthzTemplateSelectorPermissions::AuthzArgument(a) => {
                let Some(Values::AuthzPermissionValues(v)) = args.get(&a.argument_id.0) else {
                    return Err(invalid);
                };
                AuthzPermissionSelector {
                    exact_verbs: Some(v.values.clone()),
                    all_verbs_excluding: None,
                }
            }
        };
        let spaces = match &s.spaces {
            AuthzTemplateSelectorSpaces::AuthzSpaceSelector(v) => v.clone(),
            AuthzTemplateSelectorSpaces::AuthzArgument(a) => {
                let Some(Values::AuthzSpaceValues(v)) = args.get(&a.argument_id.0) else {
                    return Err(invalid);
                };
                AuthzSpaceSelector {
                    exact_spaces: Some(v.values.clone()),
                    all_spaces_excluding: None,
                }
            }
        };
        let entity_types = match &s.entity_types {
            AuthzTemplateSelectorEntityTypes::AuthzEntityTypeSelector(v) => v.clone(),
            AuthzTemplateSelectorEntityTypes::AuthzArgument(a) => {
                let Some(Values::AuthzEntityValues(v)) = args.get(&a.argument_id.0) else {
                    return Err(invalid);
                };
                AuthzEntityTypeSelector {
                    exact_entity_types: Some(v.values.clone()),
                    all_entity_types_excluding: None,
                }
            }
        };
        let entity_refs = match &s.entity_refs {
            AuthzTemplateSelectorEntityRefs::AuthzEntityRefSelector(v) => v.clone(),
            AuthzTemplateSelectorEntityRefs::AuthzArgument(a) => {
                let Some(Values::AuthzReferenceValues(v)) = args.get(&a.argument_id.0) else {
                    return Err(invalid);
                };
                AuthzEntityRefSelector {
                    exact_entity_refs: Some(v.values.clone()),
                    all_entity_refs_excluding: None,
                }
            }
        };
        let effect = match &r.effect {
            AuthzTemplateRuleEffect::AuthzAllow(a) => AuthzRuleEffect::AuthzAllow(a.clone()),
            AuthzTemplateRuleEffect::AuthzDeny(d) => AuthzRuleEffect::AuthzDeny(d.clone()),
        };
        let resolved = AuthzRule {
            effect,
            selector: AuthzSelector {
                permissions,
                spaces,
                entity_types,
                entity_refs,
            },
        };
        rule(&resolved)?;
        rules.push(resolved);
    }
    Ok(rules)
}

pub(crate) fn check_binding(view: &View<'_>, grant: &AuthzGrant) -> Result<()> {
    if let AuthzGrantGrant::AuthzTemplateGrant(b) = &grant.grant {
        expand(&view.require(b.template_id)?, b)?;
    }
    Ok(())
}

pub(crate) fn check_invite(view: &View<'_>, invite: &UserInvite) -> Result<()> {
    for offer in &invite.grants {
        match offer {
            UserInviteGrants::AuthzRule(r) => rule(r)?,
            UserInviteGrants::AuthzTemplateGrant(b) => {
                expand(&view.require(b.template_id)?, b)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn check_dependants(view: &View<'_>, template: u64) -> Result<()> {
    for (series, id) in view.referring_to(GRANT_TEMPLATE, template) {
        match series {
            GRANT => check_binding(view, &view.require(id)?)?,
            USER_INVITE => check_invite(view, &view.require(id)?)?,
            _ => unreachable!(),
        }
    }
    Ok(())
}

// The last-admin law counts approved humans, including those in recovery.
// An empty cluster can acquire its first administrator at bootstrap.
pub(crate) fn has_admin(view: &View<'_>) -> Result<bool> {
    let access = &view.laws().access;
    for id in access.enabled_grant_ids() {
        let grant = view.require::<AuthzGrant>(id)?;
        if grant.users.exact_service_accounts.is_some() {
            continue;
        }
        let admin = match grant.grant {
            AuthzGrantGrant::AuthzRule(ref r) => gives_admin(r),
            AuthzGrantGrant::AuthzTemplateGrant(ref b) => expand(&view.require(b.template_id)?, b)?
                .iter()
                .any(gives_admin),
        };
        if !admin {
            continue;
        }
        if let Some(ids) = grant.users.exact_users {
            if ids.into_iter().any(|user| access.approved(user)) {
                return Ok(true);
            }
        } else if let Some(excluded) = grant.users.all_users_excluding
            && access.approved_ids().any(|user| !excluded.contains(&user))
        {
            return Ok(true);
        }
    }
    Ok(false)
}
