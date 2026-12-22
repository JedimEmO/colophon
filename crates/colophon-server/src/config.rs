//! Runtime configuration from environment variables.

use std::collections::HashSet;

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub database_url: String,
    pub bind_host: String,
    pub bind_port: u16,
    /// Optional dev bearer token granting `content:write` (local authoring).
    pub dev_api_token: Option<String>,

    // GitHub OAuth2 (optional; when absent, /auth routes are disabled).
    pub github_client_id: Option<String>,
    pub github_client_secret: Option<String>,
    pub jwt_secret: Option<String>,
    pub redirect_uri: String,
    pub admin_github_ids: HashSet<String>,
    pub admin_github_logins: HashSet<String>,
    pub jwt_ttl_hours: i64,
    pub uploads_dir: String,

    /// Built SPA directory to serve (production single-binary deploy).
    pub frontend_dist: String,
    /// Origins the SPA may embed in a frame, on top of YouTube (`FRAME_SRC`,
    /// comma-separated, e.g. `https://games.example.com`).
    pub frame_src: Vec<String>,
    /// "development" enables permissive CORS for the separate Trunk dev server.
    pub app_env: String,
    /// When true, seed demo content on startup if the tables are empty.
    pub seed_demo: bool,

    /// Mount the authenticated MCP server at `/mcp` (default true).
    pub mcp_enabled: bool,
    /// Allowed `Host` authorities for the MCP endpoint (DNS-rebinding guard).
    /// Defaults to loopback; set `MCP_ALLOWED_HOSTS` to your domain in prod.
    pub mcp_allowed_hosts: Vec<String>,

    /// Public origin of this deployment (e.g. `https://example.com`), used
    /// as the OAuth issuer + the base of every advertised OAuth/discovery URL.
    /// When unset, the OAuth endpoints derive it per-request from the
    /// `X-Forwarded-Proto`/`X-Forwarded-Host` (or `Host`) headers.
    pub public_base_url: Option<String>,
    /// Expose the MCP OAuth2 authorization server (browser login for MCP
    /// clients). Default true; only takes effect when GitHub OAuth2 is
    /// configured (it bridges to the same GitHub login).
    pub mcp_oauth_enabled: bool,
}

impl AppConfig {
    pub fn is_dev(&self) -> bool {
        self.app_env == "development"
    }
}

fn opt(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|v| !v.trim().is_empty())
}

fn or(key: &str, default: &str) -> String {
    opt(key).unwrap_or_else(|| default.to_string())
}

fn csv(key: &str) -> Vec<String> {
    opt(key)
        .map(|v| {
            v.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn csv_set(key: &str) -> HashSet<String> {
    csv(key).into_iter().collect()
}

impl AppConfig {
    pub fn from_env() -> Self {
        Self {
            database_url: or("DATABASE_URL", "sqlite://data/colophon.db"),
            bind_host: or("BIND_HOST", "127.0.0.1"),
            bind_port: opt("BIND_PORT")
                .and_then(|s| s.parse().ok())
                .unwrap_or(3000),
            dev_api_token: opt("DEV_API_TOKEN"),
            github_client_id: opt("GITHUB_CLIENT_ID"),
            github_client_secret: opt("GITHUB_CLIENT_SECRET"),
            jwt_secret: opt("JWT_SECRET"),
            // Defaults to the Trunk dev origin so the post-callback relative
            // redirect lands on the SPA (dev proxies /auth -> backend).
            redirect_uri: or("REDIRECT_URI", "http://localhost:8811/auth/callback"),
            admin_github_ids: csv_set("ADMIN_GITHUB_IDS"),
            admin_github_logins: csv_set("ADMIN_GITHUB_LOGINS"),
            jwt_ttl_hours: opt("JWT_TTL_HOURS")
                .and_then(|s| s.parse().ok())
                .unwrap_or(8),
            uploads_dir: or("UPLOADS_DIR", "./uploads"),
            frontend_dist: or("FRONTEND_DIST", "./web/dist"),
            frame_src: csv("FRAME_SRC"),
            app_env: or("APP_ENV", "production"),
            seed_demo: opt("SEED_DEMO")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false),
            mcp_enabled: opt("MCP_ENABLED")
                .map(|v| !(v == "0" || v.eq_ignore_ascii_case("false")))
                .unwrap_or(true),
            mcp_allowed_hosts: opt("MCP_ALLOWED_HOSTS")
                .map(|v| {
                    v.split(',')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                })
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| vec!["localhost".into(), "127.0.0.1".into(), "::1".into()]),
            public_base_url: opt("PUBLIC_BASE_URL").map(|v| v.trim_end_matches('/').to_string()),
            mcp_oauth_enabled: opt("MCP_OAUTH_ENABLED")
                .map(|v| !(v == "0" || v.eq_ignore_ascii_case("false")))
                .unwrap_or(true),
        }
    }
}
