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
        .route("/auth/desktop/token", post(desktop_token))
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
        let session = field()?.parse().map_err(|_| UNAUTH)?;
        let human = Self {
            user,
            csrf,
            expires,
            session,
        };
        human.live(&a.db).await?;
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
        Ok(human)
    }
}

impl Human {
    /// Sign-out deletes the row, so a copied cookie stops working with it.
    pub async fn live(&self, db: &PgPool) -> ResultApi<()> {
        if self.expires <= Utc::now().timestamp() {
            return Err(UNAUTH);
        }
        sqlx::query("SELECT FROM sessions WHERE id=$1 AND user_id=$2 AND expires_at>now()")
            .bind(self.session)
            .bind(self.user)
            .fetch_optional(db)
            .await?
            .ok_or(UNAUTH)?;
        Ok(())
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

async fn signed_in(a: &App, jar: SignedCookieJar, id: Uuid) -> ResultApi<Response> {
    sqlx::query("DELETE FROM sessions WHERE expires_at<=now()")
        .execute(&a.db)
        .await?;
    let expires = Utc::now().timestamp() + 43200;
    let session: Uuid = sqlx::query_scalar(
        "INSERT INTO sessions(user_id,expires_at) VALUES($1,to_timestamp($2)) RETURNING id",
    )
    .bind(id)
    .bind(expires as f64)
    .fetch_one(&a.db)
    .await?;
    let csrf = Uuid::new_v4();
    Ok((
        jar.add(cookie(
            a,
            "studio",
            format!("{id}.{csrf}.{expires}.{session}"),
        )),
        [("x-csrf-token", csrf.to_string())],
        Redirect::to("/"),
    )
        .into_response())
}

async fn session(State(a): State<App>, h: Human) -> ResultApi {
    let name: String = sqlx::query_scalar("SELECT name FROM users WHERE id=$1")
        .bind(h.user)
        .fetch_one(&a.db)
        .await?;
    Ok(Json(
        json!({"user_id":h.user,"name":name,"csrf_token":h.csrf}),
    ))
}

async fn logout(
    State(a): State<App>,
    h: Human,
    jar: SignedCookieJar,
) -> ResultApi<impl IntoResponse> {
    sqlx::query("DELETE FROM sessions WHERE id=$1")
        .bind(h.session)
        .execute(&a.db)
        .await?;
    Ok((
        jar.remove(Cookie::build("studio").path("/").build()),
        StatusCode::NO_CONTENT,
    ))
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
    signed_in(&a, jar, id).await
}

type Github = BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet>;
fn github(a: &App) -> ResultApi<Github> {
    let (id, secret) = a.config.github.clone().ok_or(MISSING)?;
    let web = &a.config.github_web;
    Ok(BasicClient::new(ClientId::new(id))
        .set_client_secret(ClientSecret::new(secret))
        .set_auth_uri(AuthUrl::new(format!("{web}/login/oauth/authorize")).map_err(|_| INTERNAL)?)
        .set_token_uri(
            TokenUrl::new(format!("{web}/login/oauth/access_token")).map_err(|_| INTERNAL)?,
        )
        .set_redirect_uri(
            RedirectUrl::new(format!("{}/auth/github/callback", a.config.studio_url))
                .map_err(|_| INTERNAL)?,
        ))
}

/// Present when AGE desktop opened the browser. The result returns to a loopback
/// port on the same computer and is useless without the verifier AGE kept.
#[derive(Deserialize)]
struct Desktop {
    port: Option<u16>,
    challenge: Option<String>,
}

impl Desktop {
    fn target(self) -> ResultApi<Option<(u16, String)>> {
        match (self.port, self.challenge) {
            (None, None) => Ok(None),
            (Some(port), Some(challenge))
                if port >= 1024
                    && challenge.len() == 64
                    && challenge.bytes().all(|b| b.is_ascii_hexdigit()) =>
            {
                Ok(Some((port, challenge.to_lowercase())))
            }
            _ => Err(INVALID),
        }
    }
}

async fn login(
    State(a): State<App>,
    jar: SignedCookieJar,
    Query(q): Query<Desktop>,
) -> ResultApi<Response> {
    let desktop = q.target()?;
    let (url, state) = github(&a)?.authorize_url(CsrfToken::new_random).url();
    let mut value = format!("{}.{}", state.secret(), Utc::now().timestamp() + 600);
    if let Some((port, challenge)) = desktop {
        value += &format!(".{port}.{challenge}");
    }
    Ok((
        jar.add(cookie(&a, "oauth_state", value)),
        Redirect::to(url.as_str()),
    )
        .into_response())
}

#[derive(Deserialize)]
struct Callback {
    code: Option<String>,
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
    let saved: Vec<_> = saved.value().split('.').collect();
    let (state, until, desktop) = match saved[..] {
        [state, until] => (state, until, None),
        [state, until, port, challenge] => (state, until, Some((port, challenge))),
        _ => return Err(DENIED),
    };
    if q.state != state || until.parse::<i64>().unwrap_or_default() <= Utc::now().timestamp() {
        return Err(DENIED);
    }
    let jar = jar.remove(Cookie::build("oauth_state").path("/").build());
    let id = identify(&a, q.code).await;
    let Some((port, challenge)) = desktop else {
        return signed_in(&a, jar, id?).await;
    };
    // The loopback address is fixed. Only its port came from the browser.
    let back = |key: &str, value: &str| {
        let to = format!("http://127.0.0.1:{port}/age?state={challenge}&{key}={value}");
        (jar, Redirect::to(&to)).into_response()
    };
    let code = match id {
        Ok(id) => desktop_code(&a, id, challenge).await,
        Err(e) => Err(e),
    };
    Ok(match code {
        Ok(code) => back("code", &code),
        Err(e) => back("error", e.1),
    })
}

async fn desktop_code(a: &App, id: Uuid, challenge: &str) -> ResultApi<String> {
    let code = token();
    sqlx::query("DELETE FROM desktop_logins WHERE expires_at<=now()")
        .execute(&a.db)
        .await?;
    sqlx::query(
        "INSERT INTO desktop_logins(code_hash,challenge,user_id) VALUES($1,decode($2,'hex'),$3)",
    )
    .bind(hash(&code))
    .bind(challenge)
    .bind(id)
    .execute(&a.db)
    .await?;
    Ok(code)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exchange {
    code: String,
    verifier: String,
}

async fn desktop_token(
    State(a): State<App>,
    jar: SignedCookieJar,
    Json(b): Json<Exchange>,
) -> ResultApi<Response> {
    // A code is spent by its first use, including one with the wrong verifier.
    let (challenge, id, fresh): (Vec<u8>, Uuid, bool) = sqlx::query_as(
        "DELETE FROM desktop_logins WHERE code_hash=$1 RETURNING challenge,user_id,expires_at>now()",
    )
    .bind(hash(&b.code))
    .fetch_optional(&a.db)
    .await?
    .ok_or(UNAUTH)?;
    if !fresh || challenge != hash(&b.verifier) {
        return Err(UNAUTH);
    }
    signed_in(&a, jar, id).await
}

/// Exchange GitHub's code for a profile. The GitHub token is dropped here.
async fn identify(a: &App, code: Option<String>) -> ResultApi<Uuid> {
    let code = code.ok_or(DENIED)?;
    let http = reqwest::Client::builder()
        .user_agent("makria-studio")
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|_| INTERNAL)?;
    let token = github(a)?
        .exchange_code(AuthorizationCode::new(code))
        .request_async(&http)
        .await
        .map_err(|_| UNAUTH)?;
    let profile: Profile = http
        .get(format!("{}/user", a.config.github_api))
        .bearer_auth(token.access_token().secret())
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|_| UNAUTH)?
        .json()
        .await
        .map_err(|_| UNAUTH)?;
    Ok(sqlx::query_scalar(
        "INSERT INTO users(name,github_login,github_user_id,avatar) VALUES($1,$1,$2,$3)
             ON CONFLICT(github_user_id) DO UPDATE SET
             name=$1,github_login=$1,avatar=$3,updated_at=now() RETURNING id",
    )
    .bind(profile.login)
    .bind(profile.id)
    .bind(profile.avatar_url)
    .fetch_one(&a.db)
    .await?)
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
                github_web: GITHUB_WEB.into(),
                github_api: GITHUB_API.into(),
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
            ("/auth/github?port=5000", 400),
            ("/auth/github?port=80&challenge=00", 400),
            ("/auth/github?port=5000&challenge=evil.example", 400),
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
