use super::*;
use contracts::{
    ArtifactType, ArtifactVersionView, KnowledgeHit, NewArtifact, SearchKnowledge, VersionStatus,
};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/projects/{p}/artifacts", get(list).post(create))
        .route("/projects/{p}/search", get(search))
        .route("/artifacts/{a}", get(artifact))
        .route("/artifacts/{a}/versions", get(versions).post(add))
        .route("/artifacts/{a}/versions/{v}", get(version))
        .route("/artifacts/{a}/versions/{v}/{decision}", post(decide))
}

async fn access(a: &App, h: Human, id: Uuid, write: bool) -> ResultApi<Project> {
    let p = sqlx::query_scalar("SELECT project_id FROM artifacts WHERE id=$1")
        .bind(id)
        .fetch_one(&a.db)
        .await?;
    Project::open(&a.db, p, h, write).await
}

#[derive(Deserialize)]
struct NewDoc {
    #[serde(alias = "type")]
    artifact_type: ArtifactType,
    key: String,
    title: String,
    content_md: Option<String>,
    #[serde(default)]
    rationale: String,
}

async fn create(
    State(a): State<App>,
    h: Human,
    Path(pid): Path<Uuid>,
    Json(b): Json<NewDoc>,
) -> ResultApi {
    let mut p = Project::open(&a.db, pid, h, true).await?;
    let (id, v) = new_doc(
        &mut p,
        NewArtifact {
            artifact_type: b.artifact_type,
            key: b.key,
            title: b.title,
        },
    )
    .await?;
    if let Some(content) = b.content_md {
        append(
            &mut p,
            id,
            None,
            content,
            b.rationale,
            VersionStatus::Proposed,
        )
        .await?;
    }
    p.finish(v).await
}

pub async fn new_doc(p: &mut Project, b: NewArtifact) -> ResultApi<(Uuid, Value)> {
    p.require(perm::ARTIFACT_PROPOSE)?;
    nonempty(&b.key)?;
    nonempty(&b.title)?;
    let (id, v) = sqlx::query_as(
        "INSERT INTO artifacts(project_id,type,key,title,owner_member_id)
        VALUES($1,$2,$3,$4,$5) RETURNING id,to_jsonb(artifacts)",
    )
    .bind(p.id)
    .bind(b.artifact_type.as_str())
    .bind(b.key)
    .bind(&b.title)
    .bind(p.member)
    .fetch_one(&mut *p.tx)
    .await?;
    p.emit(
        ev::ARTIFACT_CREATED,
        "artifact",
        id,
        json!({"title":b.title}),
    )
    .await?;
    Ok((id, v))
}

async fn list(State(a): State<App>, h: Human, Path(pid): Path<Uuid>) -> ResultApi {
    let mut p = Project::open(&a.db, pid, h, false).await?;
    Ok(Json(json!(
        sqlx::query_scalar::<_, Value>(
            "SELECT to_jsonb(a) FROM artifacts a WHERE project_id=$1 ORDER BY title"
        )
        .bind(pid)
        .fetch_all(&mut *p.tx)
        .await?
    )))
}

async fn artifact(State(a): State<App>, h: Human, Path(id): Path<Uuid>) -> ResultApi {
    let mut p = access(&a, h, id, false).await?;
    Ok(Json(
        sqlx::query_scalar("SELECT to_jsonb(a) FROM artifacts a WHERE project_id=$1 AND id=$2")
            .bind(p.id)
            .bind(id)
            .fetch_one(&mut *p.tx)
            .await?,
    ))
}

#[derive(Deserialize)]
struct VersionInput {
    base_version: Option<i32>,
    content_md: String,
    #[serde(default)]
    rationale: String,
    status: Option<VersionStatus>,
}

async fn add(
    State(a): State<App>,
    h: Human,
    Path(id): Path<Uuid>,
    Json(b): Json<VersionInput>,
) -> ResultApi {
    let mut p = access(&a, h, id, true).await?;
    // It could never be approved. Say so before someone reviews it.
    if b.base_version.is_some() {
        current(&mut p, id, b.base_version).await?;
    }
    let v = append(
        &mut p,
        id,
        b.base_version,
        b.content_md,
        b.rationale,
        b.status.unwrap_or(VersionStatus::Proposed),
    )
    .await?;
    p.finish(v).await
}

pub async fn append(
    p: &mut Project,
    id: Uuid,
    base: Option<i32>,
    content: String,
    rationale: String,
    status: VersionStatus,
) -> ResultApi<Value> {
    p.require(perm::ARTIFACT_PROPOSE)?;
    if !(status == VersionStatus::Proposed || (p.agent.is_none() && status == VersionStatus::Draft))
    {
        return Err(DENIED);
    }
    nonempty(&content)?;
    let (title, current): (String, Option<Uuid>) = sqlx::query_as(
        "SELECT title,current_approved_version_id FROM artifacts WHERE project_id=$1 AND id=$2",
    )
    .bind(p.id)
    .bind(id)
    .fetch_one(&mut *p.tx)
    .await?;
    let base_id=match base{
        Some(n)=>Some(sqlx::query_scalar(
            "SELECT id FROM artifact_versions WHERE project_id=$1 AND artifact_id=$2 AND version=$3",
        )
            .bind(p.id).bind(id).bind(n).fetch_one(&mut *p.tx).await?),
        None=>current
    };
    let (agent, run) = p.agent.unzip();
    let (n, v): (i32, Value) = sqlx::query_as(
        "INSERT INTO
             artifact_versions(project_id,artifact_id,base_version_id,content_md,rationale,
             status,author_member_id,author_agent_id,run_id,version)
             SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,coalesce(max(version),0)+1 FROM artifact_versions
             WHERE project_id=$1 AND artifact_id=$2
             RETURNING version,to_jsonb(artifact_versions)-'search'",
    )
    .bind(p.id)
    .bind(id)
    .bind(base_id)
    .bind(content)
    .bind(rationale)
    .bind(wire(status))
    .bind(agent.is_none().then_some(p.member))
    .bind(agent)
    .bind(run)
    .fetch_one(&mut *p.tx)
    .await?;
    let payload = json!({"title":title,"version":n,"status":status});
    p.emit(ev::ARTIFACT_UPDATED, "artifact", id, payload.clone())
        .await?;
    if status == VersionStatus::Proposed {
        p.emit(ev::REVIEW_REQUESTED, "artifact", id, payload)
            .await?;
    }
    Ok(v)
}

/// Whether the work that ends in this version started from what is approved now.
const CURRENT: &str = "WITH RECURSIVE line(id,base) AS (
        SELECT id,base_version_id FROM artifact_versions WHERE artifact_id=$1 AND version=$2
        UNION SELECT v.id,v.base_version_id FROM artifact_versions v JOIN line l ON v.id=l.base)
    SELECT a.current_approved_version_id IS NULL OR EXISTS(SELECT FROM line WHERE id=a.current_approved_version_id)
    FROM artifacts a WHERE a.id=$1";
const STALE: Error = Error(StatusCode::CONFLICT, "stale_version");

/// An agent has to name the version it edited, and that version must still be current.
pub async fn current(p: &mut Project, id: Uuid, base: Option<i32>) -> ResultApi<()> {
    let known: bool = sqlx::query_scalar("SELECT EXISTS(SELECT FROM artifact_versions v JOIN artifacts a ON a.id=v.artifact_id WHERE a.project_id=$1 AND a.id=$2)")
        .bind(p.id)
        .bind(id)
        .fetch_one(&mut *p.tx)
        .await?;
    if !known {
        return Ok(());
    }
    let fresh: bool = sqlx::query_scalar(CURRENT)
        .bind(id)
        .bind(base.ok_or(INVALID)?)
        .fetch_one(&mut *p.tx)
        .await?;
    if fresh { Ok(()) } else { Err(STALE) }
}

async fn versions(State(a): State<App>, h: Human, Path(id): Path<Uuid>) -> ResultApi {
    let mut p = access(&a, h, id, false).await?;
    Ok(Json(json!(
        sqlx::query_scalar::<_, Value>(
            "SELECT to_jsonb(v)-'search' FROM artifact_versions v
        WHERE project_id=$1 AND artifact_id=$2 ORDER BY version DESC"
        )
        .bind(p.id)
        .bind(id)
        .fetch_all(&mut *p.tx)
        .await?
    )))
}

async fn version(State(a): State<App>, h: Human, Path((id, n)): Path<(Uuid, i32)>) -> ResultApi {
    let mut p = access(&a, h, id, false).await?;
    Ok(Json(json!(read(&mut p, id, Some(n)).await?)))
}

pub async fn read(p: &mut Project, id: Uuid, n: Option<i32>) -> ResultApi<ArtifactVersionView> {
    let v:Value=sqlx::query_scalar(
            "SELECT jsonb_build_object('artifact_id',a.id,'artifact_type',a.type,'key',a.key,
             'title',a.title,'version',v.version,'status',v.status,'content_md',v.content_md)
             FROM artifacts a JOIN artifact_versions v ON v.artifact_id=a.id
             WHERE a.project_id=$1 AND a.id=$2 AND (v.version=$3 OR ($3 IS NULL AND
             v.id=a.current_approved_version_id))
             AND ($4::uuid IS NULL OR v.status IN ('approved','superseded') OR v.author_agent_id=$4)",
        )
        .bind(p.id).bind(id).bind(n).bind(p.agent.map(|x|x.0)).fetch_one(&mut *p.tx).await?;
    decode(v)
}

pub fn approval(
    granted: &[String],
    kind: &str,
    reviewer: Uuid,
    agent_owner: Option<Uuid>,
) -> ResultApi<()> {
    authorize(granted, &perm::artifact_approve(kind))?;
    if agent_owner == Some(reviewer) {
        Err(DENIED)
    } else {
        Ok(())
    }
}

async fn decide(
    State(a): State<App>,
    h: Human,
    Path((id, n, decision)): Path<(Uuid, i32, String)>,
) -> ResultApi {
    let mut p = access(&a, h, id, true).await?;
    let row = sqlx::query(
        "SELECT a.type,a.title,v.id,v.status,g.owner_member_id,v.author_member_id
             FROM artifacts a JOIN artifact_versions v ON v.artifact_id=a.id LEFT JOIN agents g ON
             g.id=v.author_agent_id
             WHERE a.project_id=$1 AND a.id=$2 AND v.version=$3",
    )
    .bind(p.id)
    .bind(id)
    .bind(n)
    .fetch_one(&mut *p.tx)
    .await?;
    let kind: &str = row.get("type");
    let version_id: Uuid = row.get("id");
    let current: &str = row.get("status");
    let (status, event) = match decision.as_str() {
        "propose" if current == "draft" => {
            p.require(perm::ARTIFACT_PROPOSE)?;
            if row.get::<Option<Uuid>, _>("author_member_id") != Some(p.member) {
                return Err(DENIED);
            }
            ("proposed", ev::REVIEW_REQUESTED)
        }
        "approve" if current == "proposed" => {
            approval(&p.permissions, kind, p.member, row.get("owner_member_id"))?;
            let fresh: bool = sqlx::query_scalar(CURRENT)
                .bind(id)
                .bind(n)
                .fetch_one(&mut *p.tx)
                .await?;
            if !fresh {
                return Err(STALE);
            }
            sqlx::query(
            "UPDATE artifact_versions SET status='superseded' WHERE project_id=$1 AND artifact_id=$2
             AND status='approved'",
        )
                .bind(p.id).bind(id).execute(&mut *p.tx).await?;
            sqlx::query(
            "UPDATE artifacts SET current_approved_version_id=$3,updated_at=now() WHERE project_id=$1
             AND id=$2",
        )
                .bind(p.id).bind(id).bind(version_id).execute(&mut *p.tx).await?;
            ("approved", ev::REVIEW_APPROVED)
        }
        "reject" if current == "proposed" => {
            p.require(&perm::artifact_approve(kind))?;
            ("rejected", ev::REVIEW_REJECTED)
        }
        _ => return Err(CONFLICT),
    };
    let v = sqlx::query_scalar(
        "UPDATE artifact_versions SET status=$3 WHERE project_id=$1 AND id=$2 RETURNING
             to_jsonb(artifact_versions)-'search'",
    )
    .bind(p.id)
    .bind(version_id)
    .bind(status)
    .fetch_one(&mut *p.tx)
    .await?;
    let payload = json!({"title":row.get::<String,_>("title"),"version":n,"status":status});
    p.emit(event, "artifact", id, payload.clone()).await?;
    if status == "approved" {
        p.emit(ev::ARTIFACT_APPROVED, "artifact", id, payload)
            .await?;
    }
    p.finish(v).await
}

#[derive(Deserialize)]
struct Search {
    q: String,
    limit: Option<u32>,
}

async fn search(
    State(a): State<App>,
    h: Human,
    Path(pid): Path<Uuid>,
    Query(q): Query<Search>,
) -> ResultApi {
    let mut p = Project::open(&a.db, pid, h, false).await?;
    Ok(Json(json!(
        find(
            &mut p,
            SearchKnowledge {
                query: q.q,
                types: vec![],
                limit: q.limit.unwrap_or(20)
            }
        )
        .await?
    )))
}

pub async fn find(p: &mut Project, b: SearchKnowledge) -> ResultApi<Vec<KnowledgeHit>> {
    let types: Vec<_> = b.types.into_iter().map(|t| t.as_str()).collect();
    let rows=sqlx::query_scalar(
            "SELECT jsonb_build_object('artifact_id',a.id,'artifact_type',a.type,'title',a.title,
             'version',v.version,'status',v.status,'snippet',ts_headline('english',v.content_md,q,'MaxWords=40,MinWords=10'))
             FROM artifacts a JOIN artifact_versions v ON a.id=v.artifact_id,
             websearch_to_tsquery('english',$2) q
             WHERE a.project_id=$1 AND (v.search @@ q OR to_tsvector('english',a.title) @@ q)
             AND (cardinality($3::text[])=0 OR a.type=ANY($3))
             AND ($4::uuid IS NULL OR v.status='approved' OR v.author_agent_id=$4)
             ORDER BY ts_rank(v.search,q) DESC,v.created_at DESC LIMIT $5",
        )
        .bind(p.id).bind(b.query).bind(types).bind(p.agent.map(|x|x.0)).bind(i64::from(b.limit.min(100))).fetch_all(&mut *p.tx).await?;
    rows.into_iter().map(decode).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn approval_needs_type_permission_and_independent_human() {
        let (owner, peer) = (Uuid::new_v4(), Uuid::new_v4());
        assert!(approval(&[perm::PROJECT_ADMIN.into()], "world", owner, Some(owner)).is_err());
        assert!(
            approval(
                &[perm::artifact_approve("note")],
                "world",
                peer,
                Some(owner)
            )
            .is_err()
        );
        assert!(approval(&[perm::artifact_approve("*")], "world", peer, Some(owner)).is_ok());
        assert!(approval(&[perm::artifact_approve("world")], "world", owner, None).is_ok());
    }
}
