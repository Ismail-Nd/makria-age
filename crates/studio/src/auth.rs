use super::*;
use axum::{
    extract::{FromRef, FromRequestParts},
    http::request::Parts,
    response::Redirect,
};
use axum_extra::extract::cookie::{Cookie, SameSite, SignedCookieJar};
use chrono::Utc;
use oauth2::{
    AuthUrl, AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointNotSet, EndpointSet,
    RedirectUrl, TokenResponse, TokenUrl, basic::BasicClient,
};
use sha2::{Digest, Sha256};

pub fn routes(dev: bool) -> Router<App> {
    let mut r = Router::new()
        .route("/auth/github", get(login))
        .route("/auth/github/callback", get(callback))
        .route("/api/v1/session", get(session))
        .route("/logout", post(logout));
    if dev {
        r = r.route("/dev/login", get(dev_login));
    }
    r
}

pub fn token() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

pub fn hash(s: &str) -> Vec<u8> {
    Sha256::digest(s).to_vec()
}

impl FromRef<App> for Key {
    fn from_ref(a: &App) -> Self {
        a.key.clone()
    }
}

impl FromRequestParts<App> for Human {
    type Rejection = Error;
    async fn from_request_parts(parts: &mut Parts, a: &App) -> ResultApi<Self> {
        let jar = SignedCookieJar::from_headers(&parts.headers, a.key.clone());
        let c = jar.get("studio").ok_or(UNAUTH)?;
        let mut parts_cookie = c.value().split('.');
        let mut field = || parts_cookie.next().ok_or(UNAUTH);
        let user = field()?.parse().map_err(|_| UNAUTH)?;
        let csrf = field()?.parse().map_err(|_| UNAUTH)?;
        let expires = field()?.parse().map_err(|_| UNAUTH)?;
        if expires <= Utc::now().timestamp() {
            return Err(UNAUTH);
        }
        if !parts.method.is_safe()
            && parts
                .headers
                .get("x-csrf-token")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<Uuid>().ok())
                != Some(csrf)
        {
            return Err(Error(StatusCode::FORBIDDEN, "invalid_csrf"));
        }
        Ok(Self {
            user,
            csrf,
            expires,
        })
    }
}

fn cookie(a: &App, name: &'static str, value: String) -> Cookie<'static> {
    Cookie::build((name, value))
        .path("/")
        .http_only(true)
        .secure(a.config.studio_url.starts_with("https://"))
        .same_site(SameSite::Lax)
        .build()
}

fn signed_in(a: &App, jar: SignedCookieJar, id: Uuid) -> Response {
    let csrf = Uuid::new_v4();
    let value = format!("{id}.{csrf}.{}", Utc::now().timestamp() + 43200);
    (
        jar.add(cookie(a, "studio", value)),
        [("x-csrf-token", csrf.to_string())],
        Redirect::to("/"),
    )
        .into_response()
}

async fn session(h: Human) -> Json<Value> {
    Json(json!({"user_id":h.user,"csrf_token":h.csrf}))
}

async fn logout(_: Human, jar: SignedCookieJar) -> impl IntoResponse {
    (
        jar.remove(Cookie::build("studio").path("/").build()),
        StatusCode::NO_CONTENT,
    )
}

#[derive(Deserialize)]
struct Dev {
    user: String,
}

async fn dev_login(
    State(a): State<App>,
    jar: SignedCookieJar,
    Query(q): Query<Dev>,
) -> ResultApi<Response> {
    nonempty(&q.user)?;
    if q.user.len() > 100 {
        return Err(INVALID);
    }
    let id = sqlx::query_scalar(
        "INSERT INTO users(name,dev_login) VALUES($1,$1) ON CONFLICT(dev_login)
        DO UPDATE SET updated_at=now() RETURNING id",
    )
    .bind(q.user)
    .fetch_one(&a.db)
    .await?;
    Ok(signed_in(&a, jar, id))
}

type Github = BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet>;
fn github(a: &App) -> ResultApi<Github> {
    let (id, secret) = a.config.github.clone().ok_or(MISSING)?;
    Ok(BasicClient::new(ClientId::new(id))
        .set_client_secret(ClientSecret::new(secret))
        .set_auth_uri(AuthUrl::new("https://github.com/login/oauth/authorize".into()).unwrap())
        .set_token_uri(TokenUrl::new("https://github.com/login/oauth/access_token".into()).unwrap())
        .set_redirect_uri(
            RedirectUrl::new(format!("{}/auth/github/callback", a.config.studio_url))
                .map_err(|_| INTERNAL)?,
        ))
}

async fn login(State(a): State<App>, jar: SignedCookieJar) -> ResultApi<Response> {
    let (url, state) = github(&a)?.authorize_url(CsrfToken::new_random).url();
    let value = format!("{}.{}", state.secret(), Utc::now().timestamp() + 600);
    Ok((
        jar.add(cookie(&a, "oauth_state", value)),
        Redirect::to(url.as_str()),
    )
        .into_response())
}

#[derive(Deserialize)]
struct Callback {
    code: String,
    state: String,
}

#[derive(Deserialize)]
struct Profile {
    id: i64,
    login: String,
    avatar_url: Option<String>,
}

async fn callback(
    State(a): State<App>,
    jar: SignedCookieJar,
    Query(q): Query<Callback>,
) -> ResultApi<Response> {
    let saved = jar.get("oauth_state").ok_or(DENIED)?;
    let (state, until) = saved.value().split_once('.').ok_or(DENIED)?;
    if q.state != state || until.parse::<i64>().unwrap_or_default() <= Utc::now().timestamp() {
        return Err(DENIED);
    }
    let http = reqwest::Client::builder()
        .user_agent("makria-studio")
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|_| INTERNAL)?;
    let token = github(&a)?
        .exchange_code(AuthorizationCode::new(q.code))
        .request_async(&http)
        .await
        .map_err(|_| UNAUTH)?;
    let profile: Profile = http
        .get("https://api.github.com/user")
        .bearer_auth(token.access_token().secret())
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|_| UNAUTH)?
        .json()
        .await
        .map_err(|_| UNAUTH)?;
    let id = sqlx::query_scalar(
        "INSERT INTO users(name,github_login,github_user_id,avatar) VALUES($1,$1,$2,$3)
             ON CONFLICT(github_user_id) DO UPDATE SET
             name=$1,github_login=$1,avatar=$3,updated_at=now() RETURNING id",
    )
    .bind(profile.login)
    .bind(profile.id)
    .bind(profile.avatar_url)
    .fetch_one(&a.db)
    .await?;
    Ok(signed_in(
        &a,
        jar.remove(Cookie::build("oauth_state").path("/").build()),
        id,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[tokio::test]
    async fn dev_login_is_absent_when_disabled() {
        let db = PgPool::connect_lazy("postgres://localhost/makria").unwrap();
        let app = App {
            db,
            config: Arc::new(Config {
                database_url: String::new(),
                bind_addr: "127.0.0.1:8080".parse().unwrap(),
                studio_url: "https://example.test".into(),
                github: Some(("client".into(), "secret".into())),
                session_secret: "s".repeat(40),
                dev_login: false,
                runner_secret: None,
            }),
            key: Key::from(&[1; 64]),
            wake: tokio::sync::broadcast::channel(1).0,
        };
        let routes = routes(false).with_state(app);
        for (path, status) in [
            ("/dev/login?user=alice", 404),
            ("/auth/github", 303),
            ("/auth/github/callback?code=abc&state=invalid", 403),
            ("/api/v1/session", 401),
        ] {
            let response = routes
                .clone()
                .oneshot(Request::get(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), status);
            if status == 303 {
                assert!(
                    response.headers()["location"]
                        .to_str()
                        .unwrap()
                        .starts_with("https://github.com/login/oauth/authorize?")
                );
                assert!(
                    response.headers()["set-cookie"]
                        .to_str()
                        .unwrap()
                        .contains("Secure")
                );
            }
        }
    }
}
