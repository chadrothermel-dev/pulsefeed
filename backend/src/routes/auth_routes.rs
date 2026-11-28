use axum::{
    extract::State,
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use chrono::Utc;
use rusqlite::params;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::{
    audit::log_audit,
    auth::{create_jwt, hash_password, verify_password, AuthUser},
    leo::load_settings_map,
    models::User,
    AppState,
};

#[derive(Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

#[derive(Deserialize)]
pub struct RegisterRequest {
    pub email: String,
    pub name: String,
    pub password: String,
}

pub async fn login(
    State(state): State<AppState>,
    Json(req): Json<LoginRequest>,
) -> impl IntoResponse {
    let conn = match state.db.get() {
        Ok(c) => c,
        Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": "DB error"}))).into_response(),
    };

    let email = req.email.trim().to_lowercase();
    if state.rate_limiter.is_blocked(&email) {
        log_audit(&conn, None, Some(&email), "auth.login.ratelimited", "user", None, "Too many failed login attempts");
        return (
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({"error": "Too many failed login attempts. Please wait 5 minutes and try again."})),
        )
            .into_response();
    }

    let row: Option<(String, String, String, String, String, i64, String)> = conn
        .query_row(
            "SELECT id, email, name, password_hash, role, is_active, created_at FROM users WHERE lower(email) = ?1",
            params![email],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)),
        )
        .ok();

    let Some((id, email, name, hash, role, is_active, created_at)) = row else {
        state.rate_limiter.record_failure(&email);
        log_audit(&conn, None, Some(&email), "auth.login.failed", "user", None, "Unknown email");
        return (StatusCode::UNAUTHORIZED, Json(json!({"error": "Invalid email or password"}))).into_response();
    };

    if is_active == 0 {
        log_audit(&conn, Some(&id), Some(&email), "auth.login.failed", "user", Some(&id), "Account pending approval or disabled");
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error": "Your account is pending administrator approval or has been disabled."})),
        )
            .into_response();
    }

    if !verify_password(&req.password, &hash) {
        state.rate_limiter.record_failure(&email);
        log_audit(&conn, Some(&id), Some(&email), "auth.login.failed", "user", Some(&id), "Invalid password");
        return (StatusCode::UNAUTHORIZED, Json(json!({"error": "Invalid email or password"}))).into_response();
    }

    state.rate_limiter.clear(&email);

    let auth_user = AuthUser {
        id: id.clone(),
        email: email.clone(),
        name: name.clone(),
        role: role.clone(),
    };

    let token = match create_jwt(&auth_user, &state.config.jwt_secret) {
        Ok(t) => t,
        Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": "Token error"}))).into_response(),
    };

    log_audit(&conn, Some(&id), Some(&email), "auth.login", "user", Some(&id), "User signed in");

    Json(json!({
        "token": token,
        "user": User {
            id,
            email,
            name,
            role,
            is_active: true,
            created_at,
        }
    }))
    .into_response()
}

pub async fn register(
    State(state): State<AppState>,
    Json(req): Json<RegisterRequest>,
) -> impl IntoResponse {
    let conn = match state.db.get() {
        Ok(c) => c,
        Err(_) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": "DB error"}))).into_response(),
    };

    if req.email.trim().is_empty() || req.password.len() < 12 || req.name.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "Name, valid email, and a password of at least 12 characters are required"})),
        )
            .into_response();
    }

    let email = req.email.trim().to_lowercase();
    let hash = match hash_password(&req.password) {
        Ok(h) => h,
        Err(e) => return (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e}))).into_response(),
    };

    let id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    let role = "member".to_string();

    // Enterprise Edition: new self-registered accounts start inactive (is_active = 0)
    // and require explicit Admin approval in Enterprise Console -> Users & RBAC before login.
    let require_approval = !state.config.is_personal();
    let initial_active = if require_approval { 0 } else { 1 };

    if conn
        .execute(
            "INSERT INTO users (id, email, name, password_hash, role, is_active, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, email, req.name.trim(), hash, role, initial_active, now],
        )
        .is_err()
    {
        return (StatusCode::CONFLICT, Json(json!({"error": "Email already registered"}))).into_response();
    }

    if require_approval {
        log_audit(
            &conn,
            Some(&id),
            Some(&email),
            "auth.register.pending",
            "user",
            Some(&id),
            "New account requested — awaiting admin approval",
        );
        return (
            StatusCode::ACCEPTED,
            Json(json!({
                "pending_approval": true,
                "message": "Account created! An administrator must approve your account before you can sign in."
            })),
        )
            .into_response();
    }

    let auth_user = AuthUser {
        id: id.clone(),
        email: email.clone(),
        name: req.name.trim().to_string(),
        role: role.clone(),
    };

    let token = create_jwt(&auth_user, &state.config.jwt_secret).unwrap_or_default();
    log_audit(&conn, Some(&id), Some(&email), "auth.register", "user", Some(&id), "New user registered");

    (
        StatusCode::CREATED,
        Json(json!({
            "token": token,
            "user": User {
                id,
                email,
                name: req.name.trim().to_string(),
                role,
                is_active: true,
                created_at: now,
            }
        })),
    )
        .into_response()
}

pub async fn me(user: AuthUser) -> impl IntoResponse {
    Json(json!({
        "id": user.id,
        "email": user.email,
        "name": user.name,
        "role": user.role,
    }))
}

pub async fn sso_public_config(State(state): State<AppState>) -> impl IntoResponse {
    let conn = match state.db.get() {
        Ok(c) => c,
        Err(_) => return Json(json!({"sso_enabled": false})),
    };
    let map = load_settings_map(&conn);
    let enabled = map.get("sso_enabled").map(|v| v == "true").unwrap_or(false);
    Json(json!({
        "sso_enabled": enabled,
        "provider_name": map.get("sso_provider_name").cloned().unwrap_or_default(),
        "issuer_url": map.get("sso_issuer_url").cloned().unwrap_or_default(),
    }))
}
