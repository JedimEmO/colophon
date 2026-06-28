//! A GitHub `IdentityProvider` (RAS extension point). Handles GitHub's OAuth2
//! quirks that the generic RAS client doesn't: `Accept: application/json` on the
//! token exchange and a `User-Agent` on the API. Confidential client → no PKCE,
//! CSRF protected by an opaque `state` (TTL-bounded, single-use).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use ras_identity_core::{IdentityError, IdentityProvider, IdentityResult, VerifiedIdentity};
use reqwest::Client;
use serde::Deserialize;

const AUTHORIZE_URL: &str = "https://github.com/login/oauth/authorize";
const TOKEN_URL: &str = "https://github.com/login/oauth/access_token";
const USER_URL: &str = "https://api.github.com/user";
const STATE_TTL: Duration = Duration::from_secs(600);
const UA: &str = "colophon-cms";

#[derive(Clone)]
pub struct GithubIdentityProvider {
    client_id: String,
    client_secret: String,
    redirect_uri: String,
    http: Client,
    states: Arc<Mutex<HashMap<String, Instant>>>,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    error: Option<String>,
    error_description: Option<String>,
}

impl GithubIdentityProvider {
    pub fn new(client_id: String, client_secret: String, redirect_uri: String) -> Self {
        Self {
            client_id,
            client_secret,
            redirect_uri,
            http: Client::new(),
            states: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Build the authorization URL, remembering a freshly generated CSRF `state`.
    pub fn start_flow(&self) -> String {
        self.start_flow_with_state(uuid::Uuid::new_v4().to_string())
    }

    /// Like [`start_flow`](Self::start_flow) but with a caller-supplied `state`,
    /// so a flow can be correlated with external context (e.g. an MCP OAuth
    /// authorization request) when GitHub redirects back with the same `state`.
    pub fn start_flow_with_state(&self, state: String) -> String {
        {
            let mut states = self.states.lock().unwrap();
            states.retain(|_, created| created.elapsed() < STATE_TTL);
            states.insert(state.clone(), Instant::now());
        }
        reqwest::Url::parse_with_params(
            AUTHORIZE_URL,
            &[
                ("client_id", self.client_id.as_str()),
                ("redirect_uri", self.redirect_uri.as_str()),
                ("scope", "read:user"),
                ("state", state.as_str()),
                ("response_type", "code"),
                ("allow_signup", "false"),
            ],
        )
        .expect("valid authorize url")
        .to_string()
    }

    fn consume_state(&self, state: &str) -> bool {
        let mut states = self.states.lock().unwrap();
        match states.remove(state) {
            Some(created) => created.elapsed() < STATE_TTL,
            None => false,
        }
    }
}

#[async_trait]
impl IdentityProvider for GithubIdentityProvider {
    fn provider_id(&self) -> &str {
        "github"
    }

    async fn verify(&self, payload: serde_json::Value) -> IdentityResult<VerifiedIdentity> {
        let code = payload
            .get("code")
            .and_then(|v| v.as_str())
            .ok_or(IdentityError::InvalidPayload)?;
        let state = payload
            .get("state")
            .and_then(|v| v.as_str())
            .ok_or(IdentityError::InvalidPayload)?;

        if !self.consume_state(state) {
            return Err(IdentityError::ProviderError(
                "invalid or expired OAuth2 state".to_string(),
            ));
        }

        // Token exchange — GitHub returns urlencoded unless we ask for JSON.
        let token: TokenResponse = self
            .http
            .post(TOKEN_URL)
            .header(reqwest::header::ACCEPT, "application/json")
            .header(reqwest::header::USER_AGENT, UA)
            .form(&[
                ("client_id", self.client_id.as_str()),
                ("client_secret", self.client_secret.as_str()),
                ("code", code),
                ("redirect_uri", self.redirect_uri.as_str()),
            ])
            .send()
            .await
            .map_err(|e| IdentityError::ProviderError(format!("token exchange request: {e}")))?
            .json()
            .await
            .map_err(|e| IdentityError::ProviderError(format!("token response parse: {e}")))?;

        let access_token = token.access_token.ok_or_else(|| {
            IdentityError::ProviderError(format!(
                "no access_token (error: {:?} {:?})",
                token.error, token.error_description
            ))
        })?;

        // GitHub's API rejects requests without a User-Agent.
        let user: serde_json::Value = self
            .http
            .get(USER_URL)
            .bearer_auth(&access_token)
            .header(reqwest::header::USER_AGENT, UA)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| IdentityError::ProviderError(format!("userinfo request: {e}")))?
            .error_for_status()
            .map_err(|e| IdentityError::ProviderError(format!("userinfo status: {e}")))?
            .json()
            .await
            .map_err(|e| IdentityError::ProviderError(format!("userinfo parse: {e}")))?;

        let id = user
            .get("id")
            .and_then(|v| v.as_i64())
            .ok_or_else(|| IdentityError::ProviderError("userinfo missing id".to_string()))?;
        let login = user
            .get("login")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let name = user
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let email = user
            .get("email")
            .and_then(|v| v.as_str())
            .map(str::to_string);

        Ok(VerifiedIdentity {
            provider_id: "github".to_string(),
            subject: id.to_string(),
            email,
            display_name: name.or(login),
            metadata: Some(user),
        })
    }
}
