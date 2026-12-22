use super::*;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/projects", get(list).post(create))
        .route("/projects/{p}", get(project))
        .route("/projects/{p}/repository", axum::routing::patch(repository))
        .route("/projects/{p}/members", get(members))
        .route(
            "/projects/{p}/members/{m}",
            axum::routing::patch(member_roles),
        )
        .route("/projects/{p}/roles", get(roles).post(new_role))
        .route(
            "/projects/{p}/roles/{r}",
            get(role).patch(edit_role).delete(delete_role),
        )
        .route("/projects/{p}/invitations", post(invite))
        .route("/invitations/{token}/accept", post(accept))
}

#[derive(Deserialize)]
struct NewProject {
    name: String,
    slug: Option<String>,
    #[serde(default)]
    description: String,
    game_repo: Option<String>,
}

async fn create(State(a): State<App>, h: Human, Json(b): Json<NewProject>) -> ResultApi {
    nonempty(&b.name)?;
    validate_repo(b.game_repo.as_deref())?;
    let slug = b.slug.unwrap_or_else(|| Uuid::new_v4().to_string());
    nonempty(&slug)?;
    let mut tx = a.db.begin().await?;
    let (id, v): (Uuid, Value) = sqlx::query_as(
        "INSERT INTO projects(name,slug,description,game_repo) VALUES($1,$2,$3,$4)
        RETURNING id,to_jsonb(projects)-'next_task'",
    )
    .bind(&b.name)
    .bind(slug)
    .bind(b.description)
    .bind(b.game_repo)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO project_members(project_id,user_id) VALUES($1,$2)")
        .bind(id)
        .bind(h.user)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "WITH admin AS (INSERT INTO roles(project_id,name,permissions)
             VALUES($1,'Director',ARRAY[$2]) RETURNING id)
             INSERT INTO member_roles SELECT $1,m.id,admin.id FROM project_members m,admin WHERE
             m.project_id=$1",
    )
    .bind(id)
    .bind(perm::PROJECT_ADMIN)
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO roles(project_id,name,permissions) VALUES($1,'Contributor',$2)")
        .bind(id)
        .bind([
            perm::TASK_CREATE,
            perm::TASK_ASSIGN,
            perm::ARTIFACT_PROPOSE,
            perm::AGENT_CONFIGURE_OWN,
            perm::AGENT_RUN_OWN,
        ])
        .execute(&mut *tx)
        .await?;
    let mut p = Project::load(tx, id, h.user).await?;
    p.emit(ev::PROJECT_CREATED, "project", id, json!({"name":b.name}))
        .await?;
    p.finish(v).await
}

async fn list(State(a): State<App>, h: Human) -> ResultApi {
    Ok(Json(json!(
        sqlx::query_scalar::<_, Value>(
            "SELECT to_jsonb(p)-'next_task' FROM projects p JOIN project_members m ON
             m.project_id=p.id
             WHERE m.user_id=$1 AND m.status='active' ORDER BY p.name",
        )
        .bind(h.user)
        .fetch_all(&a.db)
        .await?
    )))
}

async fn project(State(a): State<App>, h: Human, Path(id): Path<Uuid>) -> ResultApi {
    let mut p = Project::open(&a.db, id, h, false).await?;
    Ok(Json(
        sqlx::query_scalar("SELECT to_jsonb(p)-'next_task' FROM projects p WHERE id=$1")
            .bind(id)
            .fetch_one(&mut *p.tx)
            .await?,
    ))
}

async fn members(State(a): State<App>, h: Human, Path(id): Path<Uuid>) -> ResultApi {
    let mut p = Project::open(&a.db, id, h, false).await?;
    Ok(Json(json!(
        sqlx::query_scalar::<_, Value>(
            "SELECT jsonb_build_object('id',m.id,'name',u.name,'user_id',u.id,
             'role_ids',ARRAY(SELECT role_id FROM member_roles WHERE member_id=m.id)) FROM
             project_members m JOIN users u ON u.id=m.user_id
             WHERE m.project_id=$1 AND m.status='active' ORDER BY u.name",
        )
        .bind(id)
        .fetch_all(&mut *p.tx)
        .await?
    )))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Role {
    name: Option<String>,
    description: Option<String>,
    responsibilities: Option<String>,
    permissions: Option<Vec<String>>,
}

impl Role {
    fn validate(&self) -> ResultApi<()> {
        if let Some(name) = &self.name {
            nonempty(name)?;
        }
        for s in self.permissions.iter().flatten() {
            let valid = matches!(
                s.as_str(),
                perm::PROJECT_ADMIN
                    | perm::MEMBER_INVITE
                    | perm::TASK_CREATE
                    | perm::TASK_ASSIGN
                    | perm::ARTIFACT_PROPOSE
                    | perm::AGENT_CONFIGURE_OWN
                    | perm::AGENT_RUN_OWN
                    | perm::PR_MERGE
            ) || s
                .strip_prefix("artifact.approve:")
                .is_some_and(|t| t == "*" || decode::<contracts::ArtifactType>(json!(t)).is_ok());
            if !valid {
                return Err(INVALID);
            }
        }
        Ok(())
    }
}

async fn roles(State(a): State<App>, h: Human, Path(id): Path<Uuid>) -> ResultApi {
    let mut p = Project::open(&a.db, id, h, false).await?;
    Ok(Json(json!(
        sqlx::query_scalar::<_, Value>(
            "SELECT to_jsonb(r) FROM roles r WHERE project_id=$1 ORDER BY name"
        )
        .bind(id)
        .fetch_all(&mut *p.tx)
        .await?
    )))
}

async fn role(State(a): State<App>, h: Human, Path((id, r)): Path<(Uuid, Uuid)>) -> ResultApi {
    let mut p = Project::open(&a.db, id, h, false).await?;
    Ok(Json(
        sqlx::query_scalar("SELECT to_jsonb(r) FROM roles r WHERE project_id=$1 AND id=$2")
            .bind(id)
            .bind(r)
            .fetch_one(&mut *p.tx)
            .await?,
    ))
}

async fn new_role(
    State(a): State<App>,
    h: Human,
    Path(id): Path<Uuid>,
    Json(b): Json<Role>,
) -> ResultApi {
    let mut p = Project::open(&a.db, id, h, true).await?;
    p.require(perm::PROJECT_ADMIN)?;
    b.validate()?;
    let (r, v): (Uuid, Value) = sqlx::query_as(
        "INSERT INTO roles(project_id,name,description,responsibilities,permissions)
        VALUES($1,$2,$3,$4,$5) RETURNING id,to_jsonb(roles)",
    )
    .bind(id)
    .bind(b.name.ok_or(INVALID)?)
    .bind(b.description.unwrap_or_default())
    .bind(b.responsibilities.unwrap_or_default())
    .bind(b.permissions.unwrap_or_default())
    .fetch_one(&mut *p.tx)
    .await?;
    p.emit("role.created", "role", r, v.clone()).await?;
    p.finish(v).await
}

async fn edit_role(
    State(a): State<App>,
    h: Human,
    Path((id, r)): Path<(Uuid, Uuid)>,
    Json(b): Json<Role>,
) -> ResultApi {
    let mut p = Project::open(&a.db, id, h, true).await?;
    p.require(perm::PROJECT_ADMIN)?;
    b.validate()?;
    let v:Value=sqlx::query_scalar(
            "UPDATE roles SET name=coalesce($3,name),description=coalesce($4,description),
             responsibilities=coalesce($5,responsibilities),permissions=coalesce($6,permissions),updated_at=now()
             WHERE project_id=$1 AND id=$2 RETURNING to_jsonb(roles)",
        ).bind(id).bind(r).bind(b.name).bind(b.description)
        .bind(b.responsibilities).bind(b.permissions).fetch_one(&mut *p.tx).await?;
    keep_admin(&mut p).await?;
    p.emit("role.updated", "role", r, v.clone()).await?;
    p.finish(v).await
}

async fn delete_role(
    State(a): State<App>,
    h: Human,
    Path((id, r)): Path<(Uuid, Uuid)>,
) -> ResultApi {
    let mut p = Project::open(&a.db, id, h, true).await?;
    p.require(perm::PROJECT_ADMIN)?;
    sqlx::query("DELETE FROM roles WHERE project_id=$1 AND id=$2 RETURNING id")
        .bind(id)
        .bind(r)
        .fetch_one(&mut *p.tx)
        .await?;
    p.emit("role.deleted", "role", r, json!({})).await?;
    p.finish(json!({"id":r})).await
}

async fn keep_admin(p: &mut Project) -> ResultApi<()> {
    let admin: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT FROM project_members m JOIN member_roles mr ON mr.member_id=m.id
             JOIN roles r ON r.id=mr.role_id WHERE m.project_id=$1 AND m.status='active' AND
             $2=ANY(r.permissions))",
    )
    .bind(p.id)
    .bind(perm::PROJECT_ADMIN)
    .fetch_one(&mut *p.tx)
    .await?;
    if !admin {
        return Err(CONFLICT);
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MemberRoles {
    expected: Vec<Uuid>,
    role_ids: Vec<Uuid>,
}

async fn member_roles(
    State(a): State<App>,
    h: Human,
    Path((id, m)): Path<(Uuid, Uuid)>,
    Json(b): Json<MemberRoles>,
) -> ResultApi {
    let mut p = Project::open(&a.db, id, h, true).await?;
    p.require(perm::PROJECT_ADMIN)?;
    let (members, roles): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM project_members WHERE project_id=$1 AND id=$2 AND
             status='active'),(SELECT count(*) FROM roles WHERE project_id=$1 AND id=ANY($3))",
    )
    .bind(id)
    .bind(m)
    .bind(&b.role_ids)
    .fetch_one(&mut *p.tx)
    .await?;
    // Unknown and repeated roles are refused. Another project's role looks unknown.
    if members != 1 || roles != b.role_ids.len() as i64 {
        return Err(MISSING);
    }
    let mut held: Vec<Uuid> = sqlx::query_scalar(
        "DELETE FROM member_roles WHERE project_id=$1 AND member_id=$2 RETURNING role_id",
    )
    .bind(id)
    .bind(m)
    .fetch_all(&mut *p.tx)
    .await?;
    let mut expected = b.expected;
    held.sort();
    expected.sort();
    if held != expected {
        return Err(CONFLICT);
    }
    sqlx::query("INSERT INTO member_roles SELECT $1,$2,unnest($3::uuid[])")
        .bind(id)
        .bind(m)
        .bind(&b.role_ids)
        .execute(&mut *p.tx)
        .await?;
    keep_admin(&mut p).await?;
    let v = json!({"id":m,"role_ids":b.role_ids});
    p.emit("member.roles_changed", "member", m, v.clone())
        .await?;
    p.finish(v).await
}

#[derive(Deserialize)]
struct Invite {
    #[serde(default)]
    role_ids: Vec<Uuid>,
}

impl Project {
    /// Nobody can hand out a right they do not hold.
    async fn grantable(&mut self, roles: &[Uuid]) -> ResultApi<()> {
        self.require(perm::MEMBER_INVITE)?;
        for role in roles {
            let rights: Vec<String> =
                sqlx::query_scalar("SELECT permissions FROM roles WHERE project_id=$1 AND id=$2")
                    .bind(self.id)
                    .bind(role)
                    .fetch_one(&mut *self.tx)
                    .await?;
            for right in rights {
                self.require(&right)?
            }
        }
        Ok(())
    }
}

async fn invite(
    State(a): State<App>,
    h: Human,
    Path(id): Path<Uuid>,
    Json(b): Json<Invite>,
) -> ResultApi {
    let mut p = Project::open(&a.db, id, h, true).await?;
    p.grantable(&b.role_ids).await?;
    let token = auth::token();
    let invitation: Uuid = sqlx::query_scalar(
        "INSERT INTO invitations(project_id,token_hash,role_ids,created_by) VALUES($1,$2,$3,$4)
             RETURNING id",
    )
    .bind(id)
    .bind(auth::hash(&token))
    .bind(b.role_ids)
    .bind(p.member)
    .fetch_one(&mut *p.tx)
    .await?;
    p.emit("invitation.created", "invitation", invitation, json!({}))
        .await?;
    p.finish(json!({"id":invitation,"token":token})).await
}

async fn accept(State(a): State<App>, h: Human, Path(token): Path<String>) -> ResultApi {
    let hash = auth::hash(&token);
    let mut tx = a.db.begin().await?;
    let id = sqlx::query_scalar("SELECT project_id FROM invitations WHERE token_hash=$1")
        .bind(&hash)
        .fetch_one(&mut *tx)
        .await?;
    // Role changes take the same lock, so the creator's rights below are current.
    lock_project(&mut tx, id).await?;
    let (roles, creator): (Vec<Uuid>, Option<Uuid>) = sqlx::query_as(
        "UPDATE invitations SET used_by=$2,used_at=now() WHERE token_hash=$1 AND used_at IS NULL
             AND expires_at>clock_timestamp() RETURNING role_ids,created_by",
    )
    .bind(&hash)
    .bind(h.user)
    .fetch_one(&mut *tx)
    .await?;
    let creator: Uuid = sqlx::query_scalar(
        "SELECT user_id FROM project_members WHERE project_id=$1 AND id=$2 AND status='active'",
    )
    .bind(id)
    .bind(creator)
    .fetch_one(&mut *tx)
    .await?;
    let mut inviter = Project::load(tx, id, creator).await?;
    if inviter.grantable(&roles).await.is_err() {
        return Err(MISSING);
    }
    let mut tx = inviter.tx;
    let member: Uuid = sqlx::query_scalar(
        "INSERT INTO project_members(project_id,user_id) VALUES($1,$2) RETURNING id",
    )
    .bind(id)
    .bind(h.user)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO member_roles SELECT $1,$2,unnest($3::uuid[])")
        .bind(id)
        .bind(member)
        .bind(roles)
        .execute(&mut *tx)
        .await?;
    let mut p = Project::load(tx, id, h.user).await?;
    p.emit(ev::MEMBER_JOINED, "member", member, json!({}))
        .await?;
    p.finish(json!({"id":member,"project_id":id})).await
}

// Only a GitHub owner/name crosses the shared API. Never store a local path or remote URL.
fn validate_repo(value: Option<&str>) -> ResultApi<()> {
    let Some(value) = value else { return Ok(()) };
    let (owner, name) = value.split_once('/').ok_or(INVALID)?;
    if owner.is_empty()
        || owner.len() > 39
        || owner.starts_with('-')
        || owner.ends_with('-')
        || !owner
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        || matches!(name, "" | "." | "..")
        || name.len() > 100
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err(INVALID);
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RepositoryChange {
    expected: Value,
    game_repo: Value,
}

async fn repository(
    State(a): State<App>,
    h: Human,
    Path(id): Path<Uuid>,
    Json(change): Json<RepositoryChange>,
) -> ResultApi {
    let mut p = Project::open(&a.db, id, h, true).await?;
    p.require(perm::PROJECT_ADMIN)?;
    let expected: Option<String> = decode(change.expected)?;
    let next: Option<String> = decode(change.game_repo)?;
    validate_repo(next.as_deref())?;
    let updated = sqlx::query(
        "UPDATE projects SET game_repo=$2 WHERE id=$1 AND game_repo IS NOT DISTINCT FROM $3",
    )
    .bind(id)
    .bind(&next)
    .bind(&expected)
    .execute(&mut *p.tx)
    .await?;
    if updated.rows_affected() == 0 {
        return Err(CONFLICT);
    }
    if next != expected {
        p.emit(
            "project.repository_changed",
            "project",
            id,
            json!({"name":next}),
        )
        .await?;
    }
    p.finish(json!({"game_repo":next})).await
}
