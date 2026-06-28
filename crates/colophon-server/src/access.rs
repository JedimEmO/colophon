//! Access control — the hexagonal auth ports + the per-document ACL policy.
//!
//! colophon separates **who the caller is** ([`Principal`], produced by the
//! [`PrincipalResolver`] port) from **what they may do** (decided by the
//! [`Authorizer`] port). Both ship with working defaults a host app can override
//! (`CmsServiceImpl::with_principal_resolver` / `with_authorizer`).
//!
//! Public reads are `UNAUTHORIZED` at the transport, but an authenticated member
//! must still see their restricted content — so reads need an *optional*
//! principal. [`optional_principal_mw`] authenticates the bearer **if present**
//! (never rejecting) and stashes the resolved principal in the
//! [`struct@CURRENT_PRINCIPAL`] task-local; service read methods read it via
//! [`Principal::current`]. This is fail-closed: no/invalid token ⇒ anonymous ⇒
//! public-only.

use std::collections::HashSet;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use colophon_api::{Acl, Grant};
use ras_auth_core::{AuthProvider, AuthenticatedUser};
use sqlx::{QueryBuilder, Sqlite};

use crate::auth::bearer_token;

/// The authenticated (or anonymous) caller, in colophon's own vocabulary.
#[derive(Debug, Clone, Default)]
pub struct Principal {
    /// Stable subject id; empty for anonymous.
    pub subject: String,
    pub roles: HashSet<String>,
    pub audiences: HashSet<String>,
    /// Bypasses every ACL (the back-compat `content:write` super-user).
    pub is_admin: bool,
}

impl Principal {
    pub fn anonymous() -> Self {
        Self::default()
    }

    pub fn is_anonymous(&self) -> bool {
        self.subject.is_empty() && self.roles.is_empty() && self.audiences.is_empty()
    }

    /// The grant tokens this principal satisfies for **read** — the exact string
    /// vocabulary used in the ACL JSON and the SQL access filter. Always includes
    /// `"public"`.
    pub fn read_tokens(&self) -> Vec<String> {
        let mut tokens = vec!["public".to_string()];
        for a in &self.audiences {
            tokens.push(format!("aud:{a}"));
        }
        for r in &self.roles {
            tokens.push(format!("role:{r}"));
        }
        if !self.subject.is_empty() {
            tokens.push(format!("user:{}", self.subject));
        }
        tokens
    }

    /// The principal scoped onto the current request by [`optional_principal_mw`].
    /// Returns an anonymous principal when none was set (e.g. the middleware is
    /// absent, or on the MCP/backup paths) — fail-closed.
    pub fn current() -> Self {
        CURRENT_PRINCIPAL
            .try_with(|p| p.clone())
            .unwrap_or_default()
    }
}

tokio::task_local! {
    /// The caller resolved for the current request (see [`optional_principal_mw`]).
    pub static CURRENT_PRINCIPAL: Principal;
}

/// PORT 1 — a host maps its authenticated identity into a colophon [`Principal`].
pub trait PrincipalResolver: Send + Sync {
    fn resolve(&self, user: &AuthenticatedUser) -> Principal;
}

/// The default resolver: roles/audiences come from `metadata.roles` /
/// `metadata.audiences` arrays **and** from `role:` / `aud:`-prefixed permission
/// strings. The allowlisted `content:write` holder is mapped to `role:admin` +
/// `is_admin` so the out-of-the-box single-admin setup keeps working unchanged.
pub struct DefaultPrincipalResolver;

impl PrincipalResolver for DefaultPrincipalResolver {
    fn resolve(&self, user: &AuthenticatedUser) -> Principal {
        let mut roles = metadata_string_set(user, "roles");
        let mut audiences = metadata_string_set(user, "audiences");
        for perm in &user.permissions {
            if let Some(r) = perm.strip_prefix("role:") {
                roles.insert(r.to_string());
            } else if let Some(a) = perm.strip_prefix("aud:") {
                audiences.insert(a.to_string());
            }
        }
        let is_admin = roles.contains("admin") || user.permissions.contains("content:write");
        if is_admin {
            roles.insert("admin".to_string());
        }
        Principal {
            subject: user.user_id.clone(),
            roles,
            audiences,
            is_admin,
        }
    }
}

fn metadata_string_set(user: &AuthenticatedUser, key: &str) -> HashSet<String> {
    user.metadata
        .as_ref()
        .and_then(|m| m.get(key))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// An operation subject to authorization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Read,
    Write,
    Delete,
    Publish,
}

/// The structured read filter the list/query layer compiles to SQL.
#[derive(Debug, Clone)]
pub enum AccessPredicate {
    /// No restriction (admin / bypass).
    AllowAll,
    /// The document's `read` grants must intersect these tokens.
    Grants { tokens: Vec<String> },
}

impl AccessPredicate {
    /// Emit a boolean SQL expression against `acl_column` (a trusted constant
    /// column name; tokens are bound). Mirrors the existing `json_each` tag
    /// filter. Callers wrap this in `AND ( … )`.
    pub fn push_sql(&self, qb: &mut QueryBuilder<'_, Sqlite>, acl_column: &str) {
        match self {
            AccessPredicate::AllowAll => {
                qb.push("1=1");
            }
            AccessPredicate::Grants { tokens } if tokens.is_empty() => {
                qb.push("1=0");
            }
            AccessPredicate::Grants { tokens } => {
                qb.push("EXISTS (SELECT 1 FROM json_each(");
                qb.push(acl_column); // trusted constant, never user input
                qb.push(", '$.read') WHERE json_each.value IN (");
                let mut sep = qb.separated(", ");
                for token in tokens {
                    sep.push_bind(token.clone());
                }
                qb.push("))");
            }
        }
    }
}

/// PORT 2 — the authorization policy. colophon ships [`DefaultAuthorizer`]; a host
/// can replace it via `CmsServiceImpl::with_authorizer`.
pub trait Authorizer: Send + Sync {
    /// May `principal` perform `action` on a document with this `acl`?
    fn authorize(&self, principal: &Principal, acl: &Acl, action: Action) -> bool;
    /// The read filter for list/query reads by this principal.
    fn read_predicate(&self, principal: &Principal) -> AccessPredicate;
}

/// Default policy: admins bypass; otherwise the relevant grant list (read for
/// `Read`, write for everything else) must contain a grant the principal satisfies.
pub struct DefaultAuthorizer;

impl Authorizer for DefaultAuthorizer {
    fn authorize(&self, principal: &Principal, acl: &Acl, action: Action) -> bool {
        if principal.is_admin {
            return true;
        }
        let grants = match action {
            Action::Read => &acl.read,
            Action::Write | Action::Delete | Action::Publish => &acl.write,
        };
        grants.iter().any(|g| grant_allows(g, principal, action))
    }

    fn read_predicate(&self, principal: &Principal) -> AccessPredicate {
        if principal.is_admin {
            AccessPredicate::AllowAll
        } else {
            AccessPredicate::Grants {
                tokens: principal.read_tokens(),
            }
        }
    }
}

fn grant_allows(grant: &Grant, principal: &Principal, action: Action) -> bool {
    match grant {
        Grant::Public => action == Action::Read,
        Grant::Audience(a) => principal.audiences.contains(a),
        Grant::Role(r) => principal.roles.contains(r),
        Grant::User(u) => &principal.subject == u,
    }
}

/// State for [`optional_principal_mw`].
#[derive(Clone)]
pub struct PrincipalState {
    pub auth: Arc<dyn AuthProvider>,
    pub resolver: Arc<dyn PrincipalResolver>,
}

/// Best-effort authentication for public routes: if a bearer is present, resolve
/// the principal; otherwise anonymous. Never rejects (an invalid token on a
/// public read downgrades to anonymous). Scopes the principal as a task-local for
/// the duration of the request so service read methods can read it.
pub async fn optional_principal_mw(
    State(state): State<PrincipalState>,
    req: Request,
    next: Next,
) -> Response {
    let principal = match bearer_token(req.headers()) {
        Some(token) => match state.auth.authenticate(token).await {
            Ok(user) => state.resolver.resolve(&user),
            Err(_) => Principal::anonymous(),
        },
        None => Principal::anonymous(),
    };
    CURRENT_PRINCIPAL.scope(principal, next.run(req)).await
}
