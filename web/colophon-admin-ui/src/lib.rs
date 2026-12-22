//! `colophon-admin-ui` — a reusable dominator/WASM admin UI + UI kit for the
//! colophon CMS.
//!
//! A host application:
//! 1. constructs an [`App`] (the typed API client + auth/session context),
//! 2. renders its own public pages with the [`components`] UI kit, at the
//!    addresses that [`routing`] gives it, and
//! 3. delegates `#/admin/*` routes to [`admin::match_route`] + [`admin::view`].
//!
//! The `example` crate in this workspace is a minimal host that does exactly that.

pub mod admin;
pub mod app;
pub mod components;
pub mod loadable;
pub mod markdown;
pub mod reveal;
pub mod routing;

pub use app::{AdminState, App};

/// App-level keyframes + the scroll-reveal cascade. Inject once at startup with
/// `dominator::stylesheet_raw(colophon_admin_ui::APP_KEYFRAMES)`.
pub const APP_KEYFRAMES: &str = r#"
@keyframes cph-cursor-blink { 0%, 49% { opacity: 1; } 50%, 100% { opacity: 0; } }
@keyframes cph-fade-up { from { opacity: 0; transform: translateY(14px); } to { opacity: 1; transform: translateY(0); } }
@keyframes cph-glow-drift { 0%, 100% { transform: translate(0, 0) scale(1); } 50% { transform: translate(3%, -5%) scale(1.08); } }

.reveal-section > * {
    opacity: 0;
    transform: translateY(26px);
    transition: opacity 650ms cubic-bezier(0.16, 1, 0.3, 1), transform 650ms cubic-bezier(0.16, 1, 0.3, 1);
}
.reveal-section > *:nth-child(2) { transition-delay: 70ms; }
.reveal-section > *:nth-child(3) { transition-delay: 140ms; }
.reveal-section > *:nth-child(4) { transition-delay: 210ms; }
.reveal-section.reveal-in > * { opacity: 1; transform: translateY(0); }

@media (prefers-reduced-motion: reduce) {
    .reveal-section > * { opacity: 1 !important; transform: none !important; }
}
"#;
