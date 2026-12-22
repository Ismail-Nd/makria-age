//! From an approved change to a merged pull request. The Studio never holds Git host
//! credentials: a member's own computer publishes and merges, and this module decides who may.
use super::*;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/changes", get(waiting))
        .route("/changes/{r}", get(change))
        .route("/changes/{r}/published", post(published))
        .route("/changes/{r}/checks", post(checked))
        .route("/changes/{r}/merged", post(merged))
}

/// The person behind a personal runner key. The shared secret names nobody, so it cannot be used.
async fn person(a: &App, headers: &HeaderMap, lock: bool) -> ResultApi<Project> {
    let (project, user): (Uuid, Uuid) = sqlx::query_as(
        "SELECT m.project_id,m.user_id FROM runner_keys k JOIN project_members m ON m.id=k.member_id
             WHERE k.token_hash=$1",
    )
    .bind(auth::hash(gateway::bearer(headers)?))
    .fetch_optional(&a.db)
    .await?
    .ok_or(UNAUTH)?;
    let mut tx = a.db.begin().await?;
    if lock {
        lock_project(&mut tx, project).await?;
    }
    Project::load(tx, project, user).await
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Publish,
    Integrate,
}

/// Why this change cannot go on. Everything is checked again at each step.
async fn ready(p: &mut Project, r: Uuid, step: Step) -> ResultApi<Value> {
    let v = published_or_approved(p, r, step).await?;
    let stop = |code| Err(Error(StatusCode::CONFLICT, code));
    if v["superseded"] == true {
        return stop("stale_review");
    }
    if v["outdated"] == true {
        return stop("stale_document");
    }
    Ok(v)
}

/// The same without what may have changed since. A merge that already happened stays true.
async fn published_or_approved(p: &mut Project, r: Uuid, step: Step) -> ResultApi<Value> {
    let v: Value = sqlx::query_scalar(&format!(
        "SELECT v||jsonb_build_object('diff',c.diff) FROM ({}) i(v) JOIN run_changes c
             ON c.run_id=(v->>'run_id')::uuid WHERE c.run_id=$2",
        item()
    ))
    .bind(p.id)
    .bind(r)
    .fetch_one(&mut *p.tx)
    .await?;
    allowed(p, &v, step)?;
    let stop = |code| Err(Error(StatusCode::CONFLICT, code));
    if v["status"] != "approved" {
        return stop("not_approved");
    }
    if step == Step::Integrate && v["pull_request"].is_null() {
        return stop("not_published");
    }
    if !v["merge_commit"].is_null() {
        return stop("already_merged");
    }
    Ok(v)
}

/// The owner's computer has the commit. Somebody else has to put it into the game.
fn allowed(p: &Project, v: &Value, step: Step) -> ResultApi<()> {
    let owner = v["owner"] == json!(p.member);
    match step {
        Step::Publish if owner => Ok(()),
        Step::Publish => Err(DENIED),
        Step::Integrate => {
            p.require(perm::PR_MERGE)?;
            if owner {
                return Err(Error(
                    StatusCode::FORBIDDEN,
                    "independent_reviewer_required",
                ));
            }
            Ok(())
        }
    }
}

/// A newer change or another repository replaced this one, or a document it was given changed.
pub const STALE: &str = "'superseded',c.repo IS DISTINCT FROM (SELECT game_repo FROM projects WHERE id=c.project_id)
        OR EXISTS(SELECT FROM run_changes n JOIN agent_runs nr ON nr.id=n.run_id
        WHERE nr.task_id=r.task_id AND n.created_at>c.created_at),
    'outdated',EXISTS(SELECT FROM run_sources s JOIN artifacts d ON d.id=s.ref_id JOIN artifact_versions v
        ON v.id=d.current_approved_version_id WHERE s.run_id=r.id AND s.how='given' AND s.kind='document'
        AND v.version<>s.version)";

const ITEM: &str = "SELECT jsonb_build_object('run_id',c.run_id,'status',c.status,'repo',c.repo,
    'branch',c.branch,'base_commit',c.base_commit,'head_commit',c.head_commit,
    'files',c.files,'task_key',t.key,'title',t.title,'agent',a.handle,'owner',a.owner_member_id,
    'reviewer',u.name,'pull_request',i.pull_request,'base_branch',i.base_branch,'merge_commit',i.merge_commit,$STALE)
    FROM run_changes c JOIN agent_runs r ON r.id=c.run_id
    JOIN tasks t ON t.id=r.task_id JOIN agents a ON a.id=r.agent_id
    LEFT JOIN integrations i ON i.run_id=c.run_id
    LEFT JOIN project_members m ON m.id=c.reviewer_member_id LEFT JOIN users u ON u.id=m.user_id
    WHERE c.project_id=$1";

fn item() -> String {
    ITEM.replace("$STALE", STALE)
}

/// Approved changes that this member could publish or integrate now.
async fn waiting(State(a): State<App>, headers: HeaderMap) -> ResultApi {
    let mut p = person(&a, &headers, false).await?;
    let all: Vec<Value> = sqlx::query_scalar(&format!(
        "{} AND c.status='approved' AND i.merge_commit IS NULL ORDER BY c.decided_at",
        item()
    ))
    .bind(p.id)
    .fetch_all(&mut *p.tx)
    .await?;
    let mut rows = vec![];
    for mut v in all {
        let step = if v["pull_request"].is_null() {
            Step::Publish
        } else {
            Step::Integrate
        };
        if allowed(&p, &v, step).is_ok() && v["superseded"] == false && v["outdated"] == false {
            v["step"] = json!(if step == Step::Publish {
                "publish"
            } else {
                "integrate"
            });
            rows.push(v);
        }
    }
    Ok(Json(json!(rows)))
}

async fn change(State(a): State<App>, headers: HeaderMap, Path(r): Path<Uuid>) -> ResultApi {
    let mut p = person(&a, &headers, false).await?;
    let owner: Uuid = sqlx::query_scalar(
        "SELECT g.owner_member_id FROM agent_runs r JOIN agents g ON g.id=r.agent_id
             WHERE r.project_id=$1 AND r.id=$2",
    )
    .bind(p.id)
    .bind(r)
    .fetch_one(&mut *p.tx)
    .await?;
    Ok(Json(if owner == p.member {
        ready(&mut p, r, Step::Publish).await?
    } else {
        // Marked when it is stale: its pull request may be merged but not recorded yet.
        published_or_approved(&mut p, r, Step::Integrate).await?
    }))
}

fn commit(s: &str) -> bool {
    matches!(s.len(), 40 | 64)
        && s.bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Published {
    pull_request: i32,
    base_branch: String,
    head_commit: String,
}

async fn published(
    State(a): State<App>,
    headers: HeaderMap,
    Path(r): Path<Uuid>,
    Json(b): Json<Published>,
) -> ResultApi {
    let mut p = person(&a, &headers, true).await?;
    let v = ready(&mut p, r, Step::Publish).await?;
    if b.pull_request < 1
        || b.base_branch.is_empty()
        || b.base_branch.len() > 200
        || b.base_branch.contains(char::is_control)
        || v["head_commit"] != b.head_commit
    {
        return Err(INVALID);
    }
    // Publishing again finds the same pull request.
    if !v["pull_request"].is_null() {
        return if v["pull_request"] == b.pull_request && v["base_branch"] == b.base_branch {
            Ok(Json(json!({"run_id":r,"pull_request":b.pull_request})))
        } else {
            Err(CONFLICT)
        };
    }
    sqlx::query(
        "INSERT INTO integrations(run_id,project_id,pull_request,base_branch,published_by)
             VALUES($1,$2,$3,$4,$5)",
    )
    .bind(r)
    .bind(p.id)
    .bind(b.pull_request)
    .bind(&b.base_branch)
    .bind(p.member)
    .execute(&mut *p.tx)
    .await?;
    let e = json!({"title":v["title"],"pull_request":b.pull_request,"head_commit":b.head_commit});
    p.emit("change.published", "change", r, e).await?;
    p.finish(json!({"run_id":r,"pull_request":b.pull_request}))
        .await
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HostCheck {
    name: String,
    result: HostResult,
    url: Option<String>,
}
#[derive(Serialize, Deserialize, PartialEq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum HostResult {
    Passed,
    Skipped,
    Pending,
    Failed,
}

fn verdict(checks: &[HostCheck]) -> ResultApi<bool> {
    let link = |url: &str| {
        url.len() <= 500 && url.starts_with("https://") && !url.contains(char::is_control)
    };
    if checks.len() > 300
        || checks.iter().any(|c| {
            c.name.is_empty()
                || c.name.len() > 200
                || c.name.contains('\0')
                || c.url.as_deref().is_some_and(|u| !link(u))
        })
    {
        return Err(INVALID);
    }
    // No checks at all is not a pass.
    Ok(checks.iter().any(|c| c.result == HostResult::Passed)
        && checks
            .iter()
            .all(|c| matches!(c.result, HostResult::Passed | HostResult::Skipped)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Checked {
    head_commit: String,
    checks: Vec<HostCheck>,
}

/// Record what the Git host says about the reviewed commit. Merging needs a passing record.
async fn checked(
    State(a): State<App>,
    headers: HeaderMap,
    Path(r): Path<Uuid>,
    Json(b): Json<Checked>,
) -> ResultApi {
    let mut p = person(&a, &headers, true).await?;
    let v = ready(&mut p, r, Step::Integrate).await?;
    if v["head_commit"] != b.head_commit {
        return Err(INVALID);
    }
    let passed = verdict(&b.checks)?;
    sqlx::query(
        "UPDATE integrations SET checks=$2,passed=$3,checked_by=$4,checked_at=now() WHERE run_id=$1",
    )
    .bind(r)
    .bind(json!(b.checks))
    .bind(passed)
    .bind(p.member)
    .execute(&mut *p.tx)
    .await?;
    let e = json!({"title":v["title"],"passed":passed,"head_commit":b.head_commit});
    p.emit("change.checked", "change", r, e).await?;
    p.finish(json!({"run_id":r,"passed":passed})).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Merged {
    head_commit: String,
    merge_commit: String,
    /// Set when the pull request was merged before this command, whoever did it.
    found: Option<Found>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Found {
    merged_as: String,
    checks: Vec<HostCheck>,
}

async fn merged(
    State(a): State<App>,
    headers: HeaderMap,
    Path(r): Path<Uuid>,
    Json(b): Json<Merged>,
) -> ResultApi {
    let mut p = person(&a, &headers, true).await?;
    // The merge already happened on the Git host, so later news cannot undo the record.
    let v = published_or_approved(&mut p, r, Step::Integrate).await?;
    if v["head_commit"] != b.head_commit || !commit(&b.merge_commit) {
        return Err(INVALID);
    }
    let mut merged_as = None;
    if let Some(found) = b.found {
        if found.merged_as.is_empty()
            || found.merged_as.len() > 100
            || found.merged_as.contains(char::is_control)
        {
            return Err(INVALID);
        }
        let passed = verdict(&found.checks)?;
        sqlx::query(
            "UPDATE integrations SET checks=$2,passed=$3,checked_by=$4,checked_at=now() WHERE run_id=$1",
        )
        .bind(r)
        .bind(json!(found.checks))
        .bind(passed)
        .bind(p.member)
        .execute(&mut *p.tx)
        .await?;
        merged_as = Some(found.merged_as);
    }
    let saved = sqlx::query(
        "UPDATE integrations SET merge_commit=$2,merged_by=$3,merged_at=now(),merged_as=$4 WHERE run_id=$1
             AND (passed OR $4 IS NOT NULL)",
    )
    .bind(r)
    .bind(&b.merge_commit)
    .bind(p.member)
    .bind(merged_as)
    .execute(&mut *p.tx)
    .await?;
    if saved.rows_affected() == 0 {
        return Err(Error(StatusCode::CONFLICT, "checks_not_passed"));
    }
    let e =
        json!({"title":v["title"],"pull_request":v["pull_request"],"merge_commit":b.merge_commit});
    p.emit("change.merged", "change", r, e).await?;
    p.finish(json!({"run_id":r,"merge_commit":b.merge_commit}))
        .await
}

/// What a reviewer or the Git host held against the last change for this task.
pub async fn feedback(p: &mut Project, task: Uuid) -> ResultApi<Option<Feedback>> {
    let last = sqlx::query(
        "SELECT c.run_id,c.status,c.note,c.diff,coalesce(i.checks,'[]') checks,
             i.checked_at IS NOT NULL AND NOT i.passed failed,i.merge_commit IS NOT NULL merged
             FROM run_changes c JOIN agent_runs r ON r.id=c.run_id LEFT JOIN integrations i ON i.run_id=c.run_id
             WHERE c.project_id=$1 AND r.task_id=$2 ORDER BY c.created_at DESC LIMIT 1",
    )
    .bind(p.id)
    .bind(task)
    .fetch_optional(&mut *p.tx)
    .await?;
    let Some(last) = last.filter(|l| !l.get::<bool, _>("merged")) else {
        return Ok(None);
    };
    let reason = if last.get::<&str, _>("status") == "rejected" {
        format!(
            "A reviewer rejected it: {}",
            last.get::<Option<&str>, _>("note")
                .unwrap_or("no reason given")
        )
    } else if last.get("failed") {
        let checks: Value = last.get("checks");
        let names: Vec<_> = checks
            .as_array()
            .into_iter()
            .flatten()
            .filter(|c| c["result"] == "failed")
            .filter_map(|c| c["name"].as_str())
            .collect();
        if names.is_empty() {
            return Ok(None);
        }
        format!("Its checks failed: {}", names.join(", "))
    } else {
        return Ok(None);
    };
    Ok(Some(Feedback {
        run: last.get("run_id"),
        reason,
        diff: last.get("diff"),
    }))
}

pub struct Feedback {
    pub run: Uuid,
    pub reason: String,
    pub diff: String,
}
