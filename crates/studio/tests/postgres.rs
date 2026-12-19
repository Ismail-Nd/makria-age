use contracts::{RunAssignment, RunEvent, RunEventRecord};
use reqwest::{Client, RequestBuilder, StatusCode};
use serde_json::{Value, json};
use sqlx::postgres::PgPoolOptions;
use studio::Config;
use uuid::Uuid;

struct Session {
    http: Client,
    root: String,
    cookie: String,
    csrf: String,
}
impl Session {
    async fn login(http: &Client, root: &str, user: &str) -> Self {
        let res = http
            .get(format!("{root}/dev/login?user={user}"))
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), 303);
        let headers = res.headers();
        Self {
            http: http.clone(),
            root: format!("{root}/api/v1"),
            cookie: headers["set-cookie"]
                .to_str()
                .unwrap()
                .split(';')
                .next()
                .unwrap()
                .to_owned(),
            csrf: headers["x-csrf-token"].to_str().unwrap().to_owned(),
        }
    }
    fn req(&self, method: &str, path: &str) -> RequestBuilder {
        self.http
            .request(method.parse().unwrap(), format!("{}{path}", self.root))
            .header("cookie", &self.cookie)
            .header("x-csrf-token", &self.csrf)
    }
    async fn get(&self, path: &str) -> Value {
        ok(self.req("GET", path)).await
    }
    async fn post(&self, path: &str, b: Value) -> Value {
        ok(self.req("POST", path).json(&b)).await
    }
}
async fn ok(req: RequestBuilder) -> Value {
    let res = req.send().await.unwrap();
    let url = res.url().to_string();
    let status = res.status();
    let body = res.text().await.unwrap();
    assert!(status.is_success(), "{url}: {status} {body}");
    serde_json::from_str(&body).unwrap()
}
async fn status(req: RequestBuilder, expected: u16) {
    let res = req.send().await.unwrap();
    assert_eq!(res.status(), expected, "{}", res.url());
}
fn id(v: &Value) -> &str {
    v["id"].as_str().unwrap()
}

struct Fixture {
    http: Client,
    root: String,
    pool: sqlx::PgPool,
    admin: sqlx::PgPool,
    server: tokio::task::JoinHandle<()>,
    schema: String,
}
impl Fixture {
    async fn start() -> Option<Self> {
        let Ok(url) = std::env::var("DATABASE_URL") else {
            eprintln!("SKIP Postgres integration: DATABASE_URL is unset, no Postgres available");
            return None;
        };
        // A private schema keeps the queue and membership fixtures independent of local data.
        let admin = sqlx::PgPool::connect(&url).await.unwrap();
        let schema = format!("test_{}", Uuid::new_v4().simple());
        sqlx::query(&format!("CREATE SCHEMA {schema}"))
            .execute(&admin)
            .await
            .unwrap();
        let set = format!("SET search_path TO {schema}");
        let pool = PgPoolOptions::new()
            .after_connect(move |conn, _| {
                let set = set.clone();
                Box::pin(async move {
                    sqlx::query(&set).execute(conn).await?;
                    Ok(())
                })
            })
            .connect(&url)
            .await
            .unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let root = format!("http://{addr}");
        let config = Config {
            database_url: url,
            bind_addr: addr,
            studio_url: root.clone(),
            session_secret: "s".repeat(40),
            github: None,
            runner_secret: Some("worker".into()),
            dev_login: true,
        };
        let router = studio::router(pool.clone(), config).await.unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(8))
            .build()
            .unwrap();
        Some(Self {
            http,
            root,
            pool,
            admin,
            server,
            schema,
        })
    }
    async fn finish(self) {
        let Self {
            server,
            pool,
            admin,
            schema,
            ..
        } = self;
        server.abort();
        pool.close().await;
        sqlx::query(&format!("DROP SCHEMA {schema} CASCADE"))
            .execute(&admin)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn tenant_isolation() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    let root = &fixture.root;
    let http = &fixture.http;
    let alice = Session::login(http, root, "alice").await;
    let bob = Session::login(http, root, "bob").await;
    alice.post("/projects", json!({"name":"A"})).await;
    let other = bob.post("/projects", json!({"name":"B"})).await;
    let other_path = format!("/projects/{}", id(&other));
    let hidden = bob
        .post(&format!("{other_path}/tasks"), json!({"title":"Secret"}))
        .await;
    for suffix in [
        "",
        "/members",
        "/roles",
        "/agents",
        "/tasks",
        "/artifacts",
        "/search?q=secret",
        "/events",
        "/stream",
    ] {
        status(alice.req("GET", &format!("{other_path}{suffix}")), 404).await;
    }
    status(alice.req("GET", &format!("/tasks/{}", id(&hidden))), 404).await;
    assert_eq!(alice.get("/projects").await.as_array().unwrap().len(), 1);

    let doc = bob
        .post(
            &format!("{other_path}/artifacts"),
            json!({"title":"Secrets","key":"A1","artifact_type":"adr","content_md":"Secret"}),
        )
        .await;
    let versions = format!("/artifacts/{}/versions", id(&doc));
    status(alice.req("GET", &versions), 404).await;
    status(alice.req("POST", &format!("{versions}/1/approve")), 404).await;
    let agent = bob
        .post(&format!("{other_path}/agents"), json!({"handle":"scout"}))
        .await;
    let task = bob
        .post(
            &format!("{other_path}/tasks"),
            json!({"title":"Scout","assignee_agent_id":agent["id"]}),
        )
        .await;
    let run = bob
        .post(&format!("/tasks/{}/runs", id(&task)), json!({}))
        .await;
    status(alice.req("GET", &format!("/runs/{}", id(&run))), 404).await;
    status(
        http.get(format!("{root}/runs/{}", id(&run)))
            .header("cookie", &alice.cookie),
        404,
    )
    .await;
    fixture.finish().await;
}

#[tokio::test]
async fn studio_workflow() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    let http = fixture.http.clone();
    let root = fixture.root.clone();
    let pool = fixture.pool.clone();
    let alice = Session::login(&http, &root, "alice").await;
    let bob = Session::login(&http, &root, "bob").await;
    status(
        http.post(format!("{root}/api/v1/projects"))
            .header("cookie", &alice.cookie)
            .json(&json!({"name":"CSRF"})),
        403,
    )
    .await;
    let proj = alice.post("/projects", json!({"name":"Moon Harbor"})).await;
    let pid = id(&proj);
    let p = format!("/projects/{pid}");
    let other = bob.post("/projects", json!({"name":"Private"})).await;
    let other_path = format!("/projects/{}", id(&other));
    let hidden = bob
        .post(&format!("{other_path}/tasks"), json!({"title":"Secret"}))
        .await;
    let role = alice
        .post(
            &format!("{p}/roles"),
            json!({"name":"Reviewer","permissions":["artifact.approve:world"]}),
        )
        .await;
    let invitation = alice
        .post(
            &format!("{p}/invitations"),
            json!({"role_ids":[role["id"]]}),
        )
        .await;
    let accept = format!(
        "/invitations/{}/accept",
        invitation["token"].as_str().unwrap()
    );
    bob.post(&accept, json!({})).await;
    status(bob.req("POST", &accept), 404).await;
    let repo_path = format!("{p}/repository");
    let link = json!({"expected":null, "game_repo":"studio/harbor"});
    status(bob.req("PATCH", &repo_path).json(&link), 403).await;
    for bad in [
        "/private/folder",
        "https://secret@github.com/org/repo",
        "user/..",
        "org/repo/extra",
    ] {
        status(
            alice
                .req("PATCH", &repo_path)
                .json(&json!({"expected":null,"game_repo":bad})),
            400,
        )
        .await;
    }
    ok(alice.req("PATCH", &repo_path).json(&link)).await;
    status(alice.req("PATCH", &repo_path).json(&link), 409).await;
    let snapshot = bob.get(&format!("{p}/desk")).await;
    assert_eq!(snapshot["game_repo"], "studio/harbor");
    assert!(
        snapshot["activity"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "project.repository_changed")
    );
    ok(alice
        .req("PATCH", &repo_path)
        .json(&json!({"expected":"studio/harbor","game_repo":null})))
    .await;
    assert!(bob.get(&p).await["game_repo"].is_null());
    let tasks = format!("{p}/tasks");
    status(
        bob.req("POST", &tasks).json(&json!({"title":"Forbidden"})),
        403,
    )
    .await;
    let agent = alice
        .post(
            &format!("{p}/agents"),
            json!({"handle":"tide","artifact_types_writable":["world"]}),
        )
        .await;
    let t = alice
        .post(
            &tasks,
            json!({"title":"Plan coast","assignee_agent_id":agent["id"]}),
        )
        .await;
    let d = alice.post(&tasks, json!({"title":"Plan water"})).await;
    let e = alice.post(&tasks, json!({"title":"Plan moon"})).await;
    for (from, to) in [(&t, &d), (&d, &e)] {
        alice
            .post(
                &format!("/tasks/{}/dependencies", id(from)),
                json!({"depends_on_task_id":to["id"]}),
            )
            .await;
    }
    let feed = format!("{p}/events");
    let before = alice.get(&feed).await;
    for dep in [&t, &hidden] {
        status(
            alice
                .req("POST", &format!("/tasks/{}/dependencies", id(&e)))
                .json(&json!({"depends_on_task_id":dep["id"]})),
            409,
        )
        .await;
    }
    assert_eq!(before, alice.get(&feed).await);
    let r = alice
        .post(&format!("/tasks/{}/runs", id(&t)), json!({}))
        .await;
    let api = format!("{root}/api/agent/v1/runs");
    let claim = || http.post(format!("{api}/claim")).bearer_auth("worker");
    status(http.post(format!("{api}/claim")).bearer_auth("wrong"), 401).await;
    let assignment: RunAssignment = serde_json::from_value(ok(claim()).await).unwrap();
    assert_eq!(assignment.run_id.to_string(), id(&r));
    status(claim(), 204).await;
    let call = |path: &str| {
        http.post(format!("{api}/{}/{path}", id(&r)))
            .bearer_auth(&assignment.run_token)
    };
    status(
        http.post(format!("{api}/{}/events", Uuid::new_v4()))
            .bearer_auth(&assignment.run_token)
            .json(&json!([])),
        401,
    )
    .await;
    let records = [RunEventRecord {
        run_id: assignment.run_id,
        seq: 1,
        at: chrono::Utc::now(),
        event: RunEvent::AssistantText {
            text: "Drawing coast".into(),
        },
    }];
    assert_eq!(ok(call("events").json(&records)).await["accepted"], 1);
    assert_eq!(ok(call("events").json(&records)).await["accepted"], 0);
    let proposal = |kind: &str| {
        call("tools/propose_artifact_version").header("idempotency-key","first").json(&json!({"new_artifact":{"artifact_type":kind,"key":"W1","title":"Shoreline"},
        "content_md":"Basalt cliffs <script>danger()</script>","rationale":"Coast task","status":"approved"}))
    };
    status(proposal("note"), 403).await;
    assert_eq!(alice.get(&format!("{p}/artifacts")).await, json!([]));
    let v = ok(proposal("world")).await;
    assert_eq!(v["status"], "proposed");
    assert_eq!(ok(proposal("world")).await, v);
    status(proposal("note"), 409).await;
    let artifact = v["artifact_id"].as_str().unwrap();
    let versions = format!("/artifacts/{artifact}/versions");
    let desk = alice.get(&format!("{p}/desk")).await;
    assert_eq!(desk["docs"][0]["status"], "proposed");
    assert_eq!(desk["docs"][0]["agentOwner"], desk["member"]);
    assert_ne!(
        bob.get(&format!("{p}/desk")).await["member"],
        desk["member"]
    );
    assert_eq!(desk["runs"][0]["id"], r["id"]);
    assert!(desk["runs"][0].get("token_hash").is_none());
    assert!(
        desk["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| !t["dependencies"].as_array().unwrap().is_empty())
    );
    status(alice.req("GET", &format!("{other_path}/desk")), 404).await;
    for path in ["/", "/login", "/static/studio.js"] {
        status(http.get(format!("{root}{path}")), 404).await;
    }
    let approve = format!("{versions}/1/approve");
    status(alice.req("POST", &approve), 403).await;
    assert_eq!(bob.post(&approve, json!({})).await["status"], "approved");
    assert_eq!(
        ok(call("tools/read_artifact").json(&json!({"artifact_id":artifact}))).await,
        v_with_status(v, "approved")
    );
    let hits =
        ok(call("tools/search_knowledge").json(&json!({"query":"basalt","types":["world"]}))).await;
    assert_eq!(hits.as_array().unwrap().len(), 1);
    let mut reply = Value::Null;
    for _ in 0..contracts::MESSAGE_MAX_HOPS {
        let m = ok(call("tools/post_message")
            .json(&json!({"type":"answer","body":"Tides","to_agent":"tide","in_reply_to":reply})))
        .await;
        reply = m["id"].clone();
    }
    status(
        call("tools/post_message")
            .json(&json!({"type":"answer","body":"More","to_agent":"tide","in_reply_to":reply})),
        409,
    )
    .await;
    status(
        call("tools/post_message").json(&json!({"type":"answer","body":"","to_agent":"tide"})),
        400,
    )
    .await;
    ok(call("tools/ask_owner").json(&json!({"question":"Where?"}))).await;
    alice
        .post(
            &format!("/runs/{}/answer", id(&r)),
            json!({"answer":"North"}),
        )
        .await;
    let answer = ok(http
        .get(format!("{api}/{}/answer", id(&r)))
        .bearer_auth(&assignment.run_token))
    .await;
    assert_eq!(answer["answer"], "North");
    assert_eq!(
        ok(call("complete").json(&json!({"success":true}))).await["status"],
        "submitted"
    );
    status(call("events").json(&records), 401).await;
    assert!(
        alice
            .get(&format!("/runs/{}", id(&r)))
            .await
            .get("token_hash")
            .is_none()
    );
    let page = alice.get(&format!("{feed}?limit=1")).await;
    let cursor = page["next_cursor"].as_i64().unwrap();
    let next = alice.get(&format!("{feed}?cursor={cursor}")).await;
    let expected = next["events"][0]["id"].as_i64().unwrap();
    let mut stream = alice
        .req("GET", &format!("{p}/stream"))
        .header("last-event-id", cursor)
        .send()
        .await
        .unwrap();
    assert_eq!(stream.status(), StatusCode::OK);
    let chunk = stream.chunk().await.unwrap().unwrap();
    assert!(String::from_utf8_lossy(&chunk).contains(&format!("id: {expected}\n")));
    drop(stream);
    let mut live = alice
        .req("GET", &format!("{p}/stream?cursor={}", next["next_cursor"]))
        .send()
        .await
        .unwrap();
    let changed = ok(alice
        .req("PATCH", &format!("/tasks/{}", id(&d)))
        .json(&json!({"status":"done"})))
    .await;
    assert_eq!(changed["status"], "done");
    let live_chunk = live.chunk().await.unwrap().unwrap();
    assert!(String::from_utf8_lossy(&live_chunk).contains("event: task.completed"));
    drop(live);
    alice
        .post(
            &versions,
            json!({"content_md":"Cliffs revised","status":"draft"}),
        )
        .await;
    alice
        .post(&format!("{versions}/2/propose"), json!({}))
        .await;
    bob.post(&format!("{versions}/2/approve"), json!({})).await;
    assert_eq!(
        alice.get(&format!("{versions}/1")).await["status"],
        "superseded"
    );
    alice.post(&versions, json!({"content_md":"Sand"})).await;
    assert_eq!(
        bob.post(&format!("{versions}/3/reject"), json!({})).await["status"],
        "rejected"
    );
    for sql in [
        "DELETE FROM events",
        "UPDATE artifact_versions SET content_md='tamper'",
        "DELETE FROM artifact_versions",
    ] {
        assert!(sqlx::query(sql).execute(&pool).await.is_err());
    }
    let second = alice
        .post(&format!("/tasks/{}/runs", id(&t)), json!({}))
        .await;
    let expired: RunAssignment = serde_json::from_value(ok(claim()).await).unwrap();
    sqlx::query("UPDATE agent_runs SET lease_expires_at=now()-interval '1 second' WHERE id=$1")
        .bind(expired.run_id)
        .execute(&pool)
        .await
        .unwrap();
    status(
        http.post(format!("{api}/{}/events", id(&second)))
            .bearer_auth(expired.run_token)
            .json(&json!([])),
        401,
    )
    .await;
    status(claim(), 204).await;
    assert_eq!(
        alice.get(&format!("/runs/{}", id(&second))).await["status"],
        "failed"
    );
    fixture.finish().await;
}
fn v_with_status(mut v: Value, status: &str) -> Value {
    v["status"] = json!(status);
    v
}

#[tokio::test]
async fn concurrent_dependencies_and_crud() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    let owner = Session::login(&fixture.http, &fixture.root, "director").await;
    let project = owner.post("/projects", json!({"name":"Race"})).await;
    let base = format!("/projects/{}", id(&project));
    let role = owner
        .post(&format!("{base}/roles"), json!({"name":"Test"}))
        .await;
    let role_url = format!("{base}/roles/{}", id(&role));
    ok(owner
        .req("PATCH", &role_url)
        .json(&json!({"permissions":["task.create"]})))
    .await;
    assert_eq!(
        owner.get(&role_url).await["permissions"],
        json!(["task.create"])
    );
    ok(owner.req("DELETE", &role_url)).await;
    status(owner.req("GET", &role_url), 404).await;

    let tasks = format!("{base}/tasks");
    let first = owner.post(&tasks, json!({"title":"First"})).await;
    let second = owner.post(&tasks, json!({"title":"Second"})).await;
    let path = |t: &Value| format!("/tasks/{}", id(t));
    let edge = |a: &Value, b: &Value| {
        owner
            .req("POST", &format!("{}/dependencies", path(a)))
            .json(&json!({"depends_on_task_id":b["id"]}))
            .send()
    };
    let (left, right) = tokio::join!(edge(&first, &second), edge(&second, &first));
    let (from, to) = match (
        left.unwrap().status().as_u16(),
        right.unwrap().status().as_u16(),
    ) {
        (200, 409) => (&first, &second),
        (409, 200) => (&second, &first),
        pair => panic!("Expected exactly one edge, got {pair:?}"),
    };
    assert_eq!(
        owner.get(&path(from)).await["dependencies"],
        json!([to["id"]])
    );
    ok(owner.req("DELETE", &format!("{}/dependencies/{}", path(from), id(to)))).await;
    let self_id = owner.get(&format!("{base}/members")).await[0]["id"].clone();
    let task = ok(owner
        .req("PATCH", &path(from))
        .json(&json!({"assignee_member_id":self_id})))
    .await;
    assert_eq!(task["assignee_member_id"], self_id);
    ok(owner.req("DELETE", &path(from))).await;
    status(owner.req("GET", &path(from)), 404).await;
    fixture.finish().await;
}

#[tokio::test]
async fn desktop_readiness() {
    let Some(fixture) = Fixture::start().await else {
        return;
    };
    let url = format!("{}/api/v1/ready", fixture.root);
    let res = fixture.http.get(&url).send().await.unwrap();
    assert_eq!(res.status(), 200);
    assert_eq!(
        res.json::<Value>().await.unwrap(),
        json!({"service":"makria-studio","protocol":1})
    );
    fixture.pool.close().await;
    assert_eq!(fixture.http.get(&url).send().await.unwrap().status(), 503);
    fixture.finish().await;
}
