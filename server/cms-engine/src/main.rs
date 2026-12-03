mod auth;
mod db;
mod media;
mod models;
mod query;
mod webhook;

use axum::{
    extract::{DefaultBodyLimit, FromRef, Path, Query, State},
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::Next,
    response::{IntoResponse, Json, Response},
    routing::{get, post, put},
    Router,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path as StdPath, PathBuf};
use std::sync::Arc;
use tokio::sync::RwLock;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::services::ServeDir;
use tracing::{info, Level};
use tracing_subscriber::FmtSubscriber;

use models::*;

// ========================
// APPLICATION STATE
// ========================

pub struct AppState {
    pub schemas_dir: PathBuf,
    pub data_dir: PathBuf,
    pub uploads_dir: PathBuf,
    pub db: Arc<db::Database>,
    pub jwt_secret: String,
    pub webhook_dispatcher: webhook::WebhookDispatcher,
    pub schemas: RwLock<HashMap<String, ContentTypeSchema>>,
    pub entries: RwLock<HashMap<String, Vec<ContentEntry>>>,
    pub single_entries: RwLock<HashMap<String, HashMap<String, Value>>>,
    pub admins: RwLock<Vec<AdminUser>>,
    pub roles: RwLock<Vec<AdminRole>>,
    pub webhooks: RwLock<Vec<Webhook>>,
    pub api_tokens: RwLock<Vec<ApiToken>>,
    pub admin_tokens: RwLock<Vec<ApiToken>>,
    pub transfer_tokens: RwLock<Vec<ApiToken>>,
    pub media_assets: RwLock<Vec<MediaAsset>>,
    pub locales: RwLock<Vec<Locale>>,
    pub active_editors: RwLock<HashMap<String, Vec<ActiveEditor>>>,
    /// Failed login attempts keyed by lowercased email: (count, first_attempt_unix).
    pub login_failures: RwLock<HashMap<String, (u32, i64)>>,
}

impl AppState {
    pub async fn new(schemas_dir: PathBuf, data_dir: PathBuf, db: Arc<db::Database>) -> Self {
        let uploads_dir = data_dir.join("uploads");
        let _ = fs::create_dir_all(&uploads_dir);

        // Never fall back to a hardcoded signing key. If JWT_SECRET is absent we
        // generate an ephemeral, high-entropy secret: existing sessions are
        // invalidated on restart, which is the safe failure mode.
        let jwt_secret = match std::env::var("JWT_SECRET") {
            Ok(secret) if secret.len() >= 32 => secret,
            _ => {
                let ephemeral = auth::random_secret();
                tracing::warn!(
                    "JWT_SECRET is missing or shorter than 32 chars; using an ephemeral secret. \
                     Set JWT_SECRET to keep admin sessions across restarts."
                );
                ephemeral
            }
        };
        let webhook_dispatcher = webhook::WebhookDispatcher::new();

        // 1. Load admins from DB, fallback to admins.json or seed
        let mut admins = db.load_admins().await.unwrap_or_default();
        if admins.is_empty() {
            let admins_file = data_dir.join("admins.json");
            if admins_file.exists() {
                if let Ok(c) = fs::read_to_string(&admins_file) {
                    if let Ok(file_admins) = serde_json::from_str::<Vec<AdminUser>>(&c) {
                        for a in file_admins {
                            let _ = db.upsert_admin(&a).await;
                            admins.push(a);
                        }
                    }
                }
            }
        }

        let no_seed = std::env::var("CMS_NO_SEED")
            .map(|v| v == "1" || v == "true")
            .unwrap_or(false);
        if admins.is_empty() && !no_seed {
            // Seeding is opt-in and requires an explicit password. There is no
            // built-in default credential. Legacy admins with an empty hash are
            // left unusable rather than silently reset to a known password.
            match std::env::var("CMS_SEED_ADMIN_PASSWORD") {
                Ok(pass) if pass.len() >= 12 => {
                    let email = std::env::var("CMS_SEED_ADMIN_EMAIL")
                        .unwrap_or_else(|_| "matin@pixelstack.io".to_string());
                    let default_admin = AdminUser {
                        id: 1,
                        document_id: uuid::Uuid::new_v4().to_string(),
                        firstname: "Admin".to_string(),
                        lastname: "".to_string(),
                        username: email.clone(),
                        email,
                        is_active: true,
                        blocked: false,
                        prefered_language: Some("en".to_string()),
                        roles: vec![AdminRole {
                            id: 1,
                            name: "Super Admin".to_string(),
                            code: "strapi-super-admin".to_string(),
                            description: "Super Admin".to_string(),
                            users_count: 1,
                        }],
                        password_hash: auth::hash_password(&pass).unwrap_or_default(),
                    };
                    let _ = db.upsert_admin(&default_admin).await;
                    admins.push(default_admin);
                }
                _ => {
                    tracing::warn!(
                        "No admin account exists and CMS_SEED_ADMIN_PASSWORD is not set. \
                         Provide CMS_SEED_ADMIN_PASSWORD or POST /admin/register-admin with \
                         CMS_REGISTRATION_TOKEN to bootstrap the first super admin."
                    );
                }
            }
        }

        // 2. Load schemas from DB, fallback to schemas_dir
        let mut schemas = db.load_content_types().await.unwrap_or_default();
        if schemas.is_empty() && schemas_dir.exists() {
            if let Ok(dir_entries) = fs::read_dir(&schemas_dir) {
                for entry in dir_entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|e| e.to_str()) == Some("json") {
                        if let Ok(content) = fs::read_to_string(&path) {
                            if let Ok(schema) = serde_json::from_str::<ContentTypeSchema>(&content) {
                                let _ = db.upsert_content_type(&schema).await;
                                schemas.insert(schema.uid.clone(), schema);
                            }
                        }
                    }
                }
            }
        }

        // 3. Load entries from DB, fallback to entries_dir
        let mut initial_entries = db.load_all_entries().await.unwrap_or_default();
        if initial_entries.is_empty() {
            let entries_dir = data_dir.join("entries");
            if let Ok(dir_entries) = fs::read_dir(&entries_dir) {
                for entry in dir_entries.flatten() {
                    let path = entry.path();
                    if path.extension().and_then(|e| e.to_str()) == Some("json") {
                        if let Ok(content) = fs::read_to_string(&path) {
                            if let Ok(pe) = serde_json::from_str::<PersistedEntries>(&content) {
                                for e in &pe.entries {
                                    let _ = db.upsert_entry(&pe.uid, e).await;
                                }
                                initial_entries.insert(pe.uid, pe.entries);
                            }
                        }
                    }
                }
            }
        }

        // 4. Load tokens
        let (mut api_tokens, mut admin_tokens, mut transfer_tokens) =
            db.load_tokens().await.unwrap_or_default();
        if api_tokens.is_empty() && admin_tokens.is_empty() && transfer_tokens.is_empty() {
            let tokens_file = data_dir.join("tokens.json");
            if tokens_file.exists() {
                if let Ok(c) = fs::read_to_string(&tokens_file) {
                    if let Ok(pt) = serde_json::from_str::<PersistedTokens>(&c) {
                        for t in &pt.api_tokens {
                            let _ = db.upsert_token(t, "api").await;
                        }
                        for t in &pt.admin_tokens {
                            let _ = db.upsert_token(t, "admin").await;
                        }
                        for t in &pt.transfer_tokens {
                            let _ = db.upsert_token(t, "transfer").await;
                        }
                        api_tokens = pt.api_tokens;
                        admin_tokens = pt.admin_tokens;
                        transfer_tokens = pt.transfer_tokens;
                    }
                }
            }
        }

        // 5. Load webhooks
        let mut webhooks = db.load_webhooks().await.unwrap_or_default();
        if webhooks.is_empty() {
            let webhooks_file = data_dir.join("webhooks.json");
            if webhooks_file.exists() {
                if let Ok(c) = fs::read_to_string(&webhooks_file) {
                    if let Ok(file_webhooks) = serde_json::from_str::<Vec<Webhook>>(&c) {
                        for w in &file_webhooks {
                            let _ = db.upsert_webhook(w).await;
                        }
                        webhooks = file_webhooks;
                    }
                }
            }
        }

        // 6. Load media
        let media_assets = db.load_media().await.unwrap_or_default();

        // 7. Roles
        let roles = vec![
            AdminRole {
                id: 1,
                name: "Super Admin".to_string(),
                code: "strapi-super-admin".to_string(),
                description: "Super Administrators can access and manage all features and settings.".to_string(),
                users_count: admins.len() as u64,
            },
            AdminRole {
                id: 2,
                name: "Editor".to_string(),
                code: "strapi-editor".to_string(),
                description: "Editors can create, edit and publish content.".to_string(),
                users_count: 0,
            },
            AdminRole {
                id: 3,
                name: "Author".to_string(),
                code: "strapi-author".to_string(),
                description: "Authors can create and edit their own content.".to_string(),
                users_count: 0,
            },
        ];

        // 8. Single entries
        let singles_file = data_dir.join("singles.json");
        let single_entries = if singles_file.exists() {
            fs::read_to_string(&singles_file)
                .ok()
                .and_then(|c| serde_json::from_str::<HashMap<String, HashMap<String, Value>>>(&c).ok())
                .unwrap_or_default()
        } else {
            HashMap::new()
        };

        // 9. Load locales
        let mut locales = db.load_locales().await.unwrap_or_default();
        if locales.is_empty() {
            let locales_file = data_dir.join("locales.json");
            if locales_file.exists() {
                if let Ok(c) = fs::read_to_string(&locales_file) {
                    if let Ok(file_locales) = serde_json::from_str::<Vec<Locale>>(&c) {
                        for l in &file_locales {
                            let _ = db.insert_locale(l).await;
                        }
                        locales = file_locales;
                    }
                }
            }
        }
        if locales.is_empty() {
            let now = chrono::Utc::now().to_rfc3339();
            let default_locale = Locale {
                id: 1,
                name: "English (en)".to_string(),
                code: "en".to_string(),
                is_default: true,
                created_at: now.clone(),
                updated_at: now,
            };
            let _ = db.insert_locale(&default_locale).await;
            locales.push(default_locale);
        }

        Self {
            schemas_dir,
            data_dir,
            uploads_dir,
            db,
            jwt_secret,
            webhook_dispatcher,
            schemas: RwLock::new(schemas),
            entries: RwLock::new(initial_entries),
            single_entries: RwLock::new(single_entries),
            admins: RwLock::new(admins),
            roles: RwLock::new(roles),
            webhooks: RwLock::new(webhooks),
            api_tokens: RwLock::new(api_tokens),
            admin_tokens: RwLock::new(admin_tokens),
            transfer_tokens: RwLock::new(transfer_tokens),
            media_assets: RwLock::new(media_assets),
            locales: RwLock::new(locales),
            active_editors: RwLock::new(HashMap::new()),
            login_failures: RwLock::new(HashMap::new()),
        }
    }

    pub async fn default_locale_code(&self) -> String {
        let locales = self.locales.read().await;
        locales.iter()
            .find(|l| l.is_default)
            .map(|l| l.code.clone())
            .unwrap_or_else(|| "en".to_string())
    }

    pub async fn save_locales(&self) -> anyhow::Result<()> {
        let locales = self.locales.read().await;
        let pt = serde_json::to_string_pretty(&*locales)?;
        let locales_file = self.data_dir.join("locales.json");
        fs::write(locales_file, pt)?;
        Ok(())
    }

    pub async fn persist_schema(&self, schema: &ContentTypeSchema) -> anyhow::Result<()> {
        let file_name = safe_schema_filename(&schema.info.singular_name)?;
        let _ = self.db.upsert_content_type(schema).await;
        let path = self.schemas_dir.join(file_name);
        let formatted = serde_json::to_string_pretty(schema)?;
        fs::write(&path, formatted)?;
        info!("Persisted schema to DB and file: {:?}", path);
        Ok(())
    }

    pub async fn save_tokens(&self) -> anyhow::Result<()> {
        let api = self.api_tokens.read().await;
        let admin = self.admin_tokens.read().await;
        let transfer = self.transfer_tokens.read().await;
        for t in api.iter() {
            let _ = self.db.upsert_token(t, "api").await;
        }
        for t in admin.iter() {
            let _ = self.db.upsert_token(t, "admin").await;
        }
        for t in transfer.iter() {
            let _ = self.db.upsert_token(t, "transfer").await;
        }
        let pt = PersistedTokens {
            api_tokens: api.clone(),
            admin_tokens: admin.clone(),
            transfer_tokens: transfer.clone(),
        };
        let json = serde_json::to_string_pretty(&pt)?;
        let tokens_file = self.data_dir.join("tokens.json");
        fs::write(tokens_file, json)?;
        Ok(())
    }

    pub async fn save_entries(&self, uid: &str) -> anyhow::Result<()> {
        let entries_map = self.entries.read().await;
        let entries = entries_map.get(uid).cloned().unwrap_or_default();
        for e in &entries {
            let _ = self.db.upsert_entry(uid, e).await;
        }
        let entries_dir = self.data_dir.join("entries");
        let _ = fs::create_dir_all(&entries_dir);
        let file_path = entries_dir.join(models::entry_filename(uid));
        let pe = PersistedEntries {
            uid: uid.to_string(),
            entries,
        };
        let json = serde_json::to_string_pretty(&pe)?;
        fs::write(file_path, json)?;
        Ok(())
    }

    pub async fn save_singles(&self) -> anyhow::Result<()> {
        let singles = self.single_entries.read().await;
        let file_path = self.data_dir.join("singles.json");
        let json = serde_json::to_string_pretty(&*singles)?;
        fs::write(file_path, json)?;
        Ok(())
    }

    pub async fn save_admins(&self) -> anyhow::Result<()> {
        let admins = self.admins.read().await;
        for a in admins.iter() {
            let _ = self.db.upsert_admin(a).await;
        }
        let file_path = self.data_dir.join("admins.json");
        let json = serde_json::to_string_pretty(&*admins)?;
        fs::write(file_path, json)?;
        Ok(())
    }

    pub async fn save_webhooks(&self) -> anyhow::Result<()> {
        let webhooks = self.webhooks.read().await;
        for w in webhooks.iter() {
            let _ = self.db.upsert_webhook(w).await;
        }
        let file_path = self.data_dir.join("webhooks.json");
        let json = serde_json::to_string_pretty(&*webhooks)?;
        fs::write(file_path, json)?;
        Ok(())
    }
}

// ========================
// AUTHENTICATION EXTRACTOR
// ========================

pub struct AuthAdmin(pub AdminUser);

fn is_super_admin(user: &AdminUser) -> bool {
    user.roles.iter().any(|r| r.code == "strapi-super-admin")
}

/// Length-checked constant-time string comparison for one-time registration
/// tokens. Length leakage is acceptable; content leakage is not.
fn ct_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.bytes().zip(b.bytes()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn unauthorized(message: &str) -> (StatusCode, Json<Value>) {
    (
        StatusCode::UNAUTHORIZED,
        Json(json!({
            "data": null,
            "error": {
                "status": 401,
                "name": "UnauthorizedError",
                "message": message
            }
        })),
    )
}

async fn authenticate_admin(headers: &HeaderMap, state: &AppState) -> Option<AdminUser> {
    let mut candidates: Vec<&str> = Vec::new();
    if let Some(auth_val) = headers.get(header::AUTHORIZATION).and_then(|h| h.to_str().ok()) {
        if let Some(token) = auth_val.strip_prefix("Bearer ") {
            candidates.push(token.trim());
        }
    }
    if let Some(cookie_hdr) = headers.get(header::COOKIE).and_then(|h| h.to_str().ok()) {
        for cookie in cookie_hdr.split(';') {
            let mut cparts = cookie.trim().splitn(2, '=');
            if let (Some(k), Some(v)) = (cparts.next(), cparts.next()) {
                if k == "jwtToken" {
                    candidates.push(v);
                }
            }
        }
    }

    for token in candidates {
        if let Ok(claims) = auth::verify_jwt(token, &state.jwt_secret) {
            let admins = state.admins.read().await;
            if let Some(user) = admins
                .iter()
                .find(|u| (u.id == claims.user_id || u.document_id == claims.sub) && !u.blocked && u.is_active)
            {
                return Some(user.clone());
            }
        }
    }
    None
}

#[axum::async_trait]
impl<S> axum::extract::FromRequestParts<S> for AuthAdmin
where
    Arc<AppState>: axum::extract::FromRef<S>,
    S: Send + Sync,
{
    type Rejection = (StatusCode, Json<Value>);

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &S,
    ) -> Result<Self, Self::Rejection> {
        let app_state = Arc::<AppState>::from_ref(state);
        match authenticate_admin(&parts.headers, &app_state).await {
            Some(user) => Ok(AuthAdmin(user)),
            None => Err(unauthorized("Missing or invalid credentials")),
        }
    }
}

/// Routes that only a super admin may use. Self-service `/admin/users/me*`
/// endpoints are explicitly kept available to every authenticated admin.
fn super_admin_only(method: &Method, path: &str) -> bool {
    if path == "/admin/users/me" || path.starts_with("/admin/users/me/") {
        return false;
    }
    if path.starts_with("/admin/users")
        || path.starts_with("/admin/roles")
        || path.starts_with("/admin/webhooks")
        || path.starts_with("/admin/api-tokens")
        || path.starts_with("/admin/admin-tokens")
        || path.starts_with("/admin/transfer")
        || path == "/admin/debug-dump"
        || path == "/admin/audit-logs"
    {
        return true;
    }
    if path.starts_with("/content-type-builder") && method != Method::GET {
        return true;
    }
    false
}

async fn require_admin(
    State(state): State<Arc<AppState>>,
    mut req: axum::extract::Request,
    next: Next,
) -> Response {
    match authenticate_admin(req.headers(), &state).await {
        Some(user) => {
            if super_admin_only(req.method(), req.uri().path()) && !is_super_admin(&user) {
                return (
                    StatusCode::FORBIDDEN,
                    Json(json!({
                        "data": null,
                        "error": {
                            "status": 403,
                            "name": "ForbiddenError",
                            "message": "Super admin role required"
                        }
                    })),
                )
                    .into_response();
            }
            req.extensions_mut().insert(user);
            next.run(req).await
        }
        None => unauthorized("Missing or invalid credentials").into_response(),
    }
}

/// Schema file names are derived from the singular name, so they must be a
/// safe single path component. This closes the `../../x` write/delete path.
fn safe_schema_filename(singular_name: &str) -> anyhow::Result<String> {
    let valid = !singular_name.is_empty()
        && singular_name.len() <= 64
        && singular_name
            .chars()
            .next()
            .map(|c| c.is_ascii_lowercase())
            .unwrap_or(false)
        && singular_name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !valid {
        anyhow::bail!("Invalid schema name: use lowercase letters, digits and '-' only");
    }
    Ok(format!("{}.json", singular_name))
}

fn registration_token_valid(provided: Option<&str>) -> bool {
    match (std::env::var("CMS_REGISTRATION_TOKEN"), provided) {
        (Ok(expected), Some(provided)) if expected.len() >= 16 => ct_eq(&expected, provided),
        _ => false,
    }
}

fn cookie_secure() -> bool {
    std::env::var("CMS_COOKIE_SECURE")
        .map(|v| v != "false" && v != "0")
        .unwrap_or(true)
}

fn session_cookie(token: &str, max_age_secs: u64) -> String {
    let secure = if cookie_secure() { "; Secure" } else { "" };
    format!(
        "jwtToken={}; Path=/; Max-Age={}; HttpOnly; SameSite=Strict{}",
        token, max_age_secs, secure
    )
}

fn clear_session_cookie() -> String {
    let secure = if cookie_secure() { "; Secure" } else { "" };
    format!(
        "jwtToken=; Path=/; Max-Age=0; HttpOnly; SameSite=Strict{}",
        secure
    )
}

const ADMIN_JWT_TTL_SECS: u64 = 12 * 60 * 60;
const MAX_LOGIN_FAILURES: u32 = 5;
const LOGIN_WINDOW_SECS: i64 = 15 * 60;

async fn login_blocked(state: &AppState, key: &str) -> bool {
    let now = chrono::Utc::now().timestamp();
    let failures = state.login_failures.read().await;
    matches!(
        failures.get(key),
        Some((count, first)) if *count >= MAX_LOGIN_FAILURES && now - *first < LOGIN_WINDOW_SECS
    )
}

async fn record_login_failure(state: &AppState, key: &str) {
    let now = chrono::Utc::now().timestamp();
    let mut failures = state.login_failures.write().await;
    let entry = failures.entry(key.to_string()).or_insert((0, now));
    if now - entry.1 >= LOGIN_WINDOW_SECS {
        *entry = (0, now);
    }
    entry.0 += 1;
}

// ========================
// MAIN ENTRY POINT
// ========================

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let subscriber = FmtSubscriber::builder()
        .with_max_level(Level::INFO)
        .finish();
    tracing::subscriber::set_global_default(subscriber).ok();

    let schemas_dir = if let Ok(custom) = std::env::var("CMS_SCHEMAS_DIR") {
        PathBuf::from(custom)
    } else if StdPath::new("platform/apps/cms/server/schemas").exists() {
        StdPath::new("platform/apps/cms/server/schemas").canonicalize()?
    } else if StdPath::new("../schemas").exists() {
        StdPath::new("../schemas").canonicalize()?
    } else if StdPath::new("schemas").exists() {
        StdPath::new("schemas").canonicalize()?
    } else {
        PathBuf::from("schemas")
    };
    fs::create_dir_all(&schemas_dir)?;

    let data_dir = if let Ok(custom) = std::env::var("CMS_DATA_DIR") {
        PathBuf::from(custom)
    } else if StdPath::new("platform/apps/cms/server/data").exists() {
        StdPath::new("platform/apps/cms/server/data").canonicalize()?
    } else if StdPath::new("server/data").exists() {
        StdPath::new("server/data").canonicalize()?
    } else if StdPath::new("../data").exists() {
        StdPath::new("../data").canonicalize()?
    } else if StdPath::new("data").exists() {
        StdPath::new("data").canonicalize()?
    } else {
        let p = PathBuf::from("platform/apps/cms/server/data");
        let _ = fs::create_dir_all(&p);
        p
    };
    fs::create_dir_all(&data_dir)?;

    info!("Matin CMS Unified Runtime Engine starting...");
    info!("Schemas storage directory: {:?}", schemas_dir);
    info!("Data persistence directory: {:?}", data_dir);

    // Initialize Database
    let database = Arc::new(db::Database::init(&data_dir).await?);
    let state = Arc::new(AppState::new(schemas_dir, data_dir.clone(), database).await);

    let cors = match std::env::var("CMS_CORS_ORIGINS") {
        Ok(raw) if !raw.trim().is_empty() => {
            let origins: Vec<HeaderValue> = raw
                .split(',')
                .filter_map(|origin| origin.trim().parse::<HeaderValue>().ok())
                .collect();
            CorsLayer::new()
                .allow_origin(AllowOrigin::list(origins))
                .allow_credentials(true)
                .allow_methods(vec![Method::GET, Method::POST, Method::PUT, Method::DELETE])
                .allow_headers(vec![header::CONTENT_TYPE, header::AUTHORIZATION])
        }
        // No CORS layer origins means cross-origin browser access is denied;
        // same-origin (the proxied admin SPA) continues to work.
        _ => CorsLayer::new()
            .allow_methods(vec![Method::GET, Method::POST, Method::PUT, Method::DELETE])
            .allow_headers(vec![header::CONTENT_TYPE, header::AUTHORIZATION]),
    };

    let uploads_dir = state.uploads_dir.clone();

    // Reachable before authentication: login/bootstrap endpoints and public
    // storefront reads. Every mutating handler in this group extracts
    // `AuthAdmin` itself, so nothing here is anonymously writable.
    let public_routes: Router<Arc<AppState>> = Router::new()
        // --- Admin bootstrap / authentication ---
        .route("/admin/init", get(admin_init))
        .route("/admin/project-type", get(admin_project_type))
        .route("/admin/project-settings", get(admin_project_settings).post(admin_update_project_settings))
        .route("/admin/information", get(admin_information))
        .route("/admin/telemetry-properties", get(admin_telemetry))
        .route("/admin/plugins", get(admin_plugins))
        .route("/admin/plugins/", get(admin_plugins))
        .route("/admin/license-limit-information", get(admin_license_limit_information))
        .route("/admin/license-trial-time-left", get(admin_license_trial_time_left))
        .route("/admin/guided-tour-meta", get(admin_guided_tour_meta))
        .route("/admin/registration-info", get(admin_registration_info))
        .route("/admin/register-admin", post(admin_register_admin))
        .route("/admin/register", post(admin_register_user))
        .route("/admin/login", post(admin_login))
        .route("/admin/logout", post(admin_logout))
        .route("/admin/forgot-password", post(admin_forgot_password))
        .route("/admin/reset-password", post(admin_reset_password))
        .route("/admin/providers", get(admin_providers))
        .route("/admin/providers/", get(admin_providers))
        .route("/admin/providers/isSSOLocked", get(admin_providers_is_sso_locked))
        .route("/admin/providers/options", get(admin_providers_options).put(admin_providers_options_update))
        .route("/admin/health", get(admin_health))
        .route("/_health", get(admin_health))
        // --- i18n: reads are public, writes require an admin extractor ---
        .route("/i18n/locales", get(i18n_get_locales).post(i18n_create_locale))
        .route("/i18n/locales/", get(i18n_get_locales).post(i18n_create_locale))
        .route("/i18n/locales/:id", put(i18n_update_locale).delete(i18n_delete_locale))
        .route("/api/i18n/locales", get(i18n_get_locales).post(i18n_create_locale))
        .route("/api/i18n/locales/", get(i18n_get_locales).post(i18n_create_locale))
        .route("/api/i18n/locales/:id", put(i18n_update_locale).delete(i18n_delete_locale))
        .route("/i18n/iso-locales", get(i18n_get_iso_locales))
        .route("/api/i18n/iso-locales", get(i18n_get_iso_locales))
        // --- Storefront public reads (write verbs extract AuthAdmin) ---
        .route("/api/:plural/geojson", get(public_get_collection_geojson))
        .route("/api/:plural", get(public_get_collection).post(public_create_entry))
        .route("/api/:plural/:id", get(public_get_entry).put(public_update_entry).delete(public_delete_entry))
        // --- Static media + path-safe on-the-fly resizer ---
        .route("/uploads/resize/:filename", get(upload_resize_file))
        .route("/api/media/resize/:filename", get(upload_resize_file))
        .nest_service("/uploads", ServeDir::new(uploads_dir));

    // Everything else requires a valid admin session. The middleware also
    // enforces super-admin-only paths (users, roles, tokens, webhooks, CTB
    // writes, audit/debug).
    let admin_routes: Router<Arc<AppState>> = Router::new()
        .route("/admin/renew-token", post(admin_renew_token))
        .route("/admin/debug-dump", get(admin_debug_dump))
        .route("/admin/audit-logs", get(admin_audit_logs))
        .route("/admin/permissions/check", post(admin_permissions_check))
        .route("/admin/permissions", get(admin_get_all_permissions))
        .route("/admin/permissions/", get(admin_get_all_permissions))
        .route("/admin/users", get(admin_list_users).post(admin_create_user))
        .route("/admin/users/", get(admin_list_users).post(admin_create_user))
        .route("/admin/users/:id", get(admin_get_user).put(admin_update_user).delete(admin_delete_user))
        .route("/admin/users/batch-delete", post(admin_batch_delete_users))
        .route("/admin/users/me", get(admin_users_me).put(admin_users_me_update))
        .route("/admin/users/me/permissions", get(admin_users_me_permissions))
        .route("/admin/users/me/sessions", get(admin_sessions_list).delete(admin_sessions_revoke_all))
        .route("/admin/roles", get(admin_list_roles).post(admin_create_role))
        .route("/admin/roles/", get(admin_list_roles).post(admin_create_role))
        .route("/admin/roles/:id", get(admin_get_role).put(admin_update_role).delete(admin_delete_role))
        .route("/admin/roles/:id/permissions", get(admin_get_role_permissions).put(admin_update_role_permissions))
        .route("/admin/webhooks", get(admin_list_webhooks).post(admin_create_webhook))
        .route("/admin/webhooks/", get(admin_list_webhooks).post(admin_create_webhook))
        .route("/admin/webhooks/:id", get(admin_get_webhook).put(admin_update_webhook).delete(admin_delete_webhook))
        .route("/admin/webhooks/batch-delete", post(admin_batch_delete_webhooks))
        .route("/admin/webhooks/:id/trigger", post(admin_trigger_webhook))
        .route("/admin/api-tokens", get(admin_list_api_tokens).post(admin_create_api_token))
        .route("/admin/api-tokens/", get(admin_list_api_tokens).post(admin_create_api_token))
        .route("/admin/api-tokens/:id", get(admin_get_api_token).put(admin_update_api_token).delete(admin_delete_api_token))
        .route("/admin/api-tokens/:id/regenerate", post(admin_regenerate_api_token))
        .route("/admin/admin-tokens", get(admin_list_admin_tokens).post(admin_create_admin_token))
        .route("/admin/admin-tokens/", get(admin_list_admin_tokens).post(admin_create_admin_token))
        .route("/admin/admin-tokens/:id", get(admin_get_admin_token).put(admin_update_admin_token).delete(admin_delete_admin_token))
        .route("/admin/admin-tokens/:id/regenerate", post(admin_regenerate_admin_token))
        .route("/admin/transfer/tokens", get(admin_list_transfer_tokens).post(admin_create_transfer_token))
        .route("/admin/transfer/tokens/", get(admin_list_transfer_tokens).post(admin_create_transfer_token))
        .route("/admin/transfer/tokens/:id", get(admin_get_transfer_token).put(admin_update_transfer_token).delete(admin_delete_transfer_token))
        .route("/admin/transfer/tokens/:id/regenerate", post(admin_regenerate_transfer_token))
        .route("/admin/transfer-tokens", get(admin_list_transfer_tokens).post(admin_create_transfer_token))
        .route("/admin/transfer-tokens/", get(admin_list_transfer_tokens).post(admin_create_transfer_token))
        .route("/admin/transfer-tokens/:id", get(admin_get_transfer_token).put(admin_update_transfer_token).delete(admin_delete_transfer_token))
        .route("/admin/transfer-tokens/:id/regenerate", post(admin_regenerate_transfer_token))
        .route("/admin/homepage/key-statistics", get(admin_homepage_key_statistics))
        .route("/admin/homepage/recent-documents", get(admin_homepage_recent_documents))
        .route("/admin/homepage/count-documents", get(admin_homepage_count_documents))
        .route("/admin/homepage/layout", get(admin_homepage_get_layout).put(admin_homepage_update_layout))
        .route("/content-manager/homepage/count-documents", get(content_manager_count_documents))
        .route("/content-manager/homepage/recent-documents", get(admin_homepage_recent_documents))
        .route("/content-manager/homepage/recent-documents/", get(admin_homepage_recent_documents))
        .route("/upload/settings", get(upload_get_settings).put(upload_update_settings))
        .route("/upload/configuration", get(upload_get_configuration))
        .route("/upload/folders", get(upload_get_folders))
        .route("/upload/folders/", get(upload_get_folders))
        .route("/upload/files", get(upload_list_files))
        .route("/upload/files/", get(upload_list_files))
        .route("/upload/files/:id", get(upload_get_file).delete(upload_delete_file))
        .route("/upload", post(upload_file))
        .route("/content-type-builder/schema", get(get_all_schemas))
        .route("/content-type-builder/reserved-names", get(get_reserved_names))
        .route("/content-type-builder/content-types", post(create_or_update_content_type))
        .route("/content-type-builder/content-types/:uid", get(get_content_type_by_uid).put(update_content_type_by_uid).delete(delete_content_type))
        .route("/content-type-builder/components", get(ctb_get_components))
        .route("/content-type-builder/components/:uid", get(ctb_get_component_by_uid))
        .route("/content-type-builder/update-schema", post(update_schema_batch))
        .route("/content-type-builder/update-schema-status", get(get_update_schema_status))
        .route("/content-manager/init", get(content_manager_init))
        .route("/content-manager/uid/generate", post(content_manager_uid_generate))
        .route("/content-manager/uid/check-availability", post(content_manager_uid_check_availability))
        .route("/content-manager/components", get(content_manager_get_components))
        .route("/content-manager/components/", get(content_manager_get_components))
        .route("/content-manager/components/:uid/configuration", get(content_manager_get_component_configuration).put(content_manager_update_component_configuration))
        .route("/content-manager/content-types", get(get_all_content_types))
        .route("/content-manager/content-types/", get(get_all_content_types))
        .route("/content-manager/content-types-settings", get(get_all_content_types_settings))
        .route("/content-manager/content-types-settings/", get(get_all_content_types_settings))
        .route("/content-manager/content-types/:uid/configuration", get(get_content_type_configuration).put(update_content_type_configuration))
        .route("/content-manager/collection-types/:uid", get(get_entries).post(create_entry))
        .route("/content-manager/collection-types/:uid/:id", get(get_entry).put(update_entry).delete(delete_entry))
        .route("/content-manager/collection-types/:uid/:id/presence", get(get_active_editors).post(register_active_editor).delete(remove_active_editor))
        .route("/content-manager/collection-types/:uid/:id/actions/countDraftRelations", get(content_manager_count_draft_relations))
        .route("/content-manager/collection-types/:uid/actions/countDraftRelations", get(content_manager_count_draft_relations))
        .route("/content-manager/single-types/:model/actions/countDraftRelations", get(content_manager_count_draft_relations))
        .route("/content-manager/collection-types/:uid/:id/actions/publish", post(publish_entry))
        .route("/content-manager/collection-types/:uid/:id/actions/unpublish", post(unpublish_entry))
        .route("/content-manager/collection-types/:uid/actions/bulkDelete", post(bulk_delete_entries))
        .route("/content-manager/collection-types/:uid/actions/bulkPublish", post(bulk_publish_entries))
        .route("/content-manager/collection-types/:uid/actions/bulkUnpublish", post(bulk_unpublish_entries))
        .route("/content-manager/single-types/:model", get(get_single_type).put(update_single_type))
        .route("/content-manager/preview/url/:content_type", get(content_manager_preview_url))
        .route("/content-manager/preview/script", get(get_preview_script))
        .route("/content-manager/collection-types/:uid/:id/revisions", get(get_entry_revisions))
        .route("/content-manager/collection-types/:uid/:id/actions/restore/:rev_id", post(restore_entry_revision))
        .route("/content-manager/documents/:uid/:id/revisions", get(get_entry_revisions))
        .route("/content-manager/documents/:uid/:id/actions/restore/:rev_id", post(restore_entry_revision))
        .route("/content-manager/collection-types/:uid/geojson", get(content_manager_get_collection_geojson))
        .layer(axum::middleware::from_fn_with_state(state.clone(), require_admin));

    let app = Router::new()
        .merge(public_routes)
        .merge(admin_routes)
        .layer(cors)
        .layer(DefaultBodyLimit::max(25 * 1024 * 1024))
        .with_state(state);

    let port = 8088;
    let addr = format!("0.0.0.0:{}", port);
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    info!("🚀 Matin CMS Engine listening on http://{}", addr);
    info!("👉 Ready for instant hot-reload schema updates with 0-build & 0-restart!");

    axum::serve(listener, app).await?;
    Ok(())
}

// ========================
// ADMIN PROTOCOL HANDLERS
// ========================

async fn admin_init(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let admins = state.admins.read().await;
    let has_admin = !admins.is_empty();

    Json(json!({
        "data": {
            "uuid": false,
            "hasAdmin": has_admin,
            "menuLogo": "/logo-menu.png",
            "authLogo": "/logo.png"
        }
    }))
}

async fn admin_project_type() -> impl IntoResponse {
    Json(json!({
        "data": {
            "isEE": false,
            "isTrial": false,
            "features": [],
            "flags": {},
            "ai": { "enabled": false }
        }
    }))
}

async fn admin_project_settings() -> impl IntoResponse {
    Json(json!({
        "menuLogo": { "url": "/logo-menu.png" },
        "authLogo": { "url": "/logo.png" }
    }))
}

async fn admin_update_project_settings(_auth: AuthAdmin) -> impl IntoResponse {
    Json(json!({
        "menuLogo": { "url": "/logo-menu.png" },
        "authLogo": { "url": "/logo.png" }
    }))
}

async fn admin_information() -> impl IntoResponse {
    Json(json!({
        "data": {
            "currentEnvironment": "development",
            "autoReload": true,
            "strapiVersion": "1.0.0 (AR-CMS Engine)",
            "dependencies": {
                "ar-cms-engine": "1.0.0",
                "ar-cms-runtime": "axum-sqlx",
                "database": "sqlite-turso-postgres"
            },
            "projectId": "ar-cms-001",
            "nodeVersion": "Rust Axum + SQLx",
            "communityEdition": true,
            "useYarn": false
        }
    }))
}

async fn admin_telemetry() -> impl IntoResponse {
    Json(json!({
        "data": {
            "useTypescriptOnServer": true,
            "useTypescriptOnAdmin": true
        }
    }))
}

async fn admin_plugins() -> impl IntoResponse {
    Json(json!({
        "plugins": [
            {
                "name": "content-manager",
                "displayName": "Content Manager",
                "description": "Strapi Content Manager",
                "packageName": "@strapi/content-manager"
            },
            {
                "name": "content-type-builder",
                "displayName": "Content-Type Builder",
                "description": "Strapi Content Type Builder",
                "packageName": "@strapi/content-type-builder"
            },
            {
                "name": "upload",
                "displayName": "Media Library",
                "description": "Media Library upload plugin",
                "packageName": "@strapi/upload"
            },
            {
                "name": "i18n",
                "displayName": "Internationalization",
                "description": "Multi-language i18n support",
                "packageName": "@strapi/i18n"
            }
        ]
    }))
}

async fn admin_license_limit_information() -> impl IntoResponse {
    Json(json!({
        "data": {
            "enforcementUserCount": false,
            "currentUsersCount": 1,
            "permittedSeats": 999999,
            "isTrial": false,
            "licenseLimitStatus": "ok"
        }
    }))
}

async fn admin_license_trial_time_left() -> impl IntoResponse {
    Json(json!({
        "data": {
            "trialTimeLeft": 0
        }
    }))
}

async fn admin_guided_tour_meta() -> impl IntoResponse {
    Json(json!({
        "data": {
            "guidedTourState": {}
        }
    }))
}

async fn admin_registration_info() -> impl IntoResponse {
    Json(json!({
        "data": {}
    }))
}

async fn admin_providers() -> impl IntoResponse {
    Json(json!([]))
}

async fn admin_providers_is_sso_locked() -> impl IntoResponse {
    Json(json!({
        "data": {
            "isSSOLocked": false
        }
    }))
}

async fn admin_providers_options() -> impl IntoResponse {
    Json(json!({
        "data": {
            "autoRegister": false,
            "defaultRole": null
        }
    }))
}

async fn admin_providers_options_update(_auth: AuthAdmin) -> impl IntoResponse {
    Json(json!({
        "data": {
            "autoRegister": false,
            "defaultRole": null
        }
    }))
}

/// Permissions an editor/author may exercise. Admin, token, webhook and
/// content-type-builder write actions are reserved for super admins.
fn editor_allowed(action: &str) -> bool {
    action.starts_with("plugin::content-manager")
        || action.starts_with("plugin::upload")
        || action.starts_with("plugin::i18n")
        || action == "plugin::content-type-builder.read"
}

async fn admin_permissions_check(
    auth: AuthAdmin,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let is_super = is_super_admin(&auth.0);
    let entries = payload
        .get("permissions")
        .and_then(|p| p.as_array())
        .cloned()
        .unwrap_or_default();

    let results: Vec<bool> = entries
        .iter()
        .map(|entry| {
            if is_super {
                return true;
            }
            let action = entry
                .as_str()
                .or_else(|| entry.get("action").and_then(|a| a.as_str()))
                .unwrap_or("");
            editor_allowed(action)
        })
        .collect();

    Json(json!({ "data": results }))
}

async fn admin_debug_dump() -> impl IntoResponse {
    Json(json!({
        "data": {
            "app": {
                "strapiVersion": "5.63.0",
                "nodeVersion": "v20.0.0"
            }
        }
    }))
}

async fn admin_forgot_password() -> impl IntoResponse {
    Json(json!({ "data": "ok" }))
}

async fn admin_reset_password() -> impl IntoResponse {
    Json(json!({ "data": "ok" }))
}

async fn admin_audit_logs(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let logs = state.db.load_audit_logs(50).await.unwrap_or_default();
    Json(json!({ "data": logs }))
}

// ========================
// AUTHENTICATION HANDLERS
// ========================

#[derive(Deserialize)]
struct RegisterAdminPayload {
    #[serde(alias = "firstName", default)]
    firstname: Option<String>,
    #[serde(alias = "lastName", default)]
    lastname: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    password: Option<String>,
    #[serde(alias = "registrationToken", default)]
    _registration_token: Option<String>,
    #[serde(alias = "deviceId", default)]
    _device_id: Option<String>,
    #[serde(alias = "userInfo", default)]
    user_info: Option<Box<RegisterAdminPayload>>,
}

async fn admin_register_admin(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<RegisterAdminPayload>,
) -> impl IntoResponse {
    let email = payload.email
        .or_else(|| payload.user_info.as_ref().and_then(|u| u.email.clone()))
        .unwrap_or_default()
        .trim()
        .to_string();

    let raw_pass = payload.password
        .or_else(|| payload.user_info.as_ref().and_then(|u| u.password.clone()))
        .unwrap_or_default();

    if email.is_empty() || raw_pass.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({
            "error": {
                "status": 400,
                "name": "ValidationError",
                "message": "Email and password are required"
            }
        }))).into_response();
    }
    if raw_pass.len() < 10 {
        return (StatusCode::BAD_REQUEST, Json(json!({
            "error": {
                "status": 400,
                "name": "ValidationError",
                "message": "Password must be at least 10 characters"
            }
        }))).into_response();
    }

    // Registration is a first-run bootstrap only: it requires an explicit
    // one-time token and is disabled as soon as any admin exists.
    if !state.admins.read().await.is_empty() {
        return (StatusCode::FORBIDDEN, Json(json!({
            "error": {
                "status": 403,
                "name": "ForbiddenError",
                "message": "Registration is disabled once an administrator exists"
            }
        }))).into_response();
    }
    if !registration_token_valid(payload._registration_token.as_deref()) {
        return (StatusCode::FORBIDDEN, Json(json!({
            "error": {
                "status": 403,
                "name": "ForbiddenError",
                "message": "A valid CMS_REGISTRATION_TOKEN is required"
            }
        }))).into_response();
    }

    let firstname = payload.firstname
        .or_else(|| payload.user_info.as_ref().and_then(|u| u.firstname.clone()))
        .unwrap_or_else(|| "Admin".to_string());

    let lastname = payload.lastname
        .or_else(|| payload.user_info.as_ref().and_then(|u| u.lastname.clone()))
        .unwrap_or_default();

    let mut admins = state.admins.write().await;
    // Re-check under the write lock to close the concurrent first-admin race.
    if !admins.is_empty() {
        return (StatusCode::FORBIDDEN, Json(json!({
            "error": {
                "status": 403,
                "name": "ForbiddenError",
                "message": "Registration is disabled once an administrator exists"
            }
        }))).into_response();
    }
    if admins.iter().any(|a| a.email.eq_ignore_ascii_case(&email)) {
        return (StatusCode::CONFLICT, Json(json!({
            "error": {
                "status": 409,
                "name": "ValidationError",
                "message": "An account with this email already exists"
            }
        }))).into_response();
    }
    let next_id = (admins.len() as u64) + 1;
    let doc_id = uuid::Uuid::new_v4().to_string();

    let hashed_pass = match auth::hash_password(&raw_pass) {
        Ok(hash) => hash,
        Err(_) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({
                "error": { "status": 500, "name": "InternalServerError", "message": "Could not store credentials" }
            }))).into_response();
        }
    };

    let user = AdminUser {
        id: next_id,
        document_id: doc_id.clone(),
        firstname,
        lastname,
        username: email.clone(),
        email: email.clone(),
        is_active: true,
        blocked: false,
        prefered_language: Some("en".to_string()),
        roles: vec![AdminRole {
            id: 1,
            name: "Super Admin".to_string(),
            code: "strapi-super-admin".to_string(),
            description: "Super Admin".to_string(),
            users_count: 1,
        }],
        password_hash: hashed_pass,
    };

    let _ = state.db.upsert_admin(&user).await;
    admins.push(user.clone());
    drop(admins);
    let _ = state.save_admins().await;
    info!("🎉 New administrator account registered: {}", user.email);

    let token = match auth::create_jwt(
        &doc_id,
        next_id,
        &user.email,
        "strapi-super-admin",
        &state.jwt_secret,
        ADMIN_JWT_TTL_SECS,
    ) {
        Ok(token) => token,
        Err(_) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({
                "error": { "status": 500, "name": "InternalServerError", "message": "Could not create session" }
            }))).into_response();
        }
    };

    let cookie_header = session_cookie(&token, ADMIN_JWT_TTL_SECS);

    (StatusCode::CREATED, [(header::SET_COOKIE, cookie_header)], Json(json!({
        "data": {
            "token": token,
            "user": user
        }
    }))).into_response()
}

async fn admin_register_user() -> impl IntoResponse {
    // Public editor self-registration is permanently disabled. Super admins
    // create accounts through the authenticated /admin/users API instead.
    (StatusCode::FORBIDDEN, Json(json!({
        "error": {
            "status": 403,
            "name": "ForbiddenError",
            "message": "Self-registration is disabled; ask a super admin to create your account"
        }
    }))).into_response()
}

async fn admin_login(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    {
        let admins = state.admins.read().await;
        if admins.is_empty() {
            return (StatusCode::BAD_REQUEST, Json(json!({
                "error": {
                    "status": 400,
                    "name": "ValidationError",
                    "message": "No admin user registered yet. Configure CMS_SEED_ADMIN_PASSWORD or bootstrap with CMS_REGISTRATION_TOKEN."
                }
            }))).into_response();
        }
    }

    let input_email = payload.get("email").and_then(|e| e.as_str()).unwrap_or("").trim().to_string();
    let input_pass = payload.get("password").and_then(|p| p.as_str()).unwrap_or("");

    if input_email.is_empty() || input_pass.is_empty() {
        return (StatusCode::BAD_REQUEST, Json(json!({
            "error": {
                "status": 400,
                "name": "ValidationError",
                "message": "Email and password are required"
            }
        }))).into_response();
    }

    let email_key = input_email.to_ascii_lowercase();
    if login_blocked(&state, &email_key).await {
        return (StatusCode::TOO_MANY_REQUESTS, Json(json!({
            "error": {
                "status": 429,
                "name": "TooManyRequestsError",
                "message": "Too many failed login attempts; try again later"
            }
        }))).into_response();
    }

    let found: Option<AdminUser> = {
        let admins = state.admins.read().await;
        admins
            .iter()
            .find(|u| u.email.eq_ignore_ascii_case(&input_email))
            .cloned()
    };

    let user = match found {
        Some(u) => {
            if !auth::verify_password(input_pass, &u.password_hash) {
                record_login_failure(&state, &email_key).await;
                return (StatusCode::BAD_REQUEST, Json(json!({
                    "error": {
                        "status": 400,
                        "name": "ValidationError",
                        "message": "Invalid email or password"
                    }
                }))).into_response();
            }
            if u.blocked || !u.is_active {
                return (StatusCode::FORBIDDEN, Json(json!({
                    "error": {
                        "status": 403,
                        "name": "ForbiddenError",
                        "message": "User account is inactive or blocked"
                    }
                }))).into_response();
            }
            u
        }
        None => {
            record_login_failure(&state, &email_key).await;
            return (StatusCode::BAD_REQUEST, Json(json!({
                "error": {
                    "status": 400,
                    "name": "ValidationError",
                    "message": "Invalid email or password"
                }
            }))).into_response();
        }
    };

    state.login_failures.write().await.remove(&email_key);

    let role_code = user.roles.first().map(|r| r.code.as_str()).unwrap_or("strapi-editor");
    let token = match auth::create_jwt(
        &user.document_id,
        user.id,
        &user.email,
        role_code,
        &state.jwt_secret,
        ADMIN_JWT_TTL_SECS,
    ) {
        Ok(token) => token,
        Err(_) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({
                "error": { "status": 500, "name": "InternalServerError", "message": "Could not create session" }
            }))).into_response();
        }
    };

    // Record audit
    let _ = state.db.insert_audit_log(&AuditLogEntry {
        id: 0,
        user_id: Some(user.id),
        user_email: Some(user.email.clone()),
        action: "admin.login".to_string(),
        target_type: Some("AdminUser".to_string()),
        target_id: Some(user.id.to_string()),
        payload: None,
        ip: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    }).await;

    let cookie_header = session_cookie(&token, ADMIN_JWT_TTL_SECS);

    (StatusCode::OK, [(header::SET_COOKIE, cookie_header)], Json(json!({
        "data": {
            "token": token,
            "user": user
        }
    }))).into_response()
}

async fn admin_renew_token(
    State(state): State<Arc<AppState>>,
    auth_user: AuthAdmin,
) -> impl IntoResponse {
    let user = auth_user.0;
    let role = user.roles.first().map(|r| r.code.as_str()).unwrap_or("strapi-editor");
    let token = match auth::create_jwt(
        &user.document_id,
        user.id,
        &user.email,
        role,
        &state.jwt_secret,
        ADMIN_JWT_TTL_SECS,
    ) {
        Ok(token) => token,
        Err(_) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({
                "error": { "status": 500, "name": "InternalServerError", "message": "Could not renew session" }
            }))).into_response();
        }
    };

    (
        StatusCode::OK,
        [(header::SET_COOKIE, session_cookie(&token, ADMIN_JWT_TTL_SECS))],
        Json(json!({ "data": { "token": token } })),
    )
        .into_response()
}

async fn admin_logout() -> impl IntoResponse {
    (
        StatusCode::OK,
        [(header::SET_COOKIE, clear_session_cookie())],
        Json(json!({ "data": {} })),
    )
        .into_response()
}

async fn admin_users_me(
    auth_user: Result<AuthAdmin, (StatusCode, Json<Value>)>,
) -> impl IntoResponse {
    match auth_user {
        Ok(AuthAdmin(user)) => (StatusCode::OK, Json(json!({ "data": user }))).into_response(),
        Err(rej) => rej.into_response(),
    }
}

async fn admin_users_me_update(
    State(state): State<Arc<AppState>>,
    auth_user: AuthAdmin,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let mut admins = state.admins.write().await;
    let current_id = auth_user.0.id;

    if let Some(email) = payload.get("email").and_then(|v| v.as_str()) {
        if admins
            .iter()
            .any(|u| u.id != current_id && u.email.eq_ignore_ascii_case(email))
        {
            return (StatusCode::CONFLICT, Json(json!({
                "error": { "status": 409, "name": "ValidationError", "message": "Email already in use" }
            }))).into_response();
        }
    }

    let new_password = payload
        .get("password")
        .and_then(|v| v.as_str())
        .filter(|p| !p.is_empty());
    let new_hash = match new_password {
        Some(password) if password.len() < 10 => {
            return (StatusCode::BAD_REQUEST, Json(json!({
                "error": { "status": 400, "name": "ValidationError", "message": "Password must be at least 10 characters" }
            }))).into_response();
        }
        Some(password) => match auth::hash_password(password) {
            Ok(hash) => Some(hash),
            Err(_) => {
                return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({
                    "error": { "status": 500, "name": "InternalServerError", "message": "Could not store credentials" }
                }))).into_response();
            }
        },
        None => None,
    };

    if let Some(user) = admins.iter_mut().find(|u| u.id == current_id) {
        if let Some(fname) = payload.get("firstname").and_then(|v| v.as_str()) {
            user.firstname = fname.to_string();
        }
        if let Some(lname) = payload.get("lastname").and_then(|v| v.as_str()) {
            user.lastname = lname.to_string();
        }
        if let Some(email) = payload.get("email").and_then(|v| v.as_str()) {
            user.email = email.to_string();
            user.username = email.to_string();
        }
        if let Some(hash) = new_hash {
            user.password_hash = hash;
        }
        let updated = user.clone();
        let _ = state.db.upsert_admin(&updated).await;
        drop(admins);
        let _ = state.save_admins().await;
        return (StatusCode::OK, Json(json!({ "data": updated }))).into_response();
    }

    (StatusCode::NOT_FOUND, Json(json!({
        "error": { "status": 404, "name": "NotFoundError", "message": "Authenticated admin no longer exists" }
    }))).into_response()
}

async fn admin_users_me_permissions(
    State(state): State<Arc<AppState>>,
    auth_user: AuthAdmin,
) -> impl IntoResponse {
    let is_super = is_super_admin(&auth_user.0);
    let actions = vec![
        "admin::roles.create",
        "admin::roles.update",
        "admin::roles.read",
        "admin::roles.delete",
        "admin::users.create",
        "admin::users.update",
        "admin::users.read",
        "admin::users.delete",
        "admin::project-settings.read",
        "admin::project-settings.update",
        "admin::webhooks.create",
        "admin::webhooks.update",
        "admin::webhooks.read",
        "admin::webhooks.delete",
        "admin::api-tokens.access",
        "admin::api-tokens.create",
        "admin::api-tokens.read",
        "admin::api-tokens.update",
        "admin::api-tokens.delete",
        "admin::api-tokens.regenerate",
        "admin::admin-tokens.access",
        "admin::admin-tokens.create",
        "admin::admin-tokens.read",
        "admin::admin-tokens.update",
        "admin::admin-tokens.delete",
        "admin::admin-tokens.regenerate",
        "admin::transfer.tokens.access",
        "admin::transfer.tokens.create",
        "admin::transfer.tokens.read",
        "admin::transfer.tokens.update",
        "admin::transfer.tokens.delete",
        "admin::transfer.tokens.regenerate",
        "admin::debug-dump.read",
        "plugin::content-type-builder.read",
        "plugin::content-type-builder.main",
        "plugin::content-manager.collection-types.configure-view",
        "plugin::content-manager.components.configure-layout",
        "plugin::content-manager.single-types.configure-view",
        "plugin::content-manager.explorer.read",
        "plugin::content-manager.explorer.create",
        "plugin::content-manager.explorer.update",
        "plugin::content-manager.explorer.delete",
        "plugin::content-manager.explorer.publish",
        "plugin::upload.read",
        "plugin::upload.assets.create",
        "plugin::upload.assets.update",
        "plugin::upload.assets.delete",
        "plugin::upload.assets.download",
        "plugin::upload.configure-view",
        "plugin::i18n.locale.read",
        "plugin::i18n.locale.create",
        "plugin::i18n.locale.update",
        "plugin::i18n.locale.delete",
    ];

    let mut permissions: Vec<Value> = actions
        .into_iter()
        .filter(|action| is_super || editor_allowed(action))
        .enumerate()
        .map(|(idx, act)| {
            json!({
                "id": (idx as u64) + 1,
                "action": act,
                "subject": null,
                "properties": {},
                "conditions": []
            })
        })
        .collect();

    // Populate explicit permissions for all registered collection types
    let schemas = state.schemas.read().await;
    let locale_codes: Vec<String> = {
        let locs = state.locales.read().await;
        locs.iter().map(|l| l.code.clone()).collect()
    };
    let mut id_counter = (permissions.len() as u64) + 1;
    let cm_actions = [
        "plugin::content-manager.explorer.read",
        "plugin::content-manager.explorer.create",
        "plugin::content-manager.explorer.update",
        "plugin::content-manager.explorer.delete",
        "plugin::content-manager.explorer.publish",
    ];

    for (uid, schema) in schemas.iter() {
        let mut field_names: Vec<String> = schema.attributes.keys().cloned().collect();
        field_names.sort();

        for action in &cm_actions {
            permissions.push(json!({
                "id": id_counter,
                "action": action,
                "subject": uid,
                "properties": {
                    "fields": field_names,
                    "locales": locale_codes
                },
                "conditions": []
            }));
            id_counter += 1;
        }
    }

    Json(json!({ "data": permissions }))
}

async fn admin_sessions_list() -> impl IntoResponse {
    Json(json!({ "data": [] }))
}

async fn admin_sessions_revoke_all() -> impl IntoResponse {
    Json(json!({ "data": {} }))
}

// ========================
// ROLES & USERS MANAGEMENT
// ========================

async fn admin_list_users(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let admins = state.admins.read().await;
    let list: Vec<AdminUser> = admins.clone();
    let total = list.len();
    Json(json!({
        "data": {
            "results": list,
            "pagination": { "page": 1, "pageSize": 25, "pageCount": 1, "total": total }
        }
    }))
}

async fn admin_create_user(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let fname = payload.get("firstname").and_then(|v| v.as_str()).unwrap_or("User");
    let lname = payload.get("lastname").and_then(|v| v.as_str()).unwrap_or("");
    let email = payload
        .get("email")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let password = payload.get("password").and_then(|v| v.as_str()).unwrap_or("");

    if email.is_empty() || password.len() < 10 {
        return (StatusCode::BAD_REQUEST, Json(json!({
            "error": {
                "status": 400,
                "name": "ValidationError",
                "message": "A valid email and a password of at least 10 characters are required"
            }
        }))).into_response();
    }

    // Only a super admin reaches this endpoint (enforced by middleware), so an
    // explicit super-admin grant is allowed; otherwise the new user is an editor.
    let wants_super = payload
        .get("roles")
        .and_then(|v| v.as_array())
        .map(|roles| {
            roles.iter().any(|r| {
                r.as_str() == Some("strapi-super-admin") || r.as_u64() == Some(1)
            })
        })
        .unwrap_or(false);

    let password_hash = match auth::hash_password(password) {
        Ok(hash) => hash,
        Err(_) => {
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({
                "error": { "status": 500, "name": "InternalServerError", "message": "Could not store credentials" }
            }))).into_response();
        }
    };

    let mut admins = state.admins.write().await;
    if admins.iter().any(|a| a.email.eq_ignore_ascii_case(&email)) {
        return (StatusCode::CONFLICT, Json(json!({
            "error": { "status": 409, "name": "ValidationError", "message": "An account with this email already exists" }
        }))).into_response();
    }

    let next_id = admins.iter().map(|u| u.id).max().unwrap_or(0) + 1;
    let role = if wants_super {
        AdminRole {
            id: 1,
            name: "Super Admin".to_string(),
            code: "strapi-super-admin".to_string(),
            description: "Super Admin".to_string(),
            users_count: 1,
        }
    } else {
        AdminRole {
            id: 2,
            name: "Editor".to_string(),
            code: "strapi-editor".to_string(),
            description: "Editor".to_string(),
            users_count: 1,
        }
    };

    let new_user = AdminUser {
        id: next_id,
        document_id: uuid::Uuid::new_v4().to_string(),
        firstname: fname.to_string(),
        lastname: lname.to_string(),
        username: email.clone(),
        email,
        is_active: true,
        blocked: false,
        prefered_language: Some("en".to_string()),
        roles: vec![role],
        password_hash,
    };

    let _ = state.db.upsert_admin(&new_user).await;
    admins.push(new_user.clone());
    drop(admins);
    let _ = state.save_admins().await;

    (StatusCode::CREATED, Json(json!({ "data": new_user }))).into_response()
}

async fn admin_get_user(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let admins = state.admins.read().await;
    if let Some(user) = admins.iter().find(|u| u.id.to_string() == id || u.document_id == id) {
        return (StatusCode::OK, Json(json!({ "data": user })));
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "User not found" })))
}

async fn admin_update_user(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let new_password = payload
        .get("password")
        .and_then(|v| v.as_str())
        .filter(|p| !p.is_empty());
    let new_hash = match new_password {
        Some(password) if password.len() < 10 => {
            return (StatusCode::BAD_REQUEST, Json(json!({
                "error": { "status": 400, "name": "ValidationError", "message": "Password must be at least 10 characters" }
            }))).into_response();
        }
        Some(password) => match auth::hash_password(password) {
            Ok(hash) => Some(hash),
            Err(_) => {
                return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({
                    "error": { "status": 500, "name": "InternalServerError", "message": "Could not store credentials" }
                }))).into_response();
            }
        },
        None => None,
    };

    let mut admins = state.admins.write().await;

    if let Some(email) = payload.get("email").and_then(|v| v.as_str()) {
        if admins.iter().any(|u| {
            u.id.to_string() != id && u.document_id != id && u.email.eq_ignore_ascii_case(email)
        }) {
            return (StatusCode::CONFLICT, Json(json!({
                "error": { "status": 409, "name": "ValidationError", "message": "Email already in use" }
            }))).into_response();
        }
    }

    let roles_snapshot = state.roles.read().await.clone();
    if let Some(user) = admins.iter_mut().find(|u| u.id.to_string() == id || u.document_id == id) {
        if let Some(fname) = payload.get("firstname").and_then(|v| v.as_str()) {
            user.firstname = fname.to_string();
        }
        if let Some(lname) = payload.get("lastname").and_then(|v| v.as_str()) {
            user.lastname = lname.to_string();
        }
        if let Some(email) = payload.get("email").and_then(|v| v.as_str()) {
            user.email = email.to_string();
            user.username = email.to_string();
        }
        if let Some(blocked) = payload.get("blocked").and_then(|v| v.as_bool()) {
            user.blocked = blocked;
        }
        if let Some(active) = payload
            .get("isActive")
            .or_else(|| payload.get("is_active"))
            .and_then(|v| v.as_bool())
        {
            user.is_active = active;
        }
        if let Some(hash) = new_hash {
            user.password_hash = hash;
        }
        if let Some(roles_val) = payload.get("roles").and_then(|v| v.as_array()) {
            let mut next_roles = Vec::new();
            for role_ref in roles_val {
                let found = if let Some(code) = role_ref.as_str() {
                    roles_snapshot.iter().find(|r| r.code == code)
                } else if let Some(role_id) = role_ref.as_u64() {
                    roles_snapshot.iter().find(|r| r.id == role_id)
                } else {
                    None
                };
                if let Some(role) = found {
                    next_roles.push(role.clone());
                }
            }
            if !next_roles.is_empty() {
                user.roles = next_roles;
            }
        }
        let updated = user.clone();
        let _ = state.db.upsert_admin(&updated).await;
        drop(admins);
        let _ = state.save_admins().await;
        return (StatusCode::OK, Json(json!({ "data": updated }))).into_response();
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "User not found" }))).into_response()
}

async fn admin_delete_user(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
    auth_user: AuthAdmin,
) -> impl IntoResponse {
    {
        let admins = state.admins.read().await;
        if let Some(target) = admins.iter().find(|u| u.id.to_string() == id || u.document_id == id) {
            if target.id == auth_user.0.id {
                return (StatusCode::BAD_REQUEST, Json(json!({
                    "error": { "status": 400, "name": "ValidationError", "message": "You cannot delete your own account" }
                }))).into_response();
            }
            if is_super_admin(target)
                && admins.iter().filter(|u| is_super_admin(u)).count() <= 1
            {
                return (StatusCode::BAD_REQUEST, Json(json!({
                    "error": { "status": 400, "name": "ValidationError", "message": "Cannot delete the last super admin" }
                }))).into_response();
            }
        }
    }

    let mut admins = state.admins.write().await;
    let before = admins.len();
    if let Some(u) = admins.iter().find(|u| u.id.to_string() == id || u.document_id == id) {
        let _ = state.db.delete_admin(u.id).await;
    }
    admins.retain(|u| u.id.to_string() != id && u.document_id != id);
    if admins.len() != before {
        drop(admins);
        let _ = state.save_admins().await;
        return (StatusCode::OK, Json(json!({ "data": { "id": id } }))).into_response();
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "User not found" }))).into_response()
}

async fn admin_batch_delete_users(
    State(state): State<Arc<AppState>>,
    auth_user: AuthAdmin,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let ids = payload.get("ids").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let id_strings: Vec<String> = ids.iter().filter_map(|v| {
        if let Some(n) = v.as_u64() {
            Some(n.to_string())
        } else if let Some(s) = v.as_str() {
            Some(s.to_string())
        } else {
            None
        }
    }).collect();

    let mut admins = state.admins.write().await;
    let super_count = admins.iter().filter(|u| is_super_admin(u)).count();
    let before = admins.len();
    let mut deletable: Vec<u64> = Vec::new();
    for id_str in &id_strings {
        if let Some(u) = admins.iter().find(|u| u.id.to_string() == *id_str || u.document_id == *id_str) {
            if u.id == auth_user.0.id {
                continue;
            }
            if is_super_admin(u) && super_count <= 1 {
                continue;
            }
            deletable.push(u.id);
        }
    }
    for admin_id in &deletable {
        let _ = state.db.delete_admin(*admin_id).await;
    }
    admins.retain(|u| !deletable.contains(&u.id));
    let deleted_count = before - admins.len();
    drop(admins);
    let _ = state.save_admins().await;

    Json(json!({ "data": { "count": deleted_count } }))
}

async fn admin_list_roles(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let roles = state.roles.read().await;
    Json(json!({ "data": *roles }))
}

async fn admin_create_role(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let mut roles = state.roles.write().await;
    let next_id = (roles.len() as u64) + 1;
    let name = payload.get("name").and_then(|v| v.as_str()).unwrap_or("Custom Role");
    let code = payload.get("code").and_then(|v| v.as_str()).unwrap_or("custom-role");
    let desc = payload.get("description").and_then(|v| v.as_str()).unwrap_or("");

    let role = AdminRole {
        id: next_id,
        name: name.to_string(),
        code: code.to_string(),
        description: desc.to_string(),
        users_count: 0,
    };
    roles.push(role.clone());
    (StatusCode::CREATED, Json(json!({ "data": role })))
}

async fn admin_get_role(
    Path(id): Path<u64>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let roles = state.roles.read().await;
    if let Some(role) = roles.iter().find(|r| r.id == id) {
        return (StatusCode::OK, Json(json!({ "data": role })));
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Role not found" })))
}

async fn admin_update_role(
    Path(id): Path<u64>,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let mut roles = state.roles.write().await;
    if let Some(role) = roles.iter_mut().find(|r| r.id == id) {
        if let Some(n) = payload.get("name").and_then(|v| v.as_str()) {
            role.name = n.to_string();
        }
        if let Some(d) = payload.get("description").and_then(|v| v.as_str()) {
            role.description = d.to_string();
        }
        return (StatusCode::OK, Json(json!({ "data": role.clone() })));
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Role not found" })))
}

async fn admin_delete_role(
    Path(id): Path<u64>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let mut roles = state.roles.write().await;
    roles.retain(|r| r.id != id);
    (StatusCode::OK, Json(json!({ "data": { "id": id } })))
}

async fn admin_get_role_permissions(Path(_id): Path<u64>) -> impl IntoResponse {
    Json(json!({
        "data": []
    }))
}

async fn admin_update_role_permissions(Path(_id): Path<u64>) -> impl IntoResponse {
    Json(json!({ "data": {} }))
}

async fn admin_get_all_permissions(State(_state): State<Arc<AppState>>) -> impl IntoResponse {
    Json(json!({
        "data": {
            "sections": {
                "collectionTypes": {},
                "plugins": {},
                "settings": {},
                "singleTypes": {}
            }
        }
    }))
}

// ========================
// WEBHOOKS MANAGEMENT
// ========================

async fn admin_list_webhooks(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let webhooks = state.webhooks.read().await;
    Json(json!({ "data": *webhooks }))
}

async fn admin_create_webhook(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let id = uuid::Uuid::new_v4().to_string();
    let name = payload.get("name").and_then(|v| v.as_str()).unwrap_or("Webhook").to_string();
    let url = payload.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();

    if let Err(e) = webhook::validate_url(&url).await {
        return (StatusCode::BAD_REQUEST, Json(json!({
            "error": { "status": 400, "name": "ValidationError", "message": e.to_string() }
        })));
    }

    let mut headers = HashMap::new();
    if let Some(h) = payload.get("headers").and_then(|v| v.as_object()) {
        for (k, v) in h {
            if let Some(s) = v.as_str() {
                headers.insert(k.clone(), s.to_string());
            }
        }
    }

    let mut events = Vec::new();
    if let Some(evs) = payload.get("events").and_then(|v| v.as_array()) {
        for ev in evs {
            if let Some(s) = ev.as_str() {
                events.push(s.to_string());
            }
        }
    }

    let webhook = Webhook {
        id: id.clone(),
        name,
        url,
        headers,
        events,
        is_enabled: true,
    };

    let _ = state.db.upsert_webhook(&webhook).await;
    let mut webhooks = state.webhooks.write().await;
    webhooks.push(webhook.clone());
    drop(webhooks);
    let _ = state.save_webhooks().await;

    (StatusCode::CREATED, Json(json!({ "data": webhook })))
}

async fn admin_get_webhook(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let webhooks = state.webhooks.read().await;
    if let Some(wh) = webhooks.iter().find(|w| w.id == id) {
        return (StatusCode::OK, Json(json!({ "data": wh })));
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Webhook not found" })))
}

async fn admin_update_webhook(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let mut webhooks = state.webhooks.write().await;
    if let Some(wh) = webhooks.iter_mut().find(|w| w.id == id) {
        if let Some(n) = payload.get("name").and_then(|v| v.as_str()) {
            wh.name = n.to_string();
        }
        if let Some(u) = payload.get("url").and_then(|v| v.as_str()) {
            if let Err(e) = webhook::validate_url(u).await {
                return (StatusCode::BAD_REQUEST, Json(json!({
                    "error": { "status": 400, "name": "ValidationError", "message": e.to_string() }
                })));
            }
            wh.url = u.to_string();
        }
        let updated = wh.clone();
        let _ = state.db.upsert_webhook(&updated).await;
        drop(webhooks);
        let _ = state.save_webhooks().await;
        return (StatusCode::OK, Json(json!({ "data": updated })));
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Webhook not found" })))
}

async fn admin_delete_webhook(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let mut webhooks = state.webhooks.write().await;
    let _ = state.db.delete_webhook(&id).await;
    webhooks.retain(|w| w.id != id);
    drop(webhooks);
    let _ = state.save_webhooks().await;
    (StatusCode::OK, Json(json!({ "data": { "id": id } })))
}

async fn admin_batch_delete_webhooks() -> impl IntoResponse {
    Json(json!({ "data": {} }))
}

async fn admin_trigger_webhook(
    Path(id): Path<String>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let webhooks = state.webhooks.read().await;
    if let Some(wh) = webhooks.iter().find(|w| w.id == id) {
        let (status_code, elapsed) = match state.webhook_dispatcher.trigger_test(wh).await {
            Ok((status, _body, elapsed)) => (status, elapsed),
            Err(_) => (StatusCode::BAD_GATEWAY.as_u16(), 0),
        };
        // Never reflect the target's response body: it may contain internal data.
        return (StatusCode::OK, Json(json!({
            "data": {
                "statusCode": status_code,
                "message": if status_code < 400 { "Webhook delivered" } else { "Webhook delivery failed" },
                "time": elapsed
            }
        }))).into_response();
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Webhook not found" }))).into_response()
}

// ========================
// API, ADMIN & TRANSFER TOKENS
// ========================

fn redact_token(token: &ApiToken) -> Value {
    let mut val = serde_json::to_value(token).unwrap_or_else(|_| json!({}));
    if let Some(obj) = val.as_object_mut() {
        let masked: String = token.access_key.chars().take(8).collect::<String>() + "…";
        obj.insert("accessKey".to_string(), json!(masked));
    }
    val
}

async fn admin_list_api_tokens(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let tokens = state.api_tokens.read().await;
    let list: Vec<Value> = tokens.iter().map(redact_token).collect();
    Json(json!({ "data": list }))
}

async fn admin_create_api_token(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let mut tokens = state.api_tokens.write().await;
    let next_id = (tokens.len() as u64) + 1;
    let now = chrono::Utc::now().to_rfc3339();
    let access_key = uuid::Uuid::new_v4().to_string().replace('-', "");

    let name = payload.get("name").and_then(|v| v.as_str()).unwrap_or("API Token");
    let desc = payload.get("description").and_then(|v| v.as_str()).unwrap_or("");
    let t_type = payload.get("type").and_then(|v| v.as_str()).unwrap_or("full-access");

    let token = ApiToken {
        id: next_id,
        name: name.to_string(),
        description: desc.to_string(),
        token_type: t_type.to_string(),
        access_key: access_key.clone(),
        created_at: now.clone(),
        updated_at: now.clone(),
        last_used_at: None,
        lifespan: payload.get("lifespan").cloned(),
        expires_at: None,
        permissions: Vec::new(),
    };

    let _ = state.db.upsert_token(&token, "api").await;
    tokens.push(token.clone());
    drop(tokens);
    let _ = state.save_tokens().await;

    let mut val = serde_json::to_value(&token).unwrap_or(json!({}));
    if let Some(obj) = val.as_object_mut() {
        obj.insert("accessKey".to_string(), json!(access_key));
    }
    (StatusCode::CREATED, Json(json!({ "data": val })))
}

async fn admin_get_api_token(
    Path(id): Path<u64>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let tokens = state.api_tokens.read().await;
    if let Some(t) = tokens.iter().find(|t| t.id == id) {
        return (StatusCode::OK, Json(json!({ "data": redact_token(t) })));
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Token not found" })))
}

async fn admin_update_api_token(
    Path(id): Path<u64>,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let mut tokens = state.api_tokens.write().await;
    if let Some(t) = tokens.iter_mut().find(|t| t.id == id) {
        if let Some(n) = payload.get("name").and_then(|v| v.as_str()) {
            t.name = n.to_string();
        }
        if let Some(d) = payload.get("description").and_then(|v| v.as_str()) {
            t.description = d.to_string();
        }
        t.updated_at = chrono::Utc::now().to_rfc3339();
        let updated = t.clone();
        let _ = state.db.upsert_token(&updated, "api").await;
        drop(tokens);
        let _ = state.save_tokens().await;
        return (StatusCode::OK, Json(json!({ "data": updated })));
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Token not found" })))
}

async fn admin_delete_api_token(
    Path(id): Path<u64>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let mut tokens = state.api_tokens.write().await;
    let _ = state.db.delete_token(id).await;
    tokens.retain(|t| t.id != id);
    drop(tokens);
    let _ = state.save_tokens().await;
    (StatusCode::OK, Json(json!({ "data": { "id": id } })))
}

async fn admin_regenerate_api_token(
    Path(id): Path<u64>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let mut tokens = state.api_tokens.write().await;
    if let Some(t) = tokens.iter_mut().find(|t| t.id == id) {
        let new_key = uuid::Uuid::new_v4().to_string().replace('-', "");
        t.access_key = new_key.clone();
        t.updated_at = chrono::Utc::now().to_rfc3339();
        let updated = t.clone();
        let _ = state.db.upsert_token(&updated, "api").await;
        drop(tokens);
        let _ = state.save_tokens().await;
        let mut val = serde_json::to_value(&updated).unwrap_or(json!({}));
        if let Some(obj) = val.as_object_mut() {
            obj.insert("accessKey".to_string(), json!(new_key));
        }
        return (StatusCode::OK, Json(json!({ "data": val })));
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Token not found" })))
}

async fn admin_list_admin_tokens(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let tokens = state.admin_tokens.read().await;
    let list: Vec<Value> = tokens.iter().map(redact_token).collect();
    Json(json!({ "data": list }))
}

async fn admin_create_admin_token(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let mut tokens = state.admin_tokens.write().await;
    let next_id = (tokens.len() as u64) + 1;
    let now = chrono::Utc::now().to_rfc3339();
    let access_key = uuid::Uuid::new_v4().to_string().replace('-', "");

    let name = payload.get("name").and_then(|v| v.as_str()).unwrap_or("Admin Token");
    let desc = payload.get("description").and_then(|v| v.as_str()).unwrap_or("");
    let t_type = payload.get("type").and_then(|v| v.as_str()).unwrap_or("full-access");

    let token = ApiToken {
        id: next_id,
        name: name.to_string(),
        description: desc.to_string(),
        token_type: t_type.to_string(),
        access_key: access_key.clone(),
        created_at: now.clone(),
        updated_at: now.clone(),
        last_used_at: None,
        lifespan: payload.get("lifespan").cloned(),
        expires_at: None,
        permissions: Vec::new(),
    };

    let _ = state.db.upsert_token(&token, "admin").await;
    tokens.push(token.clone());
    drop(tokens);
    let _ = state.save_tokens().await;

    let mut val = serde_json::to_value(&token).unwrap_or(json!({}));
    if let Some(obj) = val.as_object_mut() {
        obj.insert("accessKey".to_string(), json!(access_key));
    }
    (StatusCode::CREATED, Json(json!({ "data": val })))
}

async fn admin_get_admin_token(
    Path(id): Path<u64>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let tokens = state.admin_tokens.read().await;
    if let Some(t) = tokens.iter().find(|t| t.id == id) {
        return (StatusCode::OK, Json(json!({ "data": redact_token(t) })));
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Token not found" })))
}

async fn admin_update_admin_token(
    Path(id): Path<u64>,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let mut tokens = state.admin_tokens.write().await;
    if let Some(t) = tokens.iter_mut().find(|t| t.id == id) {
        if let Some(n) = payload.get("name").and_then(|v| v.as_str()) {
            t.name = n.to_string();
        }
        t.updated_at = chrono::Utc::now().to_rfc3339();
        let updated = t.clone();
        let _ = state.db.upsert_token(&updated, "admin").await;
        drop(tokens);
        let _ = state.save_tokens().await;
        return (StatusCode::OK, Json(json!({ "data": updated })));
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Token not found" })))
}

async fn admin_delete_admin_token(
    Path(id): Path<u64>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let mut tokens = state.admin_tokens.write().await;
    let _ = state.db.delete_token(id).await;
    tokens.retain(|t| t.id != id);
    drop(tokens);
    let _ = state.save_tokens().await;
    (StatusCode::OK, Json(json!({ "data": { "id": id } })))
}

async fn admin_regenerate_admin_token(
    Path(id): Path<u64>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let mut tokens = state.admin_tokens.write().await;
    if let Some(t) = tokens.iter_mut().find(|t| t.id == id) {
        let new_key = uuid::Uuid::new_v4().to_string().replace('-', "");
        t.access_key = new_key.clone();
        t.updated_at = chrono::Utc::now().to_rfc3339();
        let updated = t.clone();
        let _ = state.db.upsert_token(&updated, "admin").await;
        drop(tokens);
        let _ = state.save_tokens().await;
        let mut val = serde_json::to_value(&updated).unwrap_or(json!({}));
        if let Some(obj) = val.as_object_mut() {
            obj.insert("accessKey".to_string(), json!(new_key));
        }
        return (StatusCode::OK, Json(json!({ "data": val })));
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Token not found" })))
}

async fn admin_list_transfer_tokens(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let tokens = state.transfer_tokens.read().await;
    let list: Vec<Value> = tokens.iter().map(redact_token).collect();
    Json(json!({ "data": list }))
}

async fn admin_create_transfer_token(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let mut tokens = state.transfer_tokens.write().await;
    let next_id = (tokens.len() as u64) + 1;
    let now = chrono::Utc::now().to_rfc3339();
    let access_key = uuid::Uuid::new_v4().to_string().replace('-', "");

    let name = payload.get("name").and_then(|v| v.as_str()).unwrap_or("Transfer Token");
    let desc = payload.get("description").and_then(|v| v.as_str()).unwrap_or("");

    let token = ApiToken {
        id: next_id,
        name: name.to_string(),
        description: desc.to_string(),
        token_type: "push".to_string(),
        access_key: access_key.clone(),
        created_at: now.clone(),
        updated_at: now.clone(),
        last_used_at: None,
        lifespan: None,
        expires_at: None,
        permissions: vec!["push".to_string(), "pull".to_string()],
    };

    let _ = state.db.upsert_token(&token, "transfer").await;
    tokens.push(token.clone());
    drop(tokens);
    let _ = state.save_tokens().await;

    let mut val = serde_json::to_value(&token).unwrap_or(json!({}));
    if let Some(obj) = val.as_object_mut() {
        obj.insert("accessKey".to_string(), json!(access_key));
    }
    (StatusCode::CREATED, Json(json!({ "data": val })))
}

async fn admin_get_transfer_token(
    Path(id): Path<u64>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let tokens = state.transfer_tokens.read().await;
    if let Some(t) = tokens.iter().find(|t| t.id == id) {
        return (StatusCode::OK, Json(json!({ "data": redact_token(t) })));
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Token not found" })))
}

async fn admin_update_transfer_token(
    Path(id): Path<u64>,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let mut tokens = state.transfer_tokens.write().await;
    if let Some(t) = tokens.iter_mut().find(|t| t.id == id) {
        if let Some(n) = payload.get("name").and_then(|v| v.as_str()) {
            t.name = n.to_string();
        }
        t.updated_at = chrono::Utc::now().to_rfc3339();
        let updated = t.clone();
        let _ = state.db.upsert_token(&updated, "transfer").await;
        drop(tokens);
        let _ = state.save_tokens().await;
        return (StatusCode::OK, Json(json!({ "data": updated })));
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Token not found" })))
}

async fn admin_delete_transfer_token(
    Path(id): Path<u64>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let mut tokens = state.transfer_tokens.write().await;
    let _ = state.db.delete_token(id).await;
    tokens.retain(|t| t.id != id);
    drop(tokens);
    let _ = state.save_tokens().await;
    (StatusCode::OK, Json(json!({ "data": { "id": id } })))
}

async fn admin_regenerate_transfer_token(
    Path(id): Path<u64>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let mut tokens = state.transfer_tokens.write().await;
    if let Some(t) = tokens.iter_mut().find(|t| t.id == id) {
        let new_key = uuid::Uuid::new_v4().to_string().replace('-', "");
        t.access_key = new_key.clone();
        t.updated_at = chrono::Utc::now().to_rfc3339();
        let updated = t.clone();
        let _ = state.db.upsert_token(&updated, "transfer").await;
        drop(tokens);
        let _ = state.save_tokens().await;
        let mut val = serde_json::to_value(&updated).unwrap_or(json!({}));
        if let Some(obj) = val.as_object_mut() {
            obj.insert("accessKey".to_string(), json!(new_key));
        }
        return (StatusCode::OK, Json(json!({ "data": val })));
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Token not found" })))
}

// ========================
// HOMEPAGE & WIDGETS
// ========================

async fn admin_homepage_key_statistics(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let schemas = state.schemas.read().await;
    let entries_map = state.entries.read().await;
    let media = state.media_assets.read().await;
    let admins = state.admins.read().await;
    let webhooks = state.webhooks.read().await;
    let count: usize = entries_map.values().map(|e| e.len()).sum();

    Json(json!({
        "data": {
            "admins": admins.len(),
            "contentTypes": schemas.len(),
            "webhooks": webhooks.len(),
            "contentTypesCount": schemas.len(),
            "documentsCount": count,
            "assetsCount": media.len()
        }
    }))
}

async fn admin_homepage_recent_documents() -> impl IntoResponse {
    Json(json!({ "data": [] }))
}

async fn admin_homepage_count_documents() -> impl IntoResponse {
    Json(json!({ "data": 0 }))
}

async fn content_manager_count_documents(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let entries_map = state.entries.read().await;
    let mut draft_count = 0;
    let mut published_count = 0;
    for list in entries_map.values() {
        for e in list {
            if e.published_at.is_some() {
                published_count += 1;
            } else {
                draft_count += 1;
            }
        }
    }
    Json(json!({
        "data": {
            "draft": draft_count,
            "published": published_count,
            "count": draft_count + published_count
        }
    }))
}

async fn admin_homepage_get_layout() -> impl IntoResponse {
    Json(json!({
        "data": {
            "layout": []
        }
    }))
}

async fn admin_homepage_update_layout() -> impl IntoResponse {
    Json(json!({ "data": {} }))
}

// ========================
// UPLOAD & MEDIA LIBRARY
// ========================

async fn upload_get_settings() -> impl IntoResponse {
    Json(json!({
        "data": {
            "autoOrientation": false,
            "sizeOptimization": true,
            "responsiveDimensions": true
        }
    }))
}

async fn upload_update_settings() -> impl IntoResponse {
    Json(json!({
        "data": {
            "autoOrientation": false,
            "sizeOptimization": true,
            "responsiveDimensions": true
        }
    }))
}

async fn upload_get_configuration() -> impl IntoResponse {
    Json(json!({
        "data": {
            "pageSize": 10,
            "sort": "createdAt:DESC"
        }
    }))
}

async fn upload_get_folders() -> impl IntoResponse {
    Json(json!({
        "data": []
    }))
}

async fn upload_list_files(
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let media_list = state.media_assets.read().await;
    let total = media_list.len();
    let page: usize = params.get("page").and_then(|p| p.parse().ok()).unwrap_or(1).max(1);
    let page_size: usize = params
        .get("pageSize")
        .and_then(|p| p.parse().ok())
        .unwrap_or(25)
        .clamp(1, 100);
    let start = page.saturating_sub(1).saturating_mul(page_size);
    let results: Vec<MediaAsset> = media_list.iter().skip(start).take(page_size).cloned().collect();

    Json(json!({
        "results": results,
        "pagination": {
            "total": total,
            "page": page,
            "pageSize": page_size,
            "pageCount": if total == 0 { 1 } else { (total + page_size - 1) / page_size }
        }
    }))
}

async fn upload_get_file(
    Path(id): Path<u64>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let media_list = state.media_assets.read().await;
    if let Some(asset) = media_list.iter().find(|m| m.id == id) {
        return (StatusCode::OK, Json(json!(asset))).into_response();
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "File not found" }))).into_response()
}

async fn upload_delete_file(
    Path(id): Path<u64>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let mut media_list = state.media_assets.write().await;
    if let Some(pos) = media_list.iter().position(|m| m.id == id) {
        let asset = media_list.remove(pos);
        let _ = state.db.delete_media(id).await;
        let filename = format!("{}{}", asset.hash, asset.ext);
        let _ = std::fs::remove_file(state.uploads_dir.join(filename));
        return (StatusCode::OK, Json(json!(asset))).into_response();
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "File not found" }))).into_response()
}

async fn upload_file(
    State(state): State<Arc<AppState>>,
    multipart: axum::extract::Multipart,
) -> impl IntoResponse {
    match media::MediaService::handle_upload(multipart, &state.uploads_dir, "").await {
        Ok(assets) => {
            let mut media_list = state.media_assets.write().await;
            for asset in &assets {
                let _ = state.db.upsert_media(asset).await;
                media_list.insert(0, asset.clone());
            }
            (StatusCode::CREATED, Json(json!(assets))).into_response()
        }
        Err(e) => {
            tracing::error!("Upload failed: {:?}", e);
            (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": { "message": "Upload failed" } })),
            ).into_response()
        }
    }
}

// ========================
// i18n LOCALES
// ========================

async fn i18n_get_locales(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let locales = state.locales.read().await;
    Json(json!(&*locales))
}

async fn i18n_create_locale(
    State(state): State<Arc<AppState>>,
    _auth: AuthAdmin,
    Json(payload): Json<Value>,
) -> impl IntoResponse {
    let name = match payload.get("name").and_then(|v| v.as_str()) {
        Some(n) if !n.trim().is_empty() => n.trim().to_string(),
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": { "status": 400, "name": "ApplicationError", "message": "Locale name is required" } })),
            ).into_response();
        }
    };

    let code = match payload.get("code").and_then(|v| v.as_str()) {
        Some(c) if !c.trim().is_empty() => c.trim().to_string(),
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": { "status": 400, "name": "ApplicationError", "message": "Locale code is required" } })),
            ).into_response();
        }
    };

    let is_default = payload.get("isDefault").and_then(|v| v.as_bool()).unwrap_or(false);

    let mut locales = state.locales.write().await;
    if locales.iter().any(|l| l.code.eq_ignore_ascii_case(&code)) {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": { "status": 400, "name": "ApplicationError", "message": "This locale already exists" } })),
        ).into_response();
    }

    if is_default {
        let _ = state.db.clear_default_locale().await;
        for l in locales.iter_mut() {
            l.is_default = false;
        }
    }

    let now = chrono::Utc::now().to_rfc3339();
    let new_loc = Locale {
        id: (locales.len() as u64) + 1,
        name,
        code,
        is_default,
        created_at: now.clone(),
        updated_at: now,
    };

    let inserted_id = state.db.insert_locale(&new_loc).await.unwrap_or(new_loc.id);
    let mut final_loc = new_loc.clone();
    final_loc.id = inserted_id;
    locales.push(final_loc.clone());
    drop(locales);

    let _ = state.save_locales().await;

    (StatusCode::CREATED, Json(json!(final_loc))).into_response()
}

async fn i18n_update_locale(
    Path(id): Path<u64>,
    State(state): State<Arc<AppState>>,
    _auth: AuthAdmin,
    Json(payload): Json<Value>,
) -> impl IntoResponse {
    let mut locales = state.locales.write().await;
    let loc_idx = match locales.iter().position(|l| l.id == id) {
        Some(idx) => idx,
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": { "status": 404, "name": "NotFoundError", "message": "Locale not found" } })),
            ).into_response();
        }
    };

    let is_default = payload.get("isDefault").and_then(|v| v.as_bool()).unwrap_or(locales[loc_idx].is_default);
    if let Some(new_name) = payload.get("name").and_then(|v| v.as_str()) {
        if !new_name.trim().is_empty() {
            locales[loc_idx].name = new_name.trim().to_string();
        }
    }

    if is_default && !locales[loc_idx].is_default {
        let _ = state.db.clear_default_locale().await;
        for l in locales.iter_mut() {
            l.is_default = false;
        }
    }
    locales[loc_idx].is_default = is_default;
    let now = chrono::Utc::now().to_rfc3339();
    locales[loc_idx].updated_at = now.clone();

    let updated = locales[loc_idx].clone();
    let _ = state.db.update_locale(updated.id, &updated.name, updated.is_default, &updated.updated_at).await;
    drop(locales);

    let _ = state.save_locales().await;

    (StatusCode::OK, Json(json!(updated))).into_response()
}

async fn i18n_delete_locale(
    Path(id): Path<u64>,
    State(state): State<Arc<AppState>>,
    _auth: AuthAdmin,
) -> impl IntoResponse {
    let mut locales = state.locales.write().await;
    let loc_idx = match locales.iter().position(|l| l.id == id) {
        Some(idx) => idx,
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": { "status": 404, "name": "NotFoundError", "message": "Locale not found" } })),
            ).into_response();
        }
    };

    if locales[loc_idx].is_default {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": { "status": 400, "name": "ApplicationError", "message": "Cannot delete the default locale" } })),
        ).into_response();
    }

    let deleted = locales.remove(loc_idx);
    let _ = state.db.delete_locale(id).await;
    drop(locales);

    let _ = state.save_locales().await;

    (StatusCode::OK, Json(json!(deleted))).into_response()
}

async fn i18n_get_iso_locales() -> impl IntoResponse {
    Json(json!([
        { "name": "English (en)", "code": "en" },
        { "name": "Persian (fa)", "code": "fa" },
        { "name": "French (fr)", "code": "fr" },
        { "name": "German (de)", "code": "de" },
        { "name": "Spanish (es)", "code": "es" },
        { "name": "Arabic (ar)", "code": "ar" },
        { "name": "Italian (it)", "code": "it" },
        { "name": "Turkish (tr)", "code": "tr" },
        { "name": "Russian (ru)", "code": "ru" },
        { "name": "Chinese (zh)", "code": "zh" },
        { "name": "Japanese (ja)", "code": "ja" }
    ]))
}

// ========================
// CONTENT-TYPE BUILDER HANDLERS
// ========================

fn format_schema_for_ctb(schema: &ContentTypeSchema) -> Value {
    let mut attrs_array = Vec::new();
    for (attr_name, attr_def) in &schema.attributes {
        let mut attr_obj = serde_json::to_value(attr_def).unwrap_or(json!({}));
        if let Some(obj) = attr_obj.as_object_mut() {
            obj.insert("name".to_string(), json!(attr_name));
        }
        attrs_array.push(attr_obj);
    }

    json!({
        "uid": schema.uid,
        "modelName": schema.info.singular_name,
        "apiID": schema.info.singular_name,
        "kind": schema.kind,
        "modelType": "contentType",
        "collectionName": schema.info.plural_name,
        "info": schema.info,
        "options": schema.options,
        "pluginOptions": {
            "i18n": {
                "localized": true
            }
        },
        "visible": true,
        "restrictRelationsTo": null,
        "attributes": attrs_array
    })
}

async fn get_all_schemas(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let schemas = state.schemas.read().await;
    let formatted_content_types: HashMap<String, Value> = schemas
        .iter()
        .map(|(uid, schema)| (uid.clone(), format_schema_for_ctb(schema)))
        .collect();

    Json(json!({
        "data": {
            "contentTypes": formatted_content_types,
            "components": {},
            "contentStructure": null,
            "settings": {
                "renameMigrations": {
                    "attributes": false
                }
            }
        }
    }))
}

async fn get_reserved_names() -> impl IntoResponse {
    let models = vec![
        "boolean", "date", "date_time", "time", "upload", "document", "then", "strapi*", "_strapi*", "__strapi*"
    ];
    let attributes = vec![
        "id", "document_id", "created_at", "updated_at", "published_at", "created_by_id", "updated_by_id", "created_by", "updated_by", "entry_id", "localizations", "meta", "locale", "__component", "__contentType", "strapi*", "_strapi*", "__strapi*", "status"
    ];
    Json(json!({
        "data": {
            "reservedNames": {
                "models": models,
                "attributes": attributes
            },
            "models": models,
            "attributes": attributes
        },
        "reservedNames": {
            "models": models,
            "attributes": attributes
        },
        "models": models,
        "attributes": attributes
    }))
}

#[derive(Deserialize)]
struct CreateContentTypePayload {
    #[serde(rename = "contentType")]
    content_type: ContentTypeSchema,
}

async fn create_or_update_content_type(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<CreateContentTypePayload>,
) -> impl IntoResponse {
    let schema = payload.content_type;
    let mut schemas = state.schemas.write().await;
    let _ = state.persist_schema(&schema).await;
    schemas.insert(schema.uid.clone(), schema.clone());

    (StatusCode::OK, Json(json!({
        "data": {
            "uid": schema.uid
        }
    })))
}

async fn get_content_type_by_uid(
    Path(uid): Path<String>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let schemas = state.schemas.read().await;
    if let Some(schema) = schemas.get(&uid) {
        return (StatusCode::OK, Json(json!({ "data": format_schema_for_ctb(schema) }))).into_response();
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Schema not found" }))).into_response()
}

async fn update_content_type_by_uid(
    Path(uid): Path<String>,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<CreateContentTypePayload>,
) -> impl IntoResponse {
    let mut schema = payload.content_type;
    schema.uid = uid.clone();

    let mut schemas = state.schemas.write().await;
    let _ = state.persist_schema(&schema).await;
    schemas.insert(uid.clone(), schema);

    (StatusCode::OK, Json(json!({
        "data": {
            "uid": uid
        }
    })))
}

async fn delete_content_type(
    Path(uid): Path<String>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let mut schemas = state.schemas.write().await;
    if let Some(schema) = schemas.remove(&uid) {
        let _ = state.db.delete_content_type(&uid).await;
        if let Ok(file_name) = safe_schema_filename(&schema.info.singular_name) {
            let path = state.schemas_dir.join(file_name);
            let _ = fs::remove_file(path);
        }
        return (StatusCode::OK, Json(json!({ "data": { "uid": uid } }))).into_response();
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Schema not found" }))).into_response()
}

async fn update_schema_batch(
    State(state): State<Arc<AppState>>,
    Json(raw_payload): Json<Value>,
) -> impl IntoResponse {
    let mut schemas = state.schemas.write().await;

    // Extract list of content type updates
    let raw_cts = raw_payload
        .get("data")
        .and_then(|d| d.get("contentTypes"))
        .or_else(|| raw_payload.get("contentTypes"))
        .or_else(|| raw_payload.get("data"))
        .and_then(|ct| ct.as_array());

    if let Some(list) = raw_cts {
        for item in list {
            if let Ok(schema) = serde_json::from_value::<ContentTypeSchema>(item.clone()) {
                let _ = state.persist_schema(&schema).await;
                schemas.insert(schema.uid.clone(), schema);
            } else if let Some(uid) = item.get("uid").and_then(|u| u.as_str()) {
                let mut existing = schemas.get(uid).cloned().unwrap_or_else(|| {
                    let singular = item.get("singularName").and_then(|s| s.as_str()).unwrap_or("entry");
                    let plural = item.get("pluralName").and_then(|p| p.as_str()).unwrap_or("entries");
                    let display = item.get("displayName").and_then(|d| d.as_str()).unwrap_or(singular);
                    let kind = item.get("kind").and_then(|k| k.as_str()).unwrap_or("collectionType").to_string();
                    ContentTypeSchema {
                        uid: uid.to_string(),
                        kind,
                        info: ContentTypeInfo {
                            singular_name: singular.to_string(),
                            plural_name: plural.to_string(),
                            display_name: display.to_string(),
                            description: None,
                        },
                        options: Some(json!({ "draftAndPublish": true })),
                        attributes: HashMap::new(),
                    }
                });

                if let Some(disp) = item.get("displayName").and_then(|d| d.as_str()) {
                    existing.info.display_name = disp.to_string();
                }
                if let Some(sing) = item.get("singularName").and_then(|s| s.as_str()) {
                    existing.info.singular_name = sing.to_string();
                }
                if let Some(plur) = item.get("pluralName").and_then(|p| p.as_str()) {
                    existing.info.plural_name = plur.to_string();
                }

                if let Some(attr_map) = item.get("attributes").and_then(|a| a.as_object()) {
                    for (k, v) in attr_map {
                        if let Ok(attr_def) = serde_json::from_value::<AttributeDefinition>(v.clone()) {
                            existing.attributes.insert(k.clone(), attr_def);
                        }
                    }
                } else if let Some(attr_arr) = item.get("attributes").and_then(|a| a.as_array()) {
                    for attr_op in attr_arr {
                        let action = attr_op.get("action").and_then(|a| a.as_str()).unwrap_or("edit");
                        if let Some(name) = attr_op.get("name").and_then(|n| n.as_str()) {
                            if action == "delete" {
                                existing.attributes.remove(name);
                            } else if let Some(props) = attr_op.get("properties") {
                                if let Ok(attr_def) = serde_json::from_value::<AttributeDefinition>(props.clone()) {
                                    existing.attributes.insert(name.to_string(), attr_def);
                                }
                            }
                        }
                    }
                }

                let _ = state.persist_schema(&existing).await;
                schemas.insert(existing.uid.clone(), existing);
            }
        }
    }

    (StatusCode::OK, Json(json!({ "data": {}, "success": true })))
}

async fn ctb_get_components() -> impl IntoResponse {
    Json(json!({ "data": {} }))
}

async fn ctb_get_component_by_uid(Path(_uid): Path<String>) -> impl IntoResponse {
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Component not found" })))
}

async fn get_update_schema_status() -> impl IntoResponse {
    Json(json!({
        "data": {
            "isUpdating": false,
            "status": "ready"
        }
    }))
}

// ========================
// CONTENT MANAGER HANDLERS
// ========================

async fn content_manager_init(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let schemas = state.schemas.read().await;
    let mut field_sizes = HashMap::new();
    let content_types: Vec<Value> = schemas.values().map(format_schema_for_ctb).collect();

    for schema in schemas.values() {
        let mut sizes = HashMap::new();
        for (attr_name, attr_def) in &schema.attributes {
            let width = match attr_def.field_type.as_str() {
                "richtext" | "json" | "component" => 12,
                "text" => 8,
                _ => 6,
            };
            sizes.insert(attr_name.clone(), json!({ "default": width, "isCustom": false }));
        }
        field_sizes.insert(schema.uid.clone(), sizes);
    }

    Json(json!({
        "data": {
            "contentTypes": content_types,
            "components": [],
            "fieldSizes": field_sizes
        }
    }))
}

async fn content_manager_uid_generate(Json(payload): Json<Value>) -> impl IntoResponse {
    let title = payload.get("title").and_then(|t| t.as_str()).unwrap_or("document");
    let slug = title.to_lowercase().replace(' ', "-").replace(|c: char| !c.is_alphanumeric() && c != '-', "");
    Json(json!({
        "data": slug
    }))
}

async fn content_manager_uid_check_availability() -> impl IntoResponse {
    Json(json!({ "isAvailable": true }))
}

async fn content_manager_get_components() -> impl IntoResponse {
    Json(json!({ "data": {} }))
}

async fn content_manager_get_component_configuration(Path(uid): Path<String>) -> impl IntoResponse {
    Json(json!({
        "data": {
            "uid": uid,
            "category": "default",
            "settings": {},
            "metadatas": {},
            "layouts": { "edit": [] }
        }
    }))
}

async fn content_manager_update_component_configuration(Path(uid): Path<String>) -> impl IntoResponse {
    Json(json!({ "data": { "uid": uid } }))
}

async fn get_all_content_types(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let schemas = state.schemas.read().await;
    let list: Vec<Value> = schemas.values().map(format_schema_for_ctb).collect();
    Json(json!({ "data": list }))
}

fn get_schema_main_field(schema: &ContentTypeSchema) -> String {
    for name in ["title", "name", "label", "slug", "code", "email", "username"] {
        if schema.attributes.contains_key(name) {
            return name.to_string();
        }
    }
    for (name, attr) in &schema.attributes {
        if attr.field_type == "string" {
            return name.clone();
        }
    }
    "id".to_string()
}

async fn content_manager_count_draft_relations() -> impl IntoResponse {
    Json(json!({
        "data": {
            "unpublishedRelations": 0,
            "draftM2mLinks": 0
        }
    }))
}

async fn content_manager_preview_url() -> impl IntoResponse {
    Json(json!({
        "data": {
            "url": null
        }
    }))
}

async fn get_all_content_types_settings(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let schemas = state.schemas.read().await;
    let mut list = Vec::new();
    for (uid, schema) in schemas.iter() {
        let main_field = get_schema_main_field(schema);
        list.push(json!({
            "uid": uid,
            "settings": {
                "bulkable": true,
                "filterable": true,
                "searchable": true,
                "pageSize": 10,
                "mainField": main_field,
                "defaultSortBy": "id",
                "defaultSortOrder": "ASC"
            }
        }));
    }
    Json(json!({ "data": list }))
}

async fn get_content_type_configuration(
    Path(uid): Path<String>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let schemas = state.schemas.read().await;
    if let Some(schema) = schemas.get(&uid) {
        let main_field = get_schema_main_field(schema);
        let mut metadatas = HashMap::new();
        let mut list_views = Vec::new();
        let mut edit_views = Vec::new();

        metadatas.insert(
            "id".to_string(),
            json!({
                "edit": {},
                "list": { "label": "Id", "searchable": true, "sortable": true }
            }),
        );
        list_views.push("id".to_string());

        let mut attr_keys: Vec<String> = schema.attributes.keys().cloned().collect();
        attr_keys.sort();

        for attr_name in &attr_keys {
            let label = attr_name
                .split('_')
                .map(|w| {
                    let mut c = w.chars();
                    match c.next() {
                        None => String::new(),
                        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                    }
                })
                .collect::<Vec<String>>()
                .join(" ");

            metadatas.insert(
                attr_name.clone(),
                json!({
                    "edit": { "label": label, "description": "", "placeholder": "", "visible": true, "editable": true },
                    "list": { "label": label, "searchable": true, "sortable": true }
                }),
            );

            if list_views.len() < 5 {
                list_views.push(attr_name.clone());
            }

            edit_views.push(json!({ "name": attr_name, "size": 6 }));
        }

        return (StatusCode::OK, Json(json!({
            "data": {
                "contentType": {
                    "uid": uid,
                    "settings": {
                        "bulkable": true,
                        "filterable": true,
                        "searchable": true,
                        "pageSize": 10,
                        "mainField": main_field,
                        "defaultSortBy": "id",
                        "defaultSortOrder": "ASC"
                    },
                    "metadatas": metadatas,
                    "layouts": {
                        "list": list_views,
                        "edit": [edit_views]
                    }
                },
                "components": {}
            }
        })));
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "Not found" })))
}

async fn update_content_type_configuration(
    Path(uid): Path<String>,
    Json(payload): Json<Value>,
) -> impl IntoResponse {
    Json(json!({ "data": { "uid": uid, "configuration": payload } }))
}

fn format_entry_data(entry: &ContentEntry, siblings: &[ContentEntry]) -> Value {
    let status = if entry.published_at.is_some() { "published" } else { "draft" };
    let mut map = serde_json::Map::new();
    for (k, v) in &entry.fields {
        if k != "id" && k != "documentId" && k != "createdAt" && k != "updatedAt" && k != "publishedAt" && k != "status" && k != "locale" && k != "localizations" {
            map.insert(k.clone(), v.clone());
        }
    }
    map.insert("id".to_string(), json!(entry.id));
    map.insert("documentId".to_string(), json!(entry.document_id));
    map.insert("createdAt".to_string(), json!(entry.created_at));
    map.insert("updatedAt".to_string(), json!(entry.updated_at));
    map.insert("publishedAt".to_string(), json!(entry.published_at));
    map.insert("locale".to_string(), json!(entry.locale.as_deref().unwrap_or("en")));
    map.insert("status".to_string(), json!(status));

    let localizations: Vec<Value> = siblings
        .iter()
        .filter(|s| s.id != entry.id && s.document_id == entry.document_id)
        .map(|s| {
            let s_status = if s.published_at.is_some() { "published" } else { "draft" };
            let mut s_map = serde_json::Map::new();
            for (k, v) in &s.fields {
                if k != "id" && k != "documentId" && k != "createdAt" && k != "updatedAt" && k != "publishedAt" && k != "status" && k != "locale" && k != "localizations" {
                    s_map.insert(k.clone(), v.clone());
                }
            }
            s_map.insert("id".to_string(), json!(s.id));
            s_map.insert("documentId".to_string(), json!(s.document_id));
            s_map.insert("locale".to_string(), json!(s.locale.as_deref().unwrap_or("en")));
            s_map.insert("status".to_string(), json!(s_status));
            s_map.insert("createdAt".to_string(), json!(s.created_at));
            s_map.insert("updatedAt".to_string(), json!(s.updated_at));
            s_map.insert("publishedAt".to_string(), json!(s.published_at));
            Value::Object(s_map)
        })
        .collect();
    map.insert("localizations".to_string(), json!(localizations));

    Value::Object(map)
}

fn format_entry_response(entry: &ContentEntry, siblings: &[ContentEntry], default_loc: &str) -> Value {
    let data = format_entry_data(entry, siblings);
    let mut available_status = Vec::new();
    let mut available_locales = Vec::new();

    for s in siblings.iter().filter(|s| s.document_id == entry.document_id) {
        let s_status = if s.published_at.is_some() { "published" } else { "draft" };
        let s_locale = s.locale.as_deref().unwrap_or("en");
        if !available_locales.contains(&s_locale.to_string()) {
            available_locales.push(s_locale.to_string());
        }
        available_status.push(json!({
            "id": s.id,
            "documentId": s.document_id,
            "locale": s_locale,
            "status": s_status,
            "createdAt": s.created_at,
            "updatedAt": s.updated_at,
            "publishedAt": s.published_at
        }));
    }

    if available_status.is_empty() {
        let status = if entry.published_at.is_some() { "published" } else { "draft" };
        let loc = entry.locale.as_deref().unwrap_or("en");
        available_locales.push(loc.to_string());
        available_status.push(json!({
            "id": entry.id,
            "documentId": entry.document_id,
            "locale": loc,
            "status": status,
            "createdAt": entry.created_at,
            "updatedAt": entry.updated_at,
            "publishedAt": entry.published_at
        }));
    }

    json!({
        "data": data,
        "meta": {
            "availableStatus": available_status,
            "availableLocales": available_locales,
            "defaultLocale": default_loc
        }
    })
}

async fn get_entries(
    Path(uid): Path<String>,
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let entries_map = state.entries.read().await;
    let list = entries_map.get(&uid).cloned().unwrap_or_default();
    let query_res = query::execute_query(&list, &params);
    let formatted_list: Vec<Value> = query_res.results.iter().map(|e| format_entry_data(e, &list)).collect();
    Json(json!({
        "results": formatted_list,
        "pagination": {
            "total": query_res.total,
            "page": query_res.page,
            "pageSize": query_res.page_size,
            "pageCount": query_res.page_count
        }
    }))
}

async fn create_entry(
    Path(uid): Path<String>,
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
    Json(mut payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let now = chrono::Utc::now().to_rfc3339();
    let default_loc = state.default_locale_code().await;
    let doc_id = payload
        .remove("documentId")
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let locale = payload
        .remove("locale")
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .or_else(|| params.get("locale").cloned())
        .unwrap_or_else(|| default_loc.clone());

    let mut entries_map = state.entries.write().await;
    let entries = entries_map.entry(uid.clone()).or_default();

    // If entry with (document_id, locale) already exists, update it
    if let Some(existing) = entries.iter_mut().find(|e| e.document_id == doc_id && e.locale.as_deref() == Some(&locale)) {
        for (k, v) in payload {
            existing.fields.insert(k, v);
        }
        existing.updated_at = now.clone();
        let updated = existing.clone();
        let _ = state.db.upsert_entry(&uid, &updated).await;
        let siblings = entries.clone();
        drop(entries_map);
        let _ = state.save_entries(&uid).await;
        return (StatusCode::OK, Json(format_entry_response(&updated, &siblings, &default_loc)));
    }

    let next_id = (entries.len() as u64) + 1;

    let entry = ContentEntry {
        id: next_id,
        document_id: doc_id.clone(),
        created_at: now.clone(),
        updated_at: now.clone(),
        published_at: None,
        locale: Some(locale),
        status: Some("draft".to_string()),
        fields: payload,
    };

    let _ = state.db.upsert_entry(&uid, &entry).await;
    entries.push(entry.clone());
    let siblings = entries.clone();
    drop(entries_map);
    let _ = state.save_entries(&uid).await;

    // Dispatch webhook
    let webhooks = state.webhooks.read().await;
    state.webhook_dispatcher.dispatch(&webhooks, "entry.create", &uid, format_entry_data(&entry, &siblings)).await;

    // Log audit
    let _ = state.db.insert_audit_log(&AuditLogEntry {
        id: 0,
        user_id: None,
        user_email: None,
        action: "entry.create".to_string(),
        target_type: Some(uid.clone()),
        target_id: Some(doc_id.clone()),
        payload: None,
        ip: None,
        created_at: chrono::Utc::now().to_rfc3339(),
    }).await;

    // Record initial revision
    let _ = state.db.save_revision(&ContentRevision {
        id: 0,
        uid: uid.clone(),
        document_id: entry.document_id.clone(),
        version: 1,
        status: "draft".to_string(),
        author_email: None,
        snapshot: serde_json::to_value(&entry.fields).unwrap_or(Value::Null),
        created_at: now.clone(),
    }).await;

    (StatusCode::CREATED, Json(format_entry_response(&entry, &siblings, &default_loc)))
}

async fn get_entry(
    Path((uid, id)): Path<(String, String)>,
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let default_loc = state.default_locale_code().await;
    let req_locale = params.get("locale").or_else(|| params.get("plugins[i18n][locale]"));

    let mut entries_map = state.entries.write().await;
    let entries = entries_map.entry(uid.clone()).or_default();

    // 1. Match by numeric ID
    if let Ok(num_id) = id.parse::<u64>() {
        if let Some(entry) = entries.iter().find(|e| e.id == num_id) {
            let siblings = entries.clone();
            return (StatusCode::OK, Json(format_entry_response(entry, &siblings, &default_loc)));
        }
    }

    // 2. Match by document_id + requested locale
    if let Some(loc) = req_locale {
        if let Some(entry) = entries.iter().find(|e| e.document_id == id && e.locale.as_deref() == Some(loc)) {
            let siblings = entries.clone();
            return (StatusCode::OK, Json(format_entry_response(entry, &siblings, &default_loc)));
        }
    }

    // 3. Match by document_id (prefer default locale or first match)
    if let Some(entry) = entries.iter().find(|e| e.document_id == id && e.locale.as_deref() == Some(&default_loc))
        .or_else(|| entries.iter().find(|e| e.document_id == id || e.id.to_string() == id)) {
        let siblings = entries.clone();
        return (StatusCode::OK, Json(format_entry_response(entry, &siblings, &default_loc)));
    }

    // Unknown entries are a 404. Reads must never create or persist drafts.
    drop(entries_map);
    (
        StatusCode::NOT_FOUND,
        Json(json!({
            "error": {
                "status": 404,
                "name": "NotFoundError",
                "message": "Entry not found"
            }
        })),
    )
}

async fn update_entry(
    Path((uid, id)): Path<(String, String)>,
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
    Json(mut payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let default_loc = state.default_locale_code().await;
    let target_locale = payload.remove("locale")
        .and_then(|v| v.as_str().map(|s| s.to_string()))
        .or_else(|| params.get("locale").cloned());

    let expected_updated_at = payload.remove("_expectedUpdatedAt")
        .or_else(|| payload.remove("_collisionCheckUpdatedAt"))
        .and_then(|v| v.as_str().map(|s| s.to_string()));
    let force_overwrite = payload.remove("_forceOverwrite")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    payload.remove("id");
    payload.remove("documentId");
    payload.remove("createdAt");
    payload.remove("updatedAt");
    payload.remove("publishedAt");
    payload.remove("status");

    let now = chrono::Utc::now().to_rfc3339();
    let mut entries_map = state.entries.write().await;
    let entries = entries_map.entry(uid.clone()).or_default();

    let entry_pos = if let Ok(num_id) = id.parse::<u64>() {
        entries.iter().position(|e| e.id == num_id)
    } else if let Some(ref loc) = target_locale {
        entries.iter().position(|e| e.document_id == id && e.locale.as_deref() == Some(loc))
            .or_else(|| entries.iter().position(|e| e.document_id == id))
    } else {
        entries.iter().position(|e| e.document_id == id || e.id.to_string() == id)
    };

    if let Some(pos) = entry_pos {
        let entry = &mut entries[pos];

        if !force_overwrite {
            if let Some(ref exp) = expected_updated_at {
                if &entry.updated_at != exp {
                    return (
                        StatusCode::CONFLICT,
                        Json(json!({
                            "error": "ConflictError",
                            "message": "The entry was modified by another user since you loaded it.",
                            "currentUpdatedAt": entry.updated_at,
                            "expectedUpdatedAt": exp
                        })),
                    );
                }
            }
        }

        for (k, v) in payload {
            entry.fields.insert(k, v);
        }
        if let Some(loc) = target_locale {
            entry.locale = Some(loc);
        }
        entry.updated_at = now.clone();
        let updated = entry.clone();
        let _ = state.db.upsert_entry(&uid, &updated).await;
        let siblings = entries.clone();
        drop(entries_map);
        let _ = state.save_entries(&uid).await;

        // Dispatch webhook
        let webhooks = state.webhooks.read().await;
        state.webhook_dispatcher.dispatch(&webhooks, "entry.update", &uid, format_entry_data(&updated, &siblings)).await;

        // Record revision
        let prev_revs = state.db.load_revisions(&uid, &updated.document_id).await.unwrap_or_default();
        let next_ver = prev_revs.first().map(|r| r.version + 1).unwrap_or(1);
        let _ = state.db.save_revision(&ContentRevision {
            id: 0,
            uid: uid.clone(),
            document_id: updated.document_id.clone(),
            version: next_ver,
            status: updated.status.clone().unwrap_or_else(|| "draft".to_string()),
            author_email: None,
            snapshot: serde_json::to_value(&updated.fields).unwrap_or(Value::Null),
            created_at: now,
        }).await;

        return (StatusCode::OK, Json(format_entry_response(&updated, &siblings, &default_loc)));
    }

    (StatusCode::NOT_FOUND, Json(json!({ "error": "Entry not found" })))
}

async fn delete_entry(
    Path((uid, id)): Path<(String, String)>,
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let req_locale = params.get("locale").or_else(|| params.get("plugins[i18n][locale]"));
    let mut entries_map = state.entries.write().await;
    let entries = entries_map.entry(uid.clone()).or_default();
    let before = entries.len();
    let mut deleted_entry = None;

    let pos = if let Ok(num_id) = id.parse::<u64>() {
        entries.iter().position(|e| e.id == num_id)
    } else if let Some(loc) = req_locale {
        entries.iter().position(|e| e.document_id == id && e.locale.as_deref() == Some(loc))
            .or_else(|| entries.iter().position(|e| e.document_id == id))
    } else {
        entries.iter().position(|e| e.document_id == id || e.id.to_string() == id)
    };

    if let Some(p) = pos {
        deleted_entry = Some(entries.remove(p));
    }

    if entries.len() != before {
        let _ = state.db.delete_entry(&uid, &id).await;
        let siblings = entries.clone();
        drop(entries_map);
        let _ = state.save_entries(&uid).await;

        if let Some(de) = deleted_entry {
            let webhooks = state.webhooks.read().await;
            state.webhook_dispatcher.dispatch(&webhooks, "entry.delete", &uid, format_entry_data(&de, &siblings)).await;
        }

        return (StatusCode::OK, Json(json!({ "data": { "documentId": id } })));
    }

    (StatusCode::NOT_FOUND, Json(json!({ "error": "Entry not found" })))
}

async fn publish_entry(
    Path((uid, id)): Path<(String, String)>,
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let default_loc = state.default_locale_code().await;
    let now = chrono::Utc::now().to_rfc3339();
    let mut entries_map = state.entries.write().await;
    let entries = entries_map.entry(uid.clone()).or_default();

    let req_locale = params.get("locale").or_else(|| params.get("plugins[i18n][locale]"));
    let entry_pos = if let Ok(num_id) = id.parse::<u64>() {
        entries.iter().position(|e| e.id == num_id)
    } else if let Some(loc) = req_locale {
        entries.iter().position(|e| e.document_id == id && e.locale.as_deref() == Some(loc))
            .or_else(|| entries.iter().position(|e| e.document_id == id))
    } else {
        entries.iter().position(|e| e.document_id == id || e.id.to_string() == id)
    };

    if let Some(pos) = entry_pos {
        let entry = &mut entries[pos];
        entry.published_at = Some(now.clone());
        entry.updated_at = now.clone();
        entry.status = Some("published".to_string());
        let updated = entry.clone();
        let _ = state.db.upsert_entry(&uid, &updated).await;
        let siblings = entries.clone();
        drop(entries_map);
        let _ = state.save_entries(&uid).await;

        let webhooks = state.webhooks.read().await;
        state.webhook_dispatcher.dispatch(&webhooks, "entry.publish", &uid, format_entry_data(&updated, &siblings)).await;

        // Record revision
        let prev_revs = state.db.load_revisions(&uid, &updated.document_id).await.unwrap_or_default();
        let next_ver = prev_revs.first().map(|r| r.version + 1).unwrap_or(1);
        let _ = state.db.save_revision(&ContentRevision {
            id: 0,
            uid: uid.clone(),
            document_id: updated.document_id.clone(),
            version: next_ver,
            status: "published".to_string(),
            author_email: None,
            snapshot: serde_json::to_value(&updated.fields).unwrap_or(Value::Null),
            created_at: now,
        }).await;

        return (StatusCode::OK, Json(format_entry_response(&updated, &siblings, &default_loc)));
    }

    (StatusCode::NOT_FOUND, Json(json!({ "error": "Entry not found" })))
}

async fn unpublish_entry(
    Path((uid, id)): Path<(String, String)>,
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let default_loc = state.default_locale_code().await;
    let now = chrono::Utc::now().to_rfc3339();
    let mut entries_map = state.entries.write().await;
    let entries = entries_map.entry(uid.clone()).or_default();

    let req_locale = params.get("locale").or_else(|| params.get("plugins[i18n][locale]"));
    let entry_pos = if let Ok(num_id) = id.parse::<u64>() {
        entries.iter().position(|e| e.id == num_id)
    } else if let Some(loc) = req_locale {
        entries.iter().position(|e| e.document_id == id && e.locale.as_deref() == Some(loc))
            .or_else(|| entries.iter().position(|e| e.document_id == id))
    } else {
        entries.iter().position(|e| e.document_id == id || e.id.to_string() == id)
    };

    if let Some(pos) = entry_pos {
        let entry = &mut entries[pos];
        entry.published_at = None;
        entry.updated_at = now;
        entry.status = Some("draft".to_string());
        let updated = entry.clone();
        let _ = state.db.upsert_entry(&uid, &updated).await;
        let siblings = entries.clone();
        drop(entries_map);
        let _ = state.save_entries(&uid).await;

        let webhooks = state.webhooks.read().await;
        state.webhook_dispatcher.dispatch(&webhooks, "entry.unpublish", &uid, format_entry_data(&updated, &siblings)).await;

        return (StatusCode::OK, Json(format_entry_response(&updated, &siblings, &default_loc)));
    }

    (StatusCode::NOT_FOUND, Json(json!({ "error": "Entry not found" })))
}

#[derive(Deserialize)]
pub struct PresencePayload {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "userName", default = "default_presence_user")]
    pub user_name: String,
    #[serde(rename = "userEmail", default = "default_presence_email")]
    pub user_email: String,
}

fn default_presence_user() -> String {
    "Admin".to_string()
}

fn default_presence_email() -> String {
    "admin@matin.com".to_string()
}

async fn register_active_editor(
    Path((uid, id)): Path<(String, String)>,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<PresencePayload>,
) -> impl IntoResponse {
    let key = format!("{}:{}", uid, id);
    let now = chrono::Utc::now().timestamp();
    let mut map = state.active_editors.write().await;
    let list = map.entry(key).or_default();
    
    // Prune stale sessions older than 30s
    list.retain(|e| now - e.last_seen < 30);

    if let Some(existing) = list.iter_mut().find(|e| e.session_id == payload.session_id) {
        existing.last_seen = now;
        existing.user_name = payload.user_name;
        existing.user_email = payload.user_email;
    } else {
        list.push(ActiveEditor {
            session_id: payload.session_id,
            user_name: payload.user_name,
            user_email: payload.user_email,
            last_seen: now,
        });
    }

    (StatusCode::OK, Json(json!({ "data": { "activeEditors": list } })))
}

async fn get_active_editors(
    Path((uid, id)): Path<(String, String)>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let key = format!("{}:{}", uid, id);
    let now = chrono::Utc::now().timestamp();
    let mut map = state.active_editors.write().await;
    let list = map.entry(key).or_default();
    list.retain(|e| now - e.last_seen < 30);
    (StatusCode::OK, Json(json!({ "data": { "activeEditors": list } })))
}

async fn remove_active_editor(
    Path((uid, id)): Path<(String, String)>,
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let key = format!("{}:{}", uid, id);
    let session_id = params.get("sessionId").cloned().unwrap_or_default();
    let mut map = state.active_editors.write().await;
    if let Some(list) = map.get_mut(&key) {
        list.retain(|e| e.session_id != session_id);
    }
    (StatusCode::OK, Json(json!({ "data": { "ok": true } })))
}

#[derive(Deserialize)]
struct BulkActionPayload {
    #[serde(default)]
    ids: Option<Vec<Value>>,
    #[serde(rename = "documentIds", default)]
    document_ids: Option<Vec<String>>,
}

fn extract_bulk_targets(payload: &BulkActionPayload) -> std::collections::HashSet<String> {
    let mut targets = std::collections::HashSet::new();
    if let Some(docs) = &payload.document_ids {
        for d in docs {
            targets.insert(d.clone());
        }
    }
    if let Some(ids) = &payload.ids {
        for v in ids {
            if let Some(s) = v.as_str() {
                targets.insert(s.to_string());
            } else if let Some(n) = v.as_i64() {
                targets.insert(n.to_string());
            }
        }
    }
    targets
}

async fn bulk_delete_entries(
    Path(uid): Path<String>,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<BulkActionPayload>,
) -> impl IntoResponse {
    let targets = extract_bulk_targets(&payload);
    let mut entries_map = state.entries.write().await;
    let mut count = 0;
    if let Some(entries) = entries_map.get_mut(&uid) {
        let before = entries.len();
        for t in &targets {
            let _ = state.db.delete_entry(&uid, t).await;
        }
        entries.retain(|e| !targets.contains(&e.document_id) && !targets.contains(&e.id.to_string()));
        count = before - entries.len();
    }
    drop(entries_map);
    let _ = state.save_entries(&uid).await;
    (StatusCode::OK, Json(json!({ "data": { "count": count } })))
}

async fn bulk_publish_entries(
    Path(uid): Path<String>,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<BulkActionPayload>,
) -> impl IntoResponse {
    let targets = extract_bulk_targets(&payload);
    let mut entries_map = state.entries.write().await;
    let mut count = 0;
    if let Some(entries) = entries_map.get_mut(&uid) {
        for e in entries.iter_mut() {
            if targets.contains(&e.document_id) || targets.contains(&e.id.to_string()) {
                let now = chrono::Utc::now().to_rfc3339();
                e.published_at = Some(now.clone());
                e.updated_at = now;
                e.status = Some("published".to_string());
                let _ = state.db.upsert_entry(&uid, e).await;
                count += 1;
            }
        }
    }
    drop(entries_map);
    let _ = state.save_entries(&uid).await;
    (StatusCode::OK, Json(json!({ "data": { "count": count } })))
}

async fn bulk_unpublish_entries(
    Path(uid): Path<String>,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<BulkActionPayload>,
) -> impl IntoResponse {
    let targets = extract_bulk_targets(&payload);
    let mut entries_map = state.entries.write().await;
    let mut count = 0;
    if let Some(entries) = entries_map.get_mut(&uid) {
        for e in entries.iter_mut() {
            if targets.contains(&e.document_id) || targets.contains(&e.id.to_string()) {
                let now = chrono::Utc::now().to_rfc3339();
                e.published_at = None;
                e.updated_at = now;
                e.status = Some("draft".to_string());
                let _ = state.db.upsert_entry(&uid, e).await;
                count += 1;
            }
        }
    }
    drop(entries_map);
    let _ = state.save_entries(&uid).await;
    (StatusCode::OK, Json(json!({ "data": { "count": count } })))
}

// Single Types
async fn get_single_type(
    Path(model): Path<String>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let singles = state.single_entries.read().await;
    let data = singles.get(&model).cloned().unwrap_or_default();
    Json(json!({ "data": data }))
}

async fn update_single_type(
    Path(model): Path<String>,
    State(state): State<Arc<AppState>>,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let mut singles = state.single_entries.write().await;
    singles.insert(model, payload.clone());
    drop(singles);
    let _ = state.save_singles().await;
    (StatusCode::OK, Json(json!({ "data": payload })))
}

async fn get_preview_script() -> impl IntoResponse {
    (StatusCode::OK, [("content-type", "application/javascript")], "// Preview script loaded")
}

// ========================
// PUBLIC STOREFRONT HIGH-SPEED API
// ========================

async fn public_get_collection(
    Path(plural): Path<String>,
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let schemas = state.schemas.read().await;
    let target_uid = schemas.values().find(|s| s.info.plural_name == plural).map(|s| s.uid.clone());

    if let Some(uid) = target_uid {
        let entries_map = state.entries.read().await;
        let published_entries: Vec<ContentEntry> = entries_map
            .get(&uid)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|e| e.published_at.is_some())
            .collect();

        let query_res = query::execute_query(&published_entries, &params);
        let formatted: Vec<Value> = query_res.results.iter().map(|e| format_entry_data(e, &published_entries)).collect();

        return (
            StatusCode::OK,
            Json(json!({
                "data": formatted,
                "meta": {
                    "pagination": {
                        "page": query_res.page,
                        "pageSize": query_res.page_size,
                        "pageCount": query_res.page_count,
                        "total": query_res.total
                    }
                }
            })),
        ).into_response();
    }

    (
        StatusCode::NOT_FOUND,
        Json(json!({
            "error": {
                "status": 404,
                "name": "NotFoundError",
                "message": format!("Endpoint /api/{} not found", plural)
            }
        })),
    ).into_response()
}

async fn public_get_entry(
    Path((plural, id)): Path<(String, String)>,
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let schemas = state.schemas.read().await;
    let target_uid = schemas.values().find(|s| s.info.plural_name == plural).map(|s| s.uid.clone());

    if let Some(uid) = target_uid {
        let entries_map = state.entries.read().await;
        if let Some(entries) = entries_map.get(&uid) {
            let published: Vec<ContentEntry> = entries.iter().filter(|e| e.published_at.is_some()).cloned().collect();
            let req_locale = params.get("locale").or_else(|| params.get("plugins[i18n][locale]"));

            let found = if let Some(loc) = req_locale {
                published.iter().find(|e| (e.document_id == id || e.id.to_string() == id) && e.locale.as_deref() == Some(loc))
            } else {
                published.iter().find(|e| e.document_id == id || e.id.to_string() == id)
            };

            if let Some(entry) = found {
                return (StatusCode::OK, Json(json!({ "data": format_entry_data(entry, &published) }))).into_response();
            }
        }
    }

    (
        StatusCode::NOT_FOUND,
        Json(json!({
            "error": {
                "status": 404,
                "name": "NotFoundError",
                "message": format!("Entry {} not found", id)
            }
        })),
    ).into_response()
}

async fn public_create_entry(
    Path(plural): Path<String>,
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
    _auth: AuthAdmin,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let schemas = state.schemas.read().await;
    let target_uid = schemas.values().find(|s| s.info.plural_name == plural).map(|s| s.uid.clone());
    drop(schemas);

    if let Some(uid) = target_uid {
        return create_entry(Path(uid), State(state), Query(params), Json(payload)).await.into_response();
    }

    (StatusCode::NOT_FOUND, Json(json!({ "error": "Collection not found" }))).into_response()
}

async fn public_update_entry(
    Path((plural, id)): Path<(String, String)>,
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
    _auth: AuthAdmin,
    Json(payload): Json<HashMap<String, Value>>,
) -> impl IntoResponse {
    let schemas = state.schemas.read().await;
    let target_uid = schemas.values().find(|s| s.info.plural_name == plural).map(|s| s.uid.clone());
    drop(schemas);

    if let Some(uid) = target_uid {
        return update_entry(Path((uid, id)), State(state), Query(params), Json(payload)).await.into_response();
    }

    (StatusCode::NOT_FOUND, Json(json!({ "error": "Collection not found" }))).into_response()
}

async fn public_delete_entry(
    Path((plural, id)): Path<(String, String)>,
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
    _auth: AuthAdmin,
) -> impl IntoResponse {
    let schemas = state.schemas.read().await;
    let target_uid = schemas.values().find(|s| s.info.plural_name == plural).map(|s| s.uid.clone());
    drop(schemas);

    if let Some(uid) = target_uid {
        return delete_entry(Path((uid, id)), State(state), Query(params)).await.into_response();
    }

    (StatusCode::NOT_FOUND, Json(json!({ "error": "Collection not found" }))).into_response()
}

// ========================
// REVISIONS & VERSIONING HANDLERS
// ========================

async fn get_entry_revisions(
    Path((uid, id)): Path<(String, String)>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let entries_map = state.entries.read().await;
    let doc_id = if let Some(entries) = entries_map.get(&uid) {
        entries.iter().find(|e| e.document_id == id || e.id.to_string() == id).map(|e| e.document_id.clone())
    } else {
        None
    };
    let target_doc_id = doc_id.unwrap_or(id);

    match state.db.load_revisions(&uid, &target_doc_id).await {
        Ok(revs) => (StatusCode::OK, Json(json!({ "data": revs }))).into_response(),
        Err(e) => {
            tracing::warn!("Failed to load revisions for {}: {:?}", uid, e);
            (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "Failed to load revisions" }))).into_response()
        }
    }
}

async fn restore_entry_revision(
    Path((uid, id, rev_id)): Path<(String, String, u64)>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    let rev = match state.db.load_revision_by_id(rev_id).await {
        Ok(Some(r)) => r,
        Ok(None) => return (StatusCode::NOT_FOUND, Json(json!({ "error": "Revision not found" }))).into_response(),
        Err(e) => {
            tracing::warn!("Failed to load revision {}: {:?}", rev_id, e);
            return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "error": "Failed to load revision" }))).into_response();
        }
    };

    let now = chrono::Utc::now().to_rfc3339();
    let mut entries_map = state.entries.write().await;
    let entries = entries_map.entry(uid.clone()).or_default();

    if let Some(entry) = entries.iter_mut().find(|e| e.document_id == id || e.id.to_string() == id) {
        if let Some(obj) = rev.snapshot.as_object() {
            entry.fields.clear();
            for (k, v) in obj {
                entry.fields.insert(k.clone(), v.clone());
            }
        }
        entry.updated_at = now.clone();
        let updated = entry.clone();
        let _ = state.db.upsert_entry(&uid, &updated).await;
        let siblings = entries.clone();
        let default_loc = state.default_locale_code().await;
        drop(entries_map);
        let _ = state.save_entries(&uid).await;

        let _ = state.db.save_revision(&ContentRevision {
            id: 0,
            uid: uid.clone(),
            document_id: updated.document_id.clone(),
            version: rev.version + 1,
            status: updated.status.clone().unwrap_or_else(|| "draft".to_string()),
            author_email: None,
            snapshot: serde_json::to_value(&updated.fields).unwrap_or(Value::Null),
            created_at: now,
        }).await;

        let webhooks = state.webhooks.read().await;
        state.webhook_dispatcher.dispatch(&webhooks, "entry.update", &uid, format_entry_data(&updated, &siblings)).await;

        return (StatusCode::OK, Json(format_entry_response(&updated, &siblings, &default_loc))).into_response();
    }

    (StatusCode::NOT_FOUND, Json(json!({ "error": "Entry not found" }))).into_response()
}

// ========================
// ON-THE-FLY IMAGE RESIZE WORKER
// ========================

async fn upload_resize_file(
    Path(filename): Path<String>,
    Query(query): Query<media::TransformQuery>,
    State(state): State<Arc<AppState>>,
) -> impl IntoResponse {
    // Image decoding/resizing is CPU-bound; keep it off the async runtime.
    let uploads_dir = state.uploads_dir.clone();
    let task = tokio::task::spawn_blocking(move || {
        media::MediaService::process_dynamic_resize(&uploads_dir, &filename, query)
    })
    .await;

    match task {
        Ok(Ok((bytes, mime))) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, mime),
                (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            ],
            bytes,
        ).into_response(),
        Ok(Err(e)) => {
            tracing::warn!("Image resize failed: {:?}", e);
            (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "Image not found or could not be processed" })),
            ).into_response()
        }
        Err(e) => {
            tracing::error!("Image resize worker failed: {:?}", e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "Image processing unavailable" })),
            ).into_response()
        }
    }
}

// ========================
// GEOJSON & MAP PROXIMITY ENDPOINTS
// ========================

async fn public_get_collection_geojson(
    Path(plural): Path<String>,
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let schemas = state.schemas.read().await;
    let target_uid = schemas.values().find(|s| s.info.plural_name == plural).map(|s| s.uid.clone());

    if let Some(uid) = target_uid {
        let entries_map = state.entries.read().await;
        let published_entries: Vec<ContentEntry> = entries_map
            .get(&uid)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|e| e.published_at.is_some())
            .collect();

        let query_res = query::execute_query(&published_entries, &params);
        let geo_field = params.get("geo_field").map(|s| s.as_str()).unwrap_or("location");
        let geojson = query::to_geojson(&query_res.results, geo_field);

        return (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/geo+json")],
            Json(geojson),
        ).into_response();
    }

    (
        StatusCode::NOT_FOUND,
        Json(json!({
            "error": {
                "status": 404,
                "name": "NotFoundError",
                "message": format!("Endpoint /api/{}/geojson not found", plural)
            }
        })),
    ).into_response()
}

async fn content_manager_get_collection_geojson(
    Path(uid): Path<String>,
    State(state): State<Arc<AppState>>,
    Query(params): Query<HashMap<String, String>>,
) -> impl IntoResponse {
    let entries_map = state.entries.read().await;
    let entries = entries_map.get(&uid).cloned().unwrap_or_default();
    let query_res = query::execute_query(&entries, &params);
    let geo_field = params.get("geo_field").map(|s| s.as_str()).unwrap_or("location");
    let geojson = query::to_geojson(&query_res.results, geo_field);

    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/geo+json")],
        Json(geojson),
    )
}

// ========================
// SYSTEM HEALTH & RUNTIME METRICS
// ========================

async fn admin_health(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let schemas_count = state.schemas.read().await.len();
    let entries_count: usize = state.entries.read().await.values().map(|v| v.len()).sum();
    let admins_count = state.admins.read().await.len();
    let media_count = state.media_assets.read().await.len();

    Json(json!({
        "status": "healthy",
        "engine": "AR-CMS High-Performance Zero-Restart Rust Engine",
        "version": "1.0.0",
        "database": {
            "type": "SQLite 3",
            "journalMode": "WAL",
            "status": "connected"
        },
        "stats": {
            "contentTypes": schemas_count,
            "totalEntries": entries_count,
            "mediaAssets": media_count,
            "admins": admins_count
        },
        "features": {
            "zeroRestartHotReload": true,
            "dynamicImageResizer": true,
            "geoSpatialQueries": true,
            "contentRevisions": true,
            "auditLogging": true,
            "webhooks": true
        }
    }))
}
