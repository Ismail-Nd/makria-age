mod agents;
mod auth;
mod changes;
mod coordination;
mod desk;
mod events;
mod gateway;
mod integrations;
mod knowledge;
mod tasks;
mod team;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use axum_extra::extract::cookie::Key;
use contracts::{event_types as ev, permissions as perm};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{PgPool, Postgres, Row, Transaction};
use std::{env, net::SocketAddr, sync::Arc};
use uuid::Uuid;

pub struct Config {
    pub database_url: String,
    pub bind_addr: SocketAddr,
    pub studio_url: String,
    pub session_secret: String,
    pub github: Option<(String, String)>,
    pub github_web: String,
    pub github_api: String,
    pub runner_secret: Option<String>,
    pub dev_login: bool,
}

pub const GITHUB_WEB: &str = "https://github.com";
pub const GITHUB_API: &str = "https://api.github.com";

fn loopback(url: &reqwest::Url) -> bool {
    matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]"))
}

/// Development sign-in accepts any name, so it never leaves this computer.
fn check_dev_login(bind: SocketAddr, studio_url: &str) -> Result<(), &'static str> {
    if bind.ip().is_loopback() && reqwest::Url::parse(studio_url).is_ok_and(|u| loopback(&u)) {
        Ok(())
    } else {
        Err("STUDIO_DEV_LOGIN requires a loopback BIND_ADDR and STUDIO_URL")
    }
}

/// GitHub credentials go to these origins. Plain HTTP is only for a loopback test provider.
fn origin(value: String) -> Result<String, &'static str> {
    let url = reqwest::Url::parse(&value).map_err(|_| "Invalid GitHub origin")?;
    if url.scheme() == "https" || (url.scheme() == "http" && loopback(&url)) {
        Ok(value.trim_end_matches('/').into())
    } else {
        Err("GitHub origins require HTTPS or loopback")
    }
}

impl Config {
    pub fn from_env() -> Result<Self, Box<dyn std::error::Error>> {
        let optional = |name| env::var(name).ok().filter(|s| !s.is_empty());
        let bind_addr = optional("BIND_ADDR")
            .unwrap_or_else(|| "127.0.0.1:8080".into())
            .parse()?;
        let session_secret = env::var("SESSION_SECRET")?;
        if session_secret.len() < 32 {
            return Err("SESSION_SECRET must be at least 32 bytes".into());
        }
        let github = match (
            optional("GITHUB_CLIENT_ID"),
            optional("GITHUB_CLIENT_SECRET"),
        ) {
            (Some(id), Some(secret)) => Some((id, secret)),
            (None, None) => None,
            _ => return Err("Set both GitHub credentials or neither".into()),
        };
        let studio_url: String = optional("STUDIO_URL")
            .unwrap_or_else(|| format!("http://{bind_addr}"))
            .trim_end_matches('/')
            .into();
        let dev_login = optional("STUDIO_DEV_LOGIN").as_deref() == Some("1");
        if dev_login {
            check_dev_login(bind_addr, &studio_url)?;
        }
        Ok(Self {
            database_url: env::var("DATABASE_URL")?,
            bind_addr,
            studio_url,
            session_secret,
            github,
            github_web: origin(optional("GITHUB_WEB_URL").unwrap_or(GITHUB_WEB.into()))?,
            github_api: origin(optional("GITHUB_API_URL").unwrap_or(GITHUB_API.into()))?,
            runner_secret: optional("RUNNER_SHARED_SECRET"),
            dev_login,
        })
    }
}

#[derive(Clone)]
struct App {
    db: PgPool,
    config: Arc<Config>,
    key: Key,
    wake: tokio::sync::broadcast::Sender<Uuid>,
}

pub async fn router(db: PgPool, config: Config) -> Result<Router, sqlx::migrate::MigrateError> {
    use sha2::{Digest, Sha512};
    sqlx::migrate!().run(&db).await?;
    let key = Key::from(&Sha512::digest(config.session_secret.as_bytes()));
    let wake = events::listen(db.clone());
    gateway::watch(db.clone());
    coordination::watch(db.clone(), wake.subscribe());
    let app = App {
        db,
        key,
        wake,
        config: Arc::new(config),
    };
    Ok(Router::new()
        .route("/api/v1/ready", get(ready))
        .merge(auth::routes(app.config.dev_login))
        .route("/api/v1/projects/{id}/desk", get(desk::snapshot))
        .nest(
            "/api/v1",
            team::routes()
                .merge(tasks::routes())
                .merge(knowledge::routes())
                .merge(events::routes())
                .merge(gateway::human_routes())
                .merge(changes::routes())
                .merge(agents::routes())
                .merge(coordination::routes()),
        )
        .nest(
            "/api/agent/v1",
            gateway::routes().merge(integrations::routes()),
        )
        .layer(axum::middleware::from_fn(headers))
        .with_state(app))
}

// No account or project data is exposed to unauthenticated desktop clients.
async fn ready(State(app): State<App>) -> Result<Json<Value>, StatusCode> {
    tokio::time::timeout(
        std::time::Duration::from_secs(1),
        sqlx::query("SELECT 1").execute(&app.db),
    )
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let sign_in = json!({"github":app.config.github.is_some(),"dev":app.config.dev_login});
    Ok(Json(
        json!({"service":"makria-studio","protocol":1,"sign_in":sign_in}),
    ))
}

async fn headers(req: axum::extract::Request, next: axum::middleware::Next) -> Response {
    let method = req.method().clone();
    let route = req
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .map(|p| p.as_str().to_owned());
    let mut res = next.run(req).await;
    tracing::info!(%method,?route,status=res.status().as_u16(),"request");
    if res.status().is_client_error()
        && res
            .headers()
            .get("content-type")
            .is_none_or(|v| v != "application/json")
    {
        let code = match res.status() {
            StatusCode::NOT_FOUND => "not_found",
            StatusCode::METHOD_NOT_ALLOWED => "method_not_allowed",
            _ => "invalid_request",
        };
        res = Error(res.status(), code).into_response();
    }
    let h = res.headers_mut();
    h.insert("content-security-policy","default-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'".parse().unwrap());
    h.insert("referrer-policy", "no-referrer".parse().unwrap());
    h.insert("cache-control", "no-store".parse().unwrap());
    h.insert("x-content-type-options", "nosniff".parse().unwrap());
    res
}

type ResultApi<T = Json<Value>> = Result<T, Error>;
#[derive(Debug, thiserror::Error)]
#[error("{0}: {1}")]
struct Error(StatusCode, &'static str);
const DENIED: Error = Error(StatusCode::FORBIDDEN, "permission_denied");
const MISSING: Error = Error(StatusCode::NOT_FOUND, "not_found");
const INVALID: Error = Error(StatusCode::BAD_REQUEST, "invalid_request");
const UNAUTH: Error = Error(StatusCode::UNAUTHORIZED, "login_required");
const CONFLICT: Error = Error(StatusCode::CONFLICT, "conflict");
const INTERNAL: Error = Error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (
            self.0,
            Json(json!({"error":{"code":self.1,"message":self.1.replace('_'," "),"details":{}}})),
        )
            .into_response()
    }
}

impl From<sqlx::Error> for Error {
    fn from(e: sqlx::Error) -> Self {
        match e {
            sqlx::Error::RowNotFound => MISSING,
            sqlx::Error::Database(ref d)
                if d.is_unique_violation() || d.is_foreign_key_violation() =>
            {
                CONFLICT
            }
            sqlx::Error::Database(ref d) if d.is_check_violation() => INVALID,
            _ => {
                tracing::error!(kind=?std::mem::discriminant(&e),code=?e.as_database_error().and_then(|d|d.code()),"database failure");
                INTERNAL
            }
        }
    }
}

fn nonempty(s: &str) -> ResultApi<()> {
    // PostgreSQL text cannot hold NUL.
    if s.trim().is_empty() || s.contains('\0') {
        Err(INVALID)
    } else {
        Ok(())
    }
}

fn wire<T: Serialize>(v: T) -> String {
    json!(v).as_str().expect("string enum").into()
}

fn decode<T: serde::de::DeserializeOwned>(v: Value) -> ResultApi<T> {
    serde_json::from_value(v).map_err(|_| INVALID)
}

#[derive(Clone, Copy)]
struct Human {
    user: Uuid,
    csrf: Uuid,
    expires: i64,
    session: Uuid,
}

type Tx = Transaction<'static, Postgres>;
struct Project {
    tx: Tx,
    id: Uuid,
    member: Uuid,
    permissions: Vec<String>,
    agent: Option<(Uuid, Uuid)>,
}

impl Project {
    // Serialize mutations per project before reading permissions, graph edges or
    // allocating event IDs. This also makes committed cursor order unambiguous.
    async fn open(db: &PgPool, id: Uuid, h: Human, write: bool) -> ResultApi<Self> {
        let mut tx = db.begin().await?;
        if write {
            lock_project(&mut tx, id).await?;
        }
        Self::load(tx, id, h.user).await
    }
    async fn load(mut tx: Tx, id: Uuid, user: Uuid) -> ResultApi<Self> {
        let (member, permissions) = sqlx::query_as(
            "SELECT m.id, ARRAY(
             SELECT unnest(r.permissions) FROM member_roles mr JOIN roles r ON r.id=mr.role_id WHERE
             mr.member_id=m.id)
             FROM project_members m WHERE m.project_id=$1 AND m.user_id=$2 AND m.status='active'",
        )
        .bind(id)
        .bind(user)
        .fetch_one(&mut *tx)
        .await?;
        Ok(Self {
            tx,
            id,
            member,
            permissions,
            agent: None,
        })
    }
    fn require(&self, permission: &str) -> ResultApi<()> {
        authorize(&self.permissions, permission)
    }
    async fn emit(&mut self, kind: &str, entity: &str, id: Uuid, payload: Value) -> ResultApi<()> {
        let (actor, who) = self
            .agent
            .map_or(("member", self.member), |(a, _)| ("agent", a));
        sqlx::query(
            "INSERT INTO events(project_id,type,actor_type,actor_id,entity_type,entity_id,payload)
            VALUES ($1,$2,$3,$4,$5,$6,$7)",
        )
        .bind(self.id)
        .bind(kind)
        .bind(actor)
        .bind(who)
        .bind(entity)
        .bind(id)
        .bind(payload)
        .execute(&mut *self.tx)
        .await?;
        Ok(())
    }
    async fn finish(self, v: Value) -> ResultApi {
        self.tx.commit().await?;
        Ok(Json(v))
    }
}

async fn lock_project(tx: &mut Tx, id: Uuid) -> ResultApi<()> {
    sqlx::query("SELECT id FROM projects WHERE id=$1 FOR UPDATE")
        .bind(id)
        .fetch_one(&mut **tx)
        .await?;
    Ok(())
}

fn authorize(granted: &[String], needed: &str) -> ResultApi<()> {
    if perm::allows(granted, needed) {
        Ok(())
    } else {
        Err(DENIED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn authorization_is_deny_by_default() {
        assert!(authorize(&[], perm::TASK_CREATE).is_err());
        assert!(authorize(&[perm::TASK_CREATE.into()], perm::TASK_ASSIGN).is_err());
        assert!(authorize(&[perm::PROJECT_ADMIN.into()], perm::TASK_ASSIGN).is_ok());
    }
    #[test]
    fn dev_login_and_plain_http_stay_on_loopback() {
        for (bind, url, ok) in [
            ("127.0.0.1:8080", "http://127.0.0.1:8080", true),
            ("[::1]:8080", "http://localhost:8080", true),
            ("0.0.0.0:8080", "http://127.0.0.1:8080", false),
            ("127.0.0.1:8080", "https://studio.example", false),
            ("127.0.0.1:8080", "http://127.0.0.1.example", false),
        ] {
            assert_eq!(check_dev_login(bind.parse().unwrap(), url).is_ok(), ok);
        }
        for (url, ok) in [
            ("https://github.com/", true),
            ("http://127.0.0.1:9", true),
            ("http://github.com", false),
            ("ftp://localhost", false),
        ] {
            assert_eq!(origin(url.into()).is_ok(), ok);
        }
    }
}
