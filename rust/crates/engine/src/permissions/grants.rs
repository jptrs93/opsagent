//! Validate grants against the proposed access configuration. Template expansion
//! is shared with evaluation so the same rules determine administrative access.
use super::rules::{Spaces, gives_admin, rule_spaces};
use crate::{Error, Result, View, hold, law, series::*};
use datamodel::{entities::core::*, laws::Law};
use std::collections::{BTreeMap, BTreeSet};

fn identifier(name: &Identifier) -> Result<()> {
    let s = &name.0;
    hold(
        s.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'),
        &law::IDENTIFIER_LOWER_SNAKE,
    )?;
    hold(s.len() <= 64, &law::IDENTIFIER_MAX_LENGTH)
}

fn stated_once<T: Ord>(values: &[T], law: &'static Law) -> Result<()> {
    hold(
        !values.is_empty() && values.iter().collect::<BTreeSet<_>>().len() == values.len(),
        law,
    )
}

fn spaces(spaces: Spaces<'_>) -> Result<()> {
    match spaces {
        Spaces::Listed(values) => hold(
            !values.is_empty(),
            &law::AUTHZ_SPACE_VALUES_VALUES_NOT_EMPTY,
        ),
        Spaces::All => Ok(()),
    }
}

fn rule(r: &AuthzRule) -> Result<()> {
    use AuthzRuleKind::*;
    match &r.kind {
        AuthzDeploymentRule(k) => {
            stated_once(&k.permissions, &law::AUTHZ_RULE_PERMISSIONS_STATED_ONCE)?;
            match &k.scope {
                AuthzDeploymentRuleScope::AuthzDeploymentValues(v) => hold(
                    !v.values.is_empty(),
                    &law::AUTHZ_DEPLOYMENT_VALUES_VALUES_NOT_EMPTY,
                ),
                AuthzDeploymentRuleScope::AuthzSpaceValues(_)
                | AuthzDeploymentRuleScope::AuthzAllSpaces(_) => {
                    spaces(rule_spaces(&r.kind).unwrap())
                }
            }
        }
        AuthzSecretRule(k) => stated_once(&k.permissions, &law::AUTHZ_RULE_PERMISSIONS_STATED_ONCE)
            .and(spaces((&k.spaces).into())),
        AuthzPlainValueRule(k) => {
            stated_once(&k.permissions, &law::AUTHZ_RULE_PERMISSIONS_STATED_ONCE)
                .and(spaces((&k.spaces).into()))
        }
        AuthzAssetRule(k) => stated_once(&k.permissions, &law::AUTHZ_RULE_PERMISSIONS_STATED_ONCE)
            .and(spaces((&k.spaces).into())),
        AuthzNetworkPolicyRule(k) => {
            stated_once(&k.permissions, &law::AUTHZ_RULE_PERMISSIONS_STATED_ONCE)
        }
        AuthzServiceAccountRule(k) => {
            stated_once(&k.permissions, &law::AUTHZ_RULE_PERMISSIONS_STATED_ONCE)?;
            match &k.service_accounts {
                AuthzServiceAccountRuleServiceAccounts::AuthzServiceAccountValues(v) => hold(
                    !v.values.is_empty(),
                    &law::AUTHZ_SERVICE_ACCOUNT_VALUES_VALUES_NOT_EMPTY,
                ),
                AuthzServiceAccountRuleServiceAccounts::AuthzAllServiceAccounts(_) => Ok(()),
            }
        }
        AuthzNodeRule(k) => stated_once(&k.permissions, &law::AUTHZ_RULE_PERMISSIONS_STATED_ONCE),
        AuthzSpaceRule(k) => stated_once(&k.permissions, &law::AUTHZ_RULE_PERMISSIONS_STATED_ONCE),
        AuthzNodeAccessPolicyRule(k) => {
            stated_once(&k.permissions, &law::AUTHZ_RULE_PERMISSIONS_STATED_ONCE)
        }
        AuthzSpaceDomainPolicyRule(k) => {
            stated_once(&k.permissions, &law::AUTHZ_RULE_PERMISSIONS_STATED_ONCE)
        }
        AuthzClusterRule(k) => {
            stated_once(&k.permissions, &law::AUTHZ_RULE_PERMISSIONS_STATED_ONCE)
        }
        AuthzUserRule(k) => stated_once(&k.permissions, &law::AUTHZ_RULE_PERMISSIONS_STATED_ONCE),
        AuthzAccessRule(k) => {
            hold(
                !matches!(r.effect, AuthzRuleEffect::AuthzDeny(_)),
                &law::AUTHZ_RULE_CANNOT_DENY_ACCESS,
            )?;
            stated_once(&k.permissions, &law::AUTHZ_RULE_PERMISSIONS_STATED_ONCE)
        }
    }
}

pub(crate) fn rules(r: &AuthzRules) -> Result<()> {
    hold(!r.rules.is_empty(), &law::AUTHZ_RULES_RULES_NOT_EMPTY)?;
    r.rules.iter().try_for_each(rule)
}

pub(crate) fn grant(g: &AuthzGrant) -> Result<()> {
    if let Some(name) = &g.name {
        identifier(name)?;
    }
    hold(
        !g.disabled || g.builtin == AuthzGrantBuiltin::None,
        &law::AUTHZ_GRANT_BUILTIN_ALWAYS_ENABLED,
    )?;
    let (ids, distinct) = match &g.users {
        AuthzGrantUsers::AuthzExactUsers(v) => {
            hold(!v.users.is_empty(), &law::AUTHZ_EXACT_USERS_NOT_EMPTY)?;
            (&v.users, &law::AUTHZ_EXACT_USERS_DISTINCT)
        }
        AuthzGrantUsers::AuthzAllUsers(v) => (&v.excluding, &law::AUTHZ_ALL_USERS_DISTINCT),
        AuthzGrantUsers::AuthzExactServiceAccounts(v) => {
            hold(
                !v.service_accounts.is_empty(),
                &law::AUTHZ_EXACT_SERVICE_ACCOUNTS_NOT_EMPTY,
            )?;
            (
                &v.service_accounts,
                &law::AUTHZ_EXACT_SERVICE_ACCOUNTS_DISTINCT,
            )
        }
    };
    hold(
        ids.iter().collect::<BTreeSet<_>>().len() == ids.len(),
        distinct,
    )?;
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
        AuthzDeploymentTemplateRule(k) => stated_once(
            &k.permissions,
            &law::AUTHZ_TEMPLATE_RULE_PERMISSIONS_STATED_ONCE,
        ),
        AuthzSecretTemplateRule(k) => stated_once(
            &k.permissions,
            &law::AUTHZ_TEMPLATE_RULE_PERMISSIONS_STATED_ONCE,
        ),
        AuthzPlainValueTemplateRule(k) => stated_once(
            &k.permissions,
            &law::AUTHZ_TEMPLATE_RULE_PERMISSIONS_STATED_ONCE,
        ),
        AuthzAssetTemplateRule(k) => stated_once(
            &k.permissions,
            &law::AUTHZ_TEMPLATE_RULE_PERMISSIONS_STATED_ONCE,
        ),
        AuthzNetworkPolicyRule(k) => stated_once(
            &k.permissions,
            &law::AUTHZ_TEMPLATE_RULE_PERMISSIONS_STATED_ONCE,
        ),
        AuthzServiceAccountTemplateRule(k) => stated_once(
            &k.permissions,
            &law::AUTHZ_TEMPLATE_RULE_PERMISSIONS_STATED_ONCE,
        ),
        AuthzNodeRule(k) => stated_once(
            &k.permissions,
            &law::AUTHZ_TEMPLATE_RULE_PERMISSIONS_STATED_ONCE,
        ),
        AuthzSpaceRule(k) => stated_once(
            &k.permissions,
            &law::AUTHZ_TEMPLATE_RULE_PERMISSIONS_STATED_ONCE,
        ),
        AuthzNodeAccessPolicyRule(k) => stated_once(
            &k.permissions,
            &law::AUTHZ_TEMPLATE_RULE_PERMISSIONS_STATED_ONCE,
        ),
        AuthzSpaceDomainPolicyRule(k) => stated_once(
            &k.permissions,
            &law::AUTHZ_TEMPLATE_RULE_PERMISSIONS_STATED_ONCE,
        ),
        AuthzClusterRule(k) => stated_once(
            &k.permissions,
            &law::AUTHZ_TEMPLATE_RULE_PERMISSIONS_STATED_ONCE,
        ),
        AuthzUserRule(k) => stated_once(
            &k.permissions,
            &law::AUTHZ_TEMPLATE_RULE_PERMISSIONS_STATED_ONCE,
        ),
        AuthzAccessRule(k) => {
            hold(
                !matches!(r.effect, AuthzTemplateRuleEffect::AuthzDeny(_)),
                &law::AUTHZ_TEMPLATE_RULE_CANNOT_DENY_ACCESS,
            )?;
            stated_once(
                &k.permissions,
                &law::AUTHZ_TEMPLATE_RULE_PERMISSIONS_STATED_ONCE,
            )
        }
    }
}

pub(crate) fn template(t: &AuthzGrantTemplate) -> Result<()> {
    identifier(&t.name)?;
    hold(
        !t.spec.rules.is_empty(),
        &law::AUTHZ_GRANT_TEMPLATE_SPEC_RULES_NOT_EMPTY,
    )?;
    let mut declared = BTreeMap::new();
    let mut names = BTreeSet::new();
    for arg in &t.spec.arguments {
        identifier(&arg.name)?;
        hold(arg.id.0 != 0, &law::POSITIVE_U32_POSITIVE)?;
        hold(
            declared.insert(arg.id.0, arg.kind).is_none(),
            &law::AUTHZ_GRANT_TEMPLATE_SPEC_ARGUMENT_IDS_UNIQUE,
        )?;
        hold(
            names.insert(&arg.name.0),
            &law::AUTHZ_GRANT_TEMPLATE_SPEC_ARGUMENT_NAMES_UNIQUE,
        )?;
    }
    let mut used = BTreeSet::new();
    use AuthzArgumentKind as K;
    let mut check = |arg: &AuthzArgument, kinds: &[K]| -> Result<()> {
        hold(
            declared
                .get(&arg.argument_id.0)
                .is_some_and(|kind| kinds.contains(kind)),
            &law::AUTHZ_GRANT_TEMPLATE_SPEC_ARGUMENTS_DECLARED,
        )?;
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
            Some(Scope::Fixed(v)) => hold(
                !v.values.is_empty(),
                &law::AUTHZ_SPACE_VALUES_VALUES_NOT_EMPTY,
            )?,
            Some(Scope::All) | None => {}
        }
        if let Some(v) = scopes.deployments {
            hold(
                !v.values.is_empty(),
                &law::AUTHZ_DEPLOYMENT_VALUES_VALUES_NOT_EMPTY,
            )?;
        }
        match scopes.service_accounts {
            Some(Scope::Argument(a)) => check(a, &[K::ServiceAccount])?,
            Some(Scope::Fixed(v)) => hold(
                !v.values.is_empty(),
                &law::AUTHZ_SERVICE_ACCOUNT_VALUES_VALUES_NOT_EMPTY,
            )?,
            Some(Scope::All) | None => {}
        }
    }
    hold(
        used.len() == declared.len(),
        &law::AUTHZ_GRANT_TEMPLATE_SPEC_ARGUMENTS_USED,
    )
}

pub(crate) fn expand(
    t: &AuthzGrantTemplate,
    binding: &AuthzTemplateGrant,
) -> Result<Vec<AuthzRule>> {
    let mut args = BTreeMap::new();
    for b in &binding.args {
        hold(
            args.insert(b.argument_id.0, &b.values).is_none(),
            if t.spec.arguments.iter().any(|a| a.id == b.argument_id) {
                &law::AUTHZ_TEMPLATE_GRANT_EVERY_ARGUMENT_BOUND_ONCE
            } else {
                &law::AUTHZ_TEMPLATE_GRANT_EVERY_BINDING_DECLARED
            },
        )?;
    }
    hold(
        args.len() >= t.spec.arguments.len(),
        &law::AUTHZ_TEMPLATE_GRANT_EVERY_ARGUMENT_BOUND_ONCE,
    )?;
    hold(
        args.len() == t.spec.arguments.len(),
        &law::AUTHZ_TEMPLATE_GRANT_EVERY_BINDING_DECLARED,
    )?;
    let invalid = |held: Option<&&AuthzArgumentBindingValues>| {
        Error::Law(match held {
            Some(_) => &law::AUTHZ_TEMPLATE_GRANT_BINDING_TYPES_MATCH,
            None => &law::AUTHZ_TEMPLATE_GRANT_EVERY_ARGUMENT_BOUND_ONCE,
        })
    };
    use AuthzArgumentBindingValues as Values;
    let spaces = |scope: Scope<'_, AuthzSpaceValues>| match scope {
        Scope::All => Ok(None),
        Scope::Fixed(v) => Ok(Some(v.clone())),
        Scope::Argument(a) => match args.get(&a.argument_id.0) {
            Some(Values::AuthzSpaceValues(v)) => Ok(Some((*v).clone())),
            other => Err(invalid(other)),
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
            other => Err(invalid(other)),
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
            other => Err(invalid(other)),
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
