//! Code changes produced by agent runs. A decision is only recorded, see `integrations` for merging.
use super::*;
use contracts::{RunStatus, change::ChangeSubmission};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/projects/{p}/changes", get(list))
        .route("/runs/{r}/change", get(change))
        .route("/runs/{r}/change/{decision}", post(decide))
}

// The runner checked the same rules. Never rely on that: use the scope stored for this run.
pub async fn submit(
    State(a): State<App>,
    headers: HeaderMap,
    Path(r): Path<Uuid>,
    Json(b): Json<ChangeSubmission>,
) -> ResultApi {
    let gateway::Active {
        mut p,
        status,
        paths,
        role,
        ..
    } = gateway::active(&a, &headers, r).await?;
    if paths.is_empty() {
        return Err(DENIED);
    }
    p.require(perm::PROJECT_ADMIN)?;
    authorize(&role, perm::PROJECT_ADMIN)?;
    let named = if b.branch == format!("age/run-{r}") {
        Ok(())
    } else {
        Err("the branch does not belong to this run".to_owned())
    };
    if let Err(reason) = named.and_then(|()| b.validate(&paths)) {
        tracing::warn!(run=%r,%reason,"Rejected run change");
        return Err(Error(StatusCode::BAD_REQUEST, "change_rejected"));
    }
    let digest = auth::hash(&json!(b).to_string());
    if let Some(original) = sqlx::query_scalar::<_, Vec<u8>>(
        "SELECT digest FROM run_changes WHERE project_id=$1 AND run_id=$2",
    )
    .bind(p.id)
    .bind(r)
    .fetch_optional(&mut *p.tx)
    .await?
    {
        return if original == digest {
            Ok(Json(json!({"run_id":r,"status":"pending"})))
        } else {
            Err(CONFLICT)
        };
    }
    let (repo, title): (Option<String>, String) = sqlx::query_as(
        "SELECT p.game_repo,t.title FROM projects p JOIN agent_runs r ON r.project_id=p.id
             JOIN tasks t ON t.id=r.task_id WHERE p.id=$1 AND r.id=$2",
    )
    .bind(p.id)
    .bind(r)
    .fetch_one(&mut *p.tx)
    .await?;
    // A harness may stop waiting for an answer and finish without it.
    if !matches!(status, RunStatus::Running | RunStatus::AwaitingInput)
        || repo.as_ref() != Some(&b.repo)
    {
        return Err(CONFLICT);
    }
    sqlx::query(
        "INSERT INTO
             run_changes(run_id,project_id,repo,branch,base_commit,head_commit,files,diff,checks,digest)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
    )
    .bind(r)
    .bind(p.id)
    .bind(&b.repo)
    .bind(&b.branch)
    .bind(&b.base_commit)
    .bind(&b.head_commit)
    .bind(json!(b.files))
    .bind(&b.diff)
    .bind(json!(b.checks))
    .bind(digest)
    .execute(&mut *p.tx)
    .await?;
    p.emit(
        ev::REVIEW_REQUESTED,
        "change",
        r,
        json!({"title":title,"head_commit":b.head_commit,"files":b.files.len(),
             "checks_passed":b.checks_passed()}),
    )
    .await?;
    p.finish(json!({"run_id":r,"status":"pending"})).await
}

const SUMMARY: &str = "SELECT to_jsonb(c)-'digest'-'diff'-'project_id'||jsonb_build_object(
    'title',t.title,'task_id',t.id,'task_key',t.key,'agent',a.handle,'owner',a.owner_member_id,
    'run_status',r.status,'reviewer',u.name,'integration',to_jsonb(i)-'run_id'-'project_id',$STALE)
    FROM run_changes c JOIN agent_runs r ON r.id=c.run_id JOIN agents a ON a.id=r.agent_id
    JOIN tasks t ON t.id=r.task_id LEFT JOIN integrations i ON i.run_id=c.run_id
    LEFT JOIN project_members m ON m.id=c.reviewer_member_id LEFT JOIN users u ON u.id=m.user_id
    WHERE c.project_id=$1";

fn summary() -> String {
    SUMMARY.replace("$STALE", integrations::STALE)
}

pub async fn recent(p: &mut Project) -> ResultApi<Vec<Value>> {
    Ok(
        // Everything that still needs a decision, then the latest decisions.
        sqlx::query_scalar(&format!(
            "SELECT v||jsonb_build_object('checks',(SELECT coalesce(jsonb_agg(k-'output'),'[]')
                 FROM jsonb_array_elements(v->'checks') k)) FROM ({} AND (c.status='pending' OR
                 c.run_id IN (SELECT run_id FROM run_changes WHERE project_id=$1 AND status<>'pending'
                 ORDER BY created_at DESC LIMIT 50)) ORDER BY c.status='pending' DESC,c.created_at DESC) s(v)",
            summary()
        ))
        .bind(p.id)
        .fetch_all(&mut *p.tx)
        .await?,
    )
}

async fn list(State(a): State<App>, h: Human, Path(id): Path<Uuid>) -> ResultApi {
    let mut p = Project::open(&a.db, id, h, false).await?;
    Ok(Json(json!(recent(&mut p).await?)))
}

async fn read(p: &mut Project, r: Uuid) -> ResultApi<Value> {
    let mut v: Value = sqlx::query_scalar(&format!("{} AND c.run_id=$2", summary()))
        .bind(p.id)
        .bind(r)
        .fetch_one(&mut *p.tx)
        .await?;
    v["diff"] = sqlx::query_scalar::<_, String>("SELECT diff FROM run_changes WHERE run_id=$1")
        .bind(r)
        .fetch_one(&mut *p.tx)
        .await?
        .into();
    Ok(v)
}

async fn change(State(a): State<App>, h: Human, Path(r): Path<Uuid>) -> ResultApi {
    let mut p = gateway::access(&a, h, r, false).await?;
    Ok(Json(read(&mut p, r).await?))
}

/// The head commit proves which version the reviewer looked at.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Decision {
    head_commit: String,
    note: Option<String>,
}

fn reviewer(granted: &[String], member: Uuid, owner: Uuid) -> ResultApi<()> {
    authorize(granted, perm::PR_MERGE)?;
    if member == owner {
        return Err(Error(
            StatusCode::FORBIDDEN,
            "independent_reviewer_required",
        ));
    }
    Ok(())
}

async fn decide(
    State(a): State<App>,
    h: Human,
    Path((r, decision)): Path<(Uuid, String)>,
    Json(b): Json<Decision>,
) -> ResultApi {
    let mut p = gateway::access(&a, h, r, true).await?;
    let row = sqlx::query(
        "SELECT c.status,c.head_commit,c.repo,g.owner_member_id,r.status run_status,t.title,pr.game_repo,
             EXISTS(SELECT FROM run_changes n JOIN agent_runs nr ON nr.id=n.run_id
             WHERE n.project_id=$1 AND nr.task_id=r.task_id AND n.created_at>c.created_at) superseded,
             EXISTS(SELECT FROM run_sources s JOIN artifacts a ON a.id=s.ref_id JOIN artifact_versions v
             ON v.id=a.current_approved_version_id WHERE s.run_id=r.id AND s.how='given' AND
             s.kind='document' AND v.version<>s.version) outdated
             FROM run_changes c JOIN agent_runs r ON r.id=c.run_id JOIN agents g ON g.id=r.agent_id
             JOIN tasks t ON t.id=r.task_id JOIN projects pr ON pr.id=c.project_id
             WHERE c.project_id=$1 AND c.run_id=$2",
    )
    .bind(p.id)
    .bind(r)
    .fetch_one(&mut *p.tx)
    .await?;
    reviewer(&p.permissions, p.member, row.get("owner_member_id"))?;
    let (status, event) = match decision.as_str() {
        "approve" => ("approved", ev::REVIEW_APPROVED),
        "reject" => ("rejected", ev::REVIEW_REJECTED),
        _ => return Err(MISSING),
    };
    if b.note
        .as_ref()
        .is_some_and(|n| n.len() > 4000 || n.contains('\0'))
    {
        return Err(INVALID);
    }
    if row.get::<&str, _>("status") != "pending" {
        return Err(Error(StatusCode::CONFLICT, "already_decided"));
    }
    if row.get::<&str, _>("head_commit") != b.head_commit {
        return Err(Error(StatusCode::CONFLICT, "stale_review"));
    }
    // A run only reaches submitted when its checks passed and nobody cancelled it.
    if status == "approved" {
        if row.get::<&str, _>("run_status") != "submitted" {
            return Err(Error(StatusCode::CONFLICT, "run_not_submitted"));
        }
        if row.get::<bool, _>("superseded")
            || row.get::<Option<&str>, _>("game_repo") != Some(row.get("repo"))
        {
            return Err(Error(StatusCode::CONFLICT, "stale_review"));
        }
        // The work followed a document that has been replaced since. It needs a new run.
        if row.get::<bool, _>("outdated") {
            return Err(Error(StatusCode::CONFLICT, "stale_document"));
        }
    }
    sqlx::query(
        "UPDATE run_changes SET status=$3,reviewer_member_id=$4,note=$5,decided_at=now()
             WHERE project_id=$1 AND run_id=$2",
    )
    .bind(p.id)
    .bind(r)
    .bind(status)
    .bind(p.member)
    .bind(b.note)
    .execute(&mut *p.tx)
    .await?;
    p.emit(
        event,
        "change",
        r,
        json!({"title":row.get::<String,_>("title"),"status":status,"head_commit":b.head_commit}),
    )
    .await?;
    let v = read(&mut p, r).await?;
    p.finish(v).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn review_needs_permission_and_independent_human() {
        let (owner, peer) = (Uuid::new_v4(), Uuid::new_v4());
        let admin = [perm::PROJECT_ADMIN.to_string()];
        assert!(reviewer(&admin, owner, owner).is_err());
        assert!(reviewer(&admin, peer, owner).is_ok());
        assert!(reviewer(&[perm::PR_MERGE.into()], peer, owner).is_ok());
        assert!(reviewer(&[perm::TASK_CREATE.into()], peer, owner).is_err());
    }
}
