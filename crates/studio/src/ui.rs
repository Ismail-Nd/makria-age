use super::*;
use askama::Template;
use axum::response::{Html, Redirect};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/", get(home))
        .route("/login", get(login))
        .route("/projects/{id}", get(dashboard))
        .route("/projects/{id}/{page}", get(section))
        .route("/projects/{id}/pulse", get(pulse))
        .route("/runs/{id}", get(timeline))
        .route(
            "/static/htmx.min.js",
            get(async || script(include_str!("../static/htmx.min.js"))),
        )
        .route(
            "/static/studio.js",
            get(async || script(include_str!("../static/studio.js"))),
        )
        .route(
            "/static/studio.css",
            get(async || {
                (
                    [("content-type", "text/css")],
                    include_str!("../static/studio.css"),
                )
            }),
        )
}

fn script(s: &'static str) -> impl IntoResponse {
    ([("content-type", "text/javascript")], s)
}

fn render(t: impl Template) -> ResultApi<Response> {
    Ok(Html(t.render().map_err(|_| INTERNAL)?).into_response())
}

#[derive(Template)]
#[template(path = "login.html")]
struct Login {
    dev: bool,
    github: bool,
}

async fn login(State(a): State<App>) -> ResultApi<Response> {
    render(Login {
        dev: a.config.dev_login,
        github: a.config.github.is_some(),
    })
}

#[derive(Template)]
#[template(path = "home.html")]
struct Home {
    csrf: Uuid,
    projects: Vec<(Uuid, String, String, i64)>,
}

async fn home(State(a): State<App>, h: Result<Human, Error>) -> ResultApi<Response> {
    let Ok(h) = h else {
        return Ok(Redirect::to("/login").into_response());
    };
    let projects = sqlx::query_as(
        "SELECT p.id,p.name,p.description,(SELECT count(*) FROM artifact_versions WHERE
             project_id=p.id AND status='proposed')
             FROM projects p JOIN project_members m ON m.project_id=p.id WHERE m.user_id=$1 AND
             m.status='active' ORDER BY p.name",
    )
    .bind(h.user)
    .fetch_all(&a.db)
    .await?;
    render(Home {
        csrf: h.csrf,
        projects,
    })
}

#[derive(sqlx::FromRow)]
struct Activity {
    id: i64,
    actor: String,
    kind: String,
    action: String,
    detail: String,
    stamp: String,
    entity_type: String,
    entity_id: Uuid,
}

#[derive(Template)]
#[template(path = "activity.html")]
struct Pulse {
    items: Vec<Activity>,
}

async fn recent(p: &mut Project) -> ResultApi<Vec<Activity>> {
    Ok(sqlx::query_as(
            "SELECT e.id,coalesce(a.handle,u.name,'Studio') actor,e.actor_type
             kind,replace(e.type,'.',' ') AS action,
             coalesce(e.payload->>'title',e.payload->>'name',e.payload->>'handle',e.payload->>'question',e.payload->'message'->>'body',
             e.payload->>'status',left(e.entity_id::text,8)) AS detail,
             to_char(e.occurred_at AT TIME ZONE 'UTC','DD Mon · HH24:MI') AS
             stamp,e.entity_type,e.entity_id
             FROM events e LEFT JOIN agents a ON e.actor_type='agent' AND a.id=e.actor_id
             LEFT JOIN project_members m ON e.actor_type='member' AND m.id=e.actor_id LEFT JOIN users
             u ON u.id=m.user_id
             WHERE e.project_id=$1 ORDER BY e.id DESC LIMIT 60",
        ).bind(p.id).fetch_all(&mut *p.tx).await?)
}

async fn pulse(State(a): State<App>, h: Human, Path(id): Path<Uuid>) -> ResultApi<Response> {
    let mut p = Project::open(&a.db, id, h, false).await?;
    render(Pulse {
        items: recent(&mut p).await?,
    })
}

#[derive(sqlx::FromRow)]
struct Task {
    id: Uuid,
    key: String,
    title: String,
    description: String,
    status: String,
    assignee: String,
    can_run: bool,
    dependencies: Vec<String>,
}

#[derive(sqlx::FromRow)]
struct Doc {
    id: Uuid,
    key: String,
    title: String,
    kind: String,
    version: i32,
    status: String,
    author: String,
    body: String,
    reason: String,
    can_approve: bool,
    can_reject: bool,
}

#[derive(sqlx::FromRow)]
struct Run {
    id: Uuid,
    title: String,
    handle: String,
    status: String,
    question: String,
    summary: String,
    owner: bool,
}

#[derive(Template)]
#[template(path = "studio.html")]
struct Studio {
    member_id: Uuid,
    csrf: Uuid,
    pid: Uuid,
    name: String,
    page: String,
    heading: String,
    cursor: i64,
    items: Vec<Activity>,
    tasks: Vec<Task>,
    docs: Vec<Doc>,
    runs: Vec<Run>,
    steps: Vec<(i64, String, String)>,
    agents: Vec<(Uuid, String, String)>,
    roles: Vec<(Uuid, String)>,
    members: Vec<(Uuid, String)>,
    pending: i64,
    open: i64,
    query: String,
    can_create: bool,
    can_write: bool,
    can_agent: bool,
}

async fn dashboard(State(a): State<App>, h: Human, Path(id): Path<Uuid>) -> ResultApi<Response> {
    let p = Project::open(&a.db, id, h, false).await?;
    page(p, h, "overview", "Production desk", None, String::new()).await
}

#[derive(Deserialize, Default)]
struct Filter {
    #[serde(default)]
    q: String,
}

async fn section(
    State(a): State<App>,
    h: Human,
    Path((id, section)): Path<(Uuid, String)>,
    Query(filter): Query<Filter>,
) -> ResultApi<Response> {
    let heading = match section.as_str() {
        "tasks" => "Task board",
        "knowledge" => "Knowledge",
        "activity" => "Activity",
        _ => return Err(MISSING),
    };
    let p = Project::open(&a.db, id, h, false).await?;
    page(p, h, &section, heading, None, filter.q).await
}

async fn timeline(State(a): State<App>, h: Human, Path(id): Path<Uuid>) -> ResultApi<Response> {
    let p = gateway::access(&a, h, id, false).await?;
    page(p, h, "timeline", "Run timeline", Some(id), String::new()).await
}

async fn page(
    mut p: Project,
    h: Human,
    section: &str,
    heading: &str,
    run: Option<Uuid>,
    query: String,
) -> ResultApi<Response> {
    let pid = p.id;
    let (name, pending, open) = sqlx::query_as(
        "SELECT name,
             (SELECT count(*) FROM artifact_versions WHERE project_id=$1 AND status='proposed'),
             (SELECT count(*) FROM tasks WHERE project_id=$1 AND status NOT IN ('done','cancelled'))
             FROM projects WHERE id=$1",
    )
    .bind(pid)
    .fetch_one(&mut *p.tx)
    .await?;
    let mut view = Studio {
        member_id: p.member,
        pid,
        name,
        csrf: h.csrf,
        page: section.into(),
        heading: heading.into(),
        cursor: 0,
        pending,
        open,
        query,
        items: vec![],
        tasks: vec![],
        docs: vec![],
        runs: vec![],
        steps: vec![],
        agents: vec![],
        members: vec![],
        roles: vec![],
        can_create: p.require(perm::TASK_CREATE).is_ok(),
        can_write: p.require(perm::ARTIFACT_PROPOSE).is_ok(),
        can_agent: p.require(perm::AGENT_CONFIGURE_OWN).is_ok(),
    };
    if matches!(section, "activity" | "overview") {
        view.items = recent(&mut p).await?;
        view.cursor = view.items.first().map_or(0, |e| e.id);
    }
    if matches!(section, "tasks" | "overview") {
        view.agents = sqlx::query_as(
            "SELECT a.id,a.handle,u.name FROM agents a JOIN project_members m ON
             m.id=a.owner_member_id
             JOIN users u ON u.id=m.user_id WHERE a.project_id=$1 ORDER BY a.handle",
        )
        .bind(pid)
        .fetch_all(&mut *p.tx)
        .await?;
    }
    if section == "overview" && p.require(perm::MEMBER_INVITE).is_ok() {
        view.roles = sqlx::query_as("SELECT id,name FROM roles WHERE project_id=$1 ORDER BY name")
            .bind(pid)
            .fetch_all(&mut *p.tx)
            .await?;
    }
    if section == "tasks" {
        view.members = sqlx::query_as(
            "SELECT m.id,u.name FROM project_members m JOIN users u ON u.id=m.user_id WHERE
             m.project_id=$1 AND m.status='active'",
        )
        .bind(pid)
        .fetch_all(&mut *p.tx)
        .await?;
        view.tasks=sqlx::query_as(
            "SELECT
             t.id,t.key,t.title,t.description,t.status,coalesce('@'||a.handle,u.name,'Unassigned')
             assignee,
             coalesce(a.owner_member_id=$2,false) can_run,ARRAY(SELECT b.key FROM task_dependencies d
             JOIN tasks b ON b.id=d.depends_on_task_id WHERE d.task_id=t.id) dependencies
             FROM tasks t LEFT JOIN agents a ON a.id=t.assignee_agent_id LEFT JOIN project_members m
             ON m.id=t.assignee_member_id
             LEFT JOIN users u ON u.id=m.user_id WHERE t.project_id=$1 ORDER BY t.priority
             DESC,t.created_at DESC",
        )
            .bind(pid).bind(p.member).fetch_all(&mut *p.tx).await?;
    }
    if matches!(section, "knowledge" | "overview") {
        let rights: Vec<String> = p
            .permissions
            .iter()
            .filter_map(|s| s.strip_prefix("artifact.approve:").map(String::from))
            .collect();
        view.docs=sqlx::query_as(
            "SELECT a.id,a.key,a.title,replace(a.type,'_',' ') kind,coalesce(v.version,0) AS version,
             coalesce(v.status,'empty') AS status,coalesce('@'||g.handle,u.name,'')
             author,coalesce(v.content_md,'') body,
             coalesce(v.rationale,'') reason,($2 OR a.type=ANY($3)) AND g.owner_member_id IS DISTINCT
             FROM $4 AS can_approve,
             ($2 OR a.type=ANY($3)) AS can_reject FROM artifacts a LEFT JOIN artifact_versions v ON
             v.artifact_id=a.id
             LEFT JOIN agents g ON g.id=v.author_agent_id LEFT JOIN project_members m ON
             m.id=v.author_member_id LEFT JOIN users u ON u.id=m.user_id
             WHERE a.project_id=$1 AND (NOT $5 OR v.status='proposed') AND ($6='' OR v.search @@
             websearch_to_tsquery('english',$6)
             OR to_tsvector('english',a.title) @@ websearch_to_tsquery('english',$6)) ORDER BY
             (v.status='proposed') DESC NULLS LAST,a.key,v.version DESC",
        )
            .bind(pid).bind(p.require("artifact.approve:*").is_ok()).bind(rights).bind(p.member).bind(section=="overview").bind(&view.query)
            .fetch_all(&mut *p.tx).await?;
    }
    if matches!(section, "overview" | "timeline") {
        view.runs=sqlx::query_as(
            "SELECT r.id,t.title,a.handle,r.status,coalesce(r.question,'')
             question,coalesce(r.summary,r.failure_reason,'') summary,
             a.owner_member_id=$3 AS owner FROM agent_runs r JOIN agents a ON a.id=r.agent_id JOIN
             tasks t ON t.id=r.task_id
             WHERE r.project_id=$1 AND ($2::uuid IS NULL OR r.id=$2) ORDER BY r.created_at DESC LIMIT
             12",
        )
            .bind(pid).bind(run).bind(p.member).fetch_all(&mut *p.tx).await?;
    }
    if let Some(r) = run {
        view.steps = sqlx::query_as(
            "SELECT seq,to_char(at AT TIME ZONE 'UTC','HH24:MI:SS'),jsonb_pretty(event) FROM
             run_events WHERE project_id=$1 AND run_id=$2 ORDER BY seq",
        )
        .bind(pid)
        .bind(r)
        .fetch_all(&mut *p.tx)
        .await?;
    }
    render(view)
}
