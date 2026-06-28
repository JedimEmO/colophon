//! The admin gate: grant `content:write` only to allowlisted GitHub identities.
//! Match on numeric id (immutable) primarily; login is a convenience.

use std::collections::HashSet;

use async_trait::async_trait;
use ras_identity_core::{IdentityResult, UserPermissions, VerifiedIdentity};

pub struct GitHubAllowlistPermissions {
    allowed_ids: HashSet<String>,
    allowed_logins: HashSet<String>,
}

impl GitHubAllowlistPermissions {
    pub fn new(allowed_ids: HashSet<String>, allowed_logins: HashSet<String>) -> Self {
        Self {
            allowed_ids,
            allowed_logins: allowed_logins
                .into_iter()
                .map(|l| l.to_lowercase())
                .collect(),
        }
    }

    fn is_admin(&self, identity: &VerifiedIdentity) -> bool {
        if self.allowed_ids.contains(&identity.subject) {
            return true;
        }
        let login = identity
            .metadata
            .as_ref()
            .and_then(|m| m.get("login"))
            .and_then(|v| v.as_str())
            .or(identity.display_name.as_deref())
            .map(|l| l.to_lowercase());
        login
            .map(|l| self.allowed_logins.contains(&l))
            .unwrap_or(false)
    }
}

#[async_trait]
impl UserPermissions for GitHubAllowlistPermissions {
    async fn get_permissions(&self, identity: &VerifiedIdentity) -> IdentityResult<Vec<String>> {
        let mut perms = vec!["content:read".to_string()];
        if self.is_admin(identity) {
            perms.push("content:write".to_string());
        }
        Ok(perms)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(subject: &str, login: &str) -> VerifiedIdentity {
        VerifiedIdentity {
            provider_id: "github".to_string(),
            subject: subject.to_string(),
            email: None,
            display_name: Some(login.to_string()),
            metadata: Some(serde_json::json!({ "login": login })),
        }
    }

    #[tokio::test]
    async fn admin_id_gets_content_write() {
        let p =
            GitHubAllowlistPermissions::new(HashSet::from(["12345".to_string()]), HashSet::new());
        let perms = p
            .get_permissions(&identity("12345", "someone"))
            .await
            .unwrap();
        assert!(perms.contains(&"content:write".to_string()));
    }

    #[tokio::test]
    async fn admin_login_is_case_insensitive() {
        let p = GitHubAllowlistPermissions::new(
            HashSet::new(),
            HashSet::from(["Octocat".to_string()]),
        );
        let perms = p
            .get_permissions(&identity("999", "octocat"))
            .await
            .unwrap();
        assert!(perms.contains(&"content:write".to_string()));
    }

    #[tokio::test]
    async fn non_admin_is_read_only() {
        let p = GitHubAllowlistPermissions::new(
            HashSet::from(["12345".to_string()]),
            HashSet::from(["octocat".to_string()]),
        );
        let perms = p
            .get_permissions(&identity("67890", "randomuser"))
            .await
            .unwrap();
        assert!(perms.contains(&"content:read".to_string()));
        assert!(!perms.contains(&"content:write".to_string()));
    }
}
