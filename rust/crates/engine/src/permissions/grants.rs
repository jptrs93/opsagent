//! Validate grants against the proposed access configuration. Template expansion
//! is shared with evaluation so the same rules determine administrative access.
use super::rules::{Spaces, gives_admin, rule_spaces};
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

fn stated_once<T: Ord>(values: &[T]) -> Result<()> {
    if values.is_empty() || values.iter().collect::<BTreeSet<_>>().len() != values.len() {
        return Err(Error::Invalid("expected distinct values, at least one"));
    }
    Ok(())
}

fn listed<T>(values: &[T]) -> Result<()> {
    if values.is_empty() {
        return Err(Error::Invalid("expected at least one value"));
    }
    Ok(())
}

fn spaces(spaces: Spaces<'_>) -> Result<()> {
    match spaces {
        Spaces::Listed(values) => listed(values),
        Spaces::All => Ok(()),
    }
}

fn deny_access(deny: bool) -> Result<()> {
    if deny {
        return Err(Error::Invalid("cannot deny access management"));
    }
    Ok(())
}

fn rule(r: &AuthzRule) -> Result<()> {
    use AuthzRuleKind::*;
    match &r.kind {
        AuthzDeploymentRule(k) => {
            stated_once(&k.permissions)?;
            match &k.scope {
                AuthzDeploymentRuleScope::AuthzDeploymentValues(v) => listed(&v.values),
                AuthzDeploymentRuleScope::AuthzSpaceValues(_)
                | AuthzDeploymentRuleScope::AuthzAllSpaces(_) => {
                    spaces(rule_spaces(&r.kind).unwrap())
                }
            }
        }
        AuthzSecretRule(k) => stated_once(&k.permissions).and(spaces((&k.spaces).into())),
        AuthzPlainValueRule(k) => stated_once(&k.permissions).and(spaces((&k.spaces).into())),
        AuthzAssetRule(k) => stated_once(&k.permissions).and(spaces((&k.spaces).into())),
        AuthzNetworkPolicyRule(k) => stated_once(&k.permissions),
        AuthzServiceAccountRule(k) => {
            stated_once(&k.permissions)?;
            match &k.service_accounts {
                AuthzServiceAccountRuleServiceAccounts::AuthzServiceAccountValues(v) => {
                    listed(&v.values)
                }
                AuthzServiceAccountRuleServiceAccounts::AuthzAllServiceAccounts(_) => Ok(()),
            }
        }
        AuthzNodeRule(k) => stated_once(&k.permissions),
        AuthzSpaceRule(k) => stated_once(&k.permissions),
        AuthzNodeAccessPolicyRule(k) => stated_once(&k.permissions),
        AuthzSpaceDomainPolicyRule(k) => stated_once(&k.permissions),
        AuthzClusterRule(k) => stated_once(&k.permissions),
        AuthzUserRule(k) => stated_once(&k.permissions),
        AuthzAccessRule(k) => {
            deny_access(matches!(r.effect, AuthzRuleEffect::AuthzDeny(_)))?;
            stated_once(&k.permissions)
        }
    }
}

pub(crate) fn rules(r: &AuthzRules) -> Result<()> {
    if r.rules.is_empty() {
        return Err(Error::Invalid("empty grant"));
    }
    r.rules.iter().try_for_each(rule)
}

pub(crate) fn grant(g: &AuthzGrant) -> Result<()> {
    if let Some(name) = &g.name {
        identifier(name)?;
    }
    if g.disabled && g.builtin != AuthzGrantBuiltin::None {
        return Err(Error::Invalid("disabled built-in grant"));
    }
    let ids = match &g.users {
        AuthzGrantUsers::AuthzExactUsers(v) => {
            listed(&v.users)?;
            &v.users
        }
        AuthzGrantUsers::AuthzAllUsers(v) => &v.excluding,
        AuthzGrantUsers::AuthzExactServiceAccounts(v) => {
            listed(&v.service_accounts)?;
            &v.service_accounts
        }
    };
    if ids.iter().collect::<BTreeSet<_>>().len() != ids.len() {
        return Err(Error::Invalid("duplicate grant subject"));
    }
    if let AuthzGrantGrant::AuthzRules(r) = &g.grant {
        rules(r)?;
    }
    Ok(())
}

pub(crate) enum Scope<'a, T> {
    Argument(&'a AuthzArgument),
    Fixed(&'a T),
    All,
}

pub(crate) trait Scoped<T> {
    fn scope(&self) -> Scope<'_, T>;
}

macro_rules! scoped {
    ($fixed:ident, $all:ident: $($ty:ident),+) => {
        $(impl Scoped<$fixed> for $ty {
            fn scope(&self) -> Scope<'_, $fixed> {
                match self {
                    Self::AuthzArgument(a) => Scope::Argument(a),
                    Self::$fixed(v) => Scope::Fixed(v),
                    Self::$all(_) => Scope::All,
                }
            }
        })+
    };
}

scoped!(
    AuthzSpaceValues, AuthzAllSpaces:
    AuthzSecretTemplateRuleSpaces,
    AuthzPlainValueTemplateRuleSpaces,
    AuthzAssetTemplateRuleSpaces
);
scoped!(
    AuthzServiceAccountValues, AuthzAllServiceAccounts:
    AuthzServiceAccountTemplateRuleServiceAccounts
);

pub(crate) struct TemplateScopes<'a> {
    pub(crate) spaces: Option<Scope<'a, AuthzSpaceValues>>,
    pub(crate) deployments: Option<&'a AuthzDeploymentValues>,
    pub(crate) service_accounts: Option<Scope<'a, AuthzServiceAccountValues>>,
    /// The argument of a deployment rule, declared as spaces or as deployments.
    pub(crate) either: Option<&'a AuthzArgument>,
}

pub(crate) fn template_scopes(kind: &AuthzTemplateRuleKind) -> TemplateScopes<'_> {
    use AuthzTemplateRuleKind::*;
    let mut scopes = TemplateScopes {
        spaces: None,
        deployments: None,
        service_accounts: None,
        either: None,
    };
    match kind {
        AuthzDeploymentTemplateRule(k) => match &k.scope {
            AuthzDeploymentTemplateRuleScope::AuthzArgument(a) => scopes.either = Some(a),
            AuthzDeploymentTemplateRuleScope::AuthzSpaceValues(s) => {
                scopes.spaces = Some(Scope::Fixed(s))
            }
            AuthzDeploymentTemplateRuleScope::AuthzAllSpaces(_) => scopes.spaces = Some(Scope::All),
            AuthzDeploymentTemplateRuleScope::AuthzDeploymentValues(d) => {
                scopes.deployments = Some(d)
            }
        },
        AuthzSecretTemplateRule(k) => scopes.spaces = Some(k.spaces.scope()),
        AuthzPlainValueTemplateRule(k) => scopes.spaces = Some(k.spaces.scope()),
        AuthzAssetTemplateRule(k) => scopes.spaces = Some(k.spaces.scope()),
        AuthzServiceAccountTemplateRule(k) => {
            scopes.service_accounts = Some(k.service_accounts.scope())
        }
        AuthzNetworkPolicyRule(_)
        | AuthzNodeRule(_)
        | AuthzSpaceRule(_)
        | AuthzNodeAccessPolicyRule(_)
        | AuthzSpaceDomainPolicyRule(_)
        | AuthzClusterRule(_)
        | AuthzUserRule(_)
        | AuthzAccessRule(_) => {}
    }
    scopes
}

fn template_permissions(r: &AuthzTemplateRule) -> Result<()> {
    use AuthzTemplateRuleKind::*;
    match &r.kind {
        AuthzDeploymentTemplateRule(k) => stated_once(&k.permissions),
        AuthzSecretTemplateRule(k) => stated_once(&k.permissions),
        AuthzPlainValueTemplateRule(k) => stated_once(&k.permissions),
        AuthzAssetTemplateRule(k) => stated_once(&k.permissions),
        AuthzNetworkPolicyRule(k) => stated_once(&k.permissions),
        AuthzServiceAccountTemplateRule(k) => stated_once(&k.permissions),
        AuthzNodeRule(k) => stated_once(&k.permissions),
        AuthzSpaceRule(k) => stated_once(&k.permissions),
        AuthzNodeAccessPolicyRule(k) => stated_once(&k.permissions),
        AuthzSpaceDomainPolicyRule(k) => stated_once(&k.permissions),
        AuthzClusterRule(k) => stated_once(&k.permissions),
        AuthzUserRule(k) => stated_once(&k.permissions),
        AuthzAccessRule(k) => {
            deny_access(matches!(r.effect, AuthzTemplateRuleEffect::AuthzDeny(_)))?;
            stated_once(&k.permissions)
        }
    }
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
    use AuthzArgumentKind as K;
    let mut check = |arg: &AuthzArgument, kinds: &[K]| {
        if !declared
            .get(&arg.argument_id.0)
            .is_some_and(|kind| kinds.contains(kind))
        {
            return Err(Error::Invalid("undeclared or mistyped template argument"));
        }
        used.insert(arg.argument_id.0);
        Ok(())
    };
    for r in &t.spec.rules {
        template_permissions(r)?;
        let scopes = template_scopes(&r.kind);
        if let Some(a) = scopes.either {
            check(a, &[K::Space, K::Deployment])?;
        }
        match scopes.spaces {
            Some(Scope::Argument(a)) => check(a, &[K::Space])?,
            Some(Scope::Fixed(v)) => listed(&v.values)?,
            Some(Scope::All) | None => {}
        }
        if let Some(v) = scopes.deployments {
            listed(&v.values)?;
        }
        match scopes.service_accounts {
            Some(Scope::Argument(a)) => check(a, &[K::ServiceAccount])?,
            Some(Scope::Fixed(v)) => listed(&v.values)?,
            Some(Scope::All) | None => {}
        }
    }
    if used.len() != declared.len() {
        return Err(Error::Invalid("unused template argument"));
    }
    Ok(())
}

pub(crate) fn expand(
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
    let invalid = || Error::Invalid("missing or mistyped template binding");
    use AuthzArgumentBindingValues as Values;
    let spaces = |scope: Scope<'_, AuthzSpaceValues>| match scope {
        Scope::All => Ok(None),
        Scope::Fixed(v) => Ok(Some(v.clone())),
        Scope::Argument(a) => match args.get(&a.argument_id.0) {
            Some(Values::AuthzSpaceValues(v)) => Ok(Some((*v).clone())),
            _ => Err(invalid()),
        },
    };
    macro_rules! held {
        ($ty:ident, $listed:expr) => {
            match $listed {
                Some(values) => $ty::AuthzSpaceValues(values),
                None => $ty::AuthzAllSpaces(AuthzAllSpaces {}),
            }
        };
    }
    use AuthzDeploymentRuleScope as Held;
    use AuthzDeploymentTemplateRuleScope as Stated;
    let deployment_scope = |scope: &Stated| match scope {
        Stated::AuthzSpaceValues(s) => Ok(Held::AuthzSpaceValues(s.clone())),
        Stated::AuthzAllSpaces(a) => Ok(Held::AuthzAllSpaces(a.clone())),
        Stated::AuthzDeploymentValues(d) => Ok(Held::AuthzDeploymentValues(d.clone())),
        Stated::AuthzArgument(a) => match args.get(&a.argument_id.0) {
            Some(Values::AuthzSpaceValues(v)) => Ok(Held::AuthzSpaceValues((*v).clone())),
            Some(Values::AuthzDeploymentValues(v)) => Ok(Held::AuthzDeploymentValues((*v).clone())),
            _ => Err(invalid()),
        },
    };
    use AuthzServiceAccountRuleServiceAccounts as Accounts;
    let service_accounts = |scope: Scope<'_, AuthzServiceAccountValues>| match scope {
        Scope::All => Ok(Accounts::AuthzAllServiceAccounts(
            AuthzAllServiceAccounts {},
        )),
        Scope::Fixed(v) => Ok(Accounts::AuthzServiceAccountValues(v.clone())),
        Scope::Argument(a) => match args.get(&a.argument_id.0) {
            Some(Values::AuthzServiceAccountValues(v)) => {
                Ok(Accounts::AuthzServiceAccountValues((*v).clone()))
            }
            _ => Err(invalid()),
        },
    };
    use AuthzRuleKind as R;
    use AuthzTemplateRuleKind as T;
    let mut rules = Vec::with_capacity(t.spec.rules.len());
    for r in &t.spec.rules {
        let kind = match &r.kind {
            T::AuthzDeploymentTemplateRule(k) => R::AuthzDeploymentRule(AuthzDeploymentRule {
                permissions: k.permissions.clone(),
                scope: deployment_scope(&k.scope)?,
            }),
            T::AuthzSecretTemplateRule(k) => R::AuthzSecretRule(AuthzSecretRule {
                permissions: k.permissions.clone(),
                spaces: held!(AuthzSecretRuleSpaces, spaces(k.spaces.scope())?),
            }),
            T::AuthzPlainValueTemplateRule(k) => R::AuthzPlainValueRule(AuthzPlainValueRule {
                permissions: k.permissions.clone(),
                spaces: held!(AuthzPlainValueRuleSpaces, spaces(k.spaces.scope())?),
            }),
            T::AuthzAssetTemplateRule(k) => R::AuthzAssetRule(AuthzAssetRule {
                permissions: k.permissions.clone(),
                spaces: held!(AuthzAssetRuleSpaces, spaces(k.spaces.scope())?),
            }),
            T::AuthzNetworkPolicyRule(k) => R::AuthzNetworkPolicyRule(k.clone()),
            T::AuthzServiceAccountTemplateRule(k) => {
                R::AuthzServiceAccountRule(AuthzServiceAccountRule {
                    permissions: k.permissions.clone(),
                    service_accounts: service_accounts(k.service_accounts.scope())?,
                })
            }
            T::AuthzNodeRule(k) => R::AuthzNodeRule(k.clone()),
            T::AuthzSpaceRule(k) => R::AuthzSpaceRule(k.clone()),
            T::AuthzNodeAccessPolicyRule(k) => R::AuthzNodeAccessPolicyRule(k.clone()),
            T::AuthzSpaceDomainPolicyRule(k) => R::AuthzSpaceDomainPolicyRule(k.clone()),
            T::AuthzClusterRule(k) => R::AuthzClusterRule(k.clone()),
            T::AuthzUserRule(k) => R::AuthzUserRule(k.clone()),
            T::AuthzAccessRule(k) => R::AuthzAccessRule(k.clone()),
        };
        let effect = match &r.effect {
            AuthzTemplateRuleEffect::AuthzAllow(a) => AuthzRuleEffect::AuthzAllow(a.clone()),
            AuthzTemplateRuleEffect::AuthzDeny(d) => AuthzRuleEffect::AuthzDeny(d.clone()),
        };
        let resolved = AuthzRule { effect, kind };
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
    for offer in &invite.unredacted.grants {
        match offer {
            UserInviteGrants::AuthzRules(r) => rules(r)?,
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
            USER_INVITE => {}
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
        if matches!(grant.users, AuthzGrantUsers::AuthzExactServiceAccounts(_)) {
            continue;
        }
        let admin = match grant.grant {
            AuthzGrantGrant::AuthzRules(ref r) => r.rules.iter().any(gives_admin),
            AuthzGrantGrant::AuthzTemplateGrant(ref b) => expand(&view.require(b.template_id)?, b)?
                .iter()
                .any(gives_admin),
        };
        if !admin {
            continue;
        }
        let selects = match grant.users {
            AuthzGrantUsers::AuthzExactUsers(v) => {
                v.users.into_iter().any(|user| access.approved(user))
            }
            AuthzGrantUsers::AuthzAllUsers(v) => access
                .approved_ids()
                .any(|user| !v.excluding.contains(&user)),
            AuthzGrantUsers::AuthzExactServiceAccounts(_) => unreachable!(),
        };
        if selects {
            return Ok(true);
        }
    }
    Ok(false)
}
