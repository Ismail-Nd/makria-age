use super::*;
use contracts::TaskStatus;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/projects/{p}/tasks", get(list).post(create))
        .route("/tasks/{t}", get(task).patch(update).delete(remove))
        .route("/tasks/{t}/dependencies", post(depend))
        .route("/tasks/{t}/dependencies/{d}", axum::routing::delete(unlink))
}

pub async fn access(a: &App, h: Human, t: Uuid, write: bool) -> ResultApi<Project> {
    let id = sqlx::query_scalar("SELECT project_id FROM tasks WHERE id=$1")
        .bind(t)
        .fetch_one(&a.db)
        .await?;
    Project::open(&a.db, id, h, write).await
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct TaskInput {
    title: Option<String>,
    description: Option<String>,
    acceptance_criteria: Option<String>,
    status: Option<TaskStatus>,
    priority: Option<i32>,
    assignee_member_id: Option<Uuid>,
    assignee_agent_id: Option<Uuid>,
    unassign: bool,
}

impl TaskInput {
    fn assigned(&self) -> bool {
        self.unassign || self.assignee_member_id.is_some() || self.assignee_agent_id.is_some()
    }
    fn validate(&self, p: &Project, create: bool) -> ResultApi<()> {
        if self.assigned() {
            p.require(perm::TASK_ASSIGN)?;
            if [
                self.unassign,
                self.assignee_member_id.is_some(),
                self.assignee_agent_id.is_some(),
            ]
            .into_iter()
            .filter(|b| *b)
            .count()
                > 1
            {
                return Err(INVALID);
            }
        }
        if let Some(title) = &self.title {
            nonempty(title)?
        }
        if create
            || !self.assigned()
            || self.title.is_some()
            || self.description.is_some()
            || self.acceptance_criteria.is_some()
            || self.status.is_some()
            || self.priority.is_some()
        {
            p.require(perm::TASK_CREATE)?;
        }
        Ok(())
    }
}

async fn create(
    State(a): State<App>,
    h: Human,
    Path(id): Path<Uuid>,
    Json(b): Json<TaskInput>,
) -> ResultApi {
    let mut p = Project::open(&a.db, id, h, true).await?;
    b.validate(&p, true)?;
    let assigned = b.assigned();
    let (t,v):(Uuid,Value)=sqlx::query_as(
            "WITH n AS (UPDATE projects SET next_task=next_task+1 WHERE id=$1 RETURNING next_task-1
             AS num)
             INSERT INTO
             tasks(project_id,key,title,description,acceptance_criteria,status,priority,assignee_member_id,assignee_agent_id,created_by)
             SELECT $1,'MKR-'||num,$2,$3,$4,$5,$6,$7,$8,$9 FROM n RETURNING id,to_jsonb(tasks)",
        )
        .bind(id).bind(b.title.ok_or(INVALID)?).bind(b.description.unwrap_or_default()).bind(b.acceptance_criteria.unwrap_or_default())
        .bind(wire(b.status.unwrap_or(TaskStatus::Backlog))).bind(b.priority.unwrap_or_default()).bind(b.assignee_member_id).bind(b.assignee_agent_id).bind(p.member)
        .fetch_one(&mut *p.tx).await?;
    p.emit(
        ev::TASK_CREATED,
        "task",
        t,
        json!({"title":v["title"],"key":v["key"]}),
    )
    .await?;
    if assigned {
        assignment_event(&mut p, t, &v).await?;
    }
    p.finish(v).await
}

async fn assignment_event(p: &mut Project, t: Uuid, v: &Value) -> ResultApi<()> {
    p.emit(
        ev::TASK_ASSIGNED,
        "task",
        t,
        json!({"title":v["title"],"agent":v["assignee_agent_id"],"member":v["assignee_member_id"]}),
    )
    .await
}

async fn update(
    State(a): State<App>,
    h: Human,
    Path(t): Path<Uuid>,
    Json(b): Json<TaskInput>,
) -> ResultApi {
    let mut p = access(&a, h, t, true).await?;
    b.validate(&p, false)?;
    let assigned = b.assigned();
    let was_done: bool =
        sqlx::query_scalar("SELECT status='done' FROM tasks WHERE project_id=$1 AND id=$2")
            .bind(p.id)
            .bind(t)
            .fetch_one(&mut *p.tx)
            .await?;
    let v:Value=sqlx::query_scalar(
            "UPDATE tasks SET title=coalesce($3,title),description=coalesce($4,description),
             acceptance_criteria=coalesce($5,acceptance_criteria),status=coalesce($6,status),priority=coalesce($7,priority),
             assignee_member_id=CASE WHEN $8 THEN $9 ELSE assignee_member_id END,
             assignee_agent_id=CASE WHEN $8 THEN $10 ELSE assignee_agent_id END,updated_at=now()
             WHERE project_id=$1 AND id=$2 RETURNING to_jsonb(tasks)",
        )
        .bind(p.id).bind(t).bind(b.title).bind(b.description).bind(b.acceptance_criteria).bind(b.status.map(wire)).bind(b.priority)
        .bind(assigned).bind(b.assignee_member_id).bind(b.assignee_agent_id).fetch_one(&mut *p.tx).await?;
    let kind = if b.status == Some(TaskStatus::Done) && !was_done {
        ev::TASK_COMPLETED
    } else {
        ev::TASK_UPDATED
    };
    p.emit(
        kind,
        "task",
        t,
        json!({"title":v["title"],"status":v["status"]}),
    )
    .await?;
    if assigned {
        assignment_event(&mut p, t, &v).await?;
    }
    agents::withdraw(&mut p, t).await?;
    p.finish(v).await
}

async fn remove(State(a): State<App>, h: Human, Path(t): Path<Uuid>) -> ResultApi {
    let mut p = access(&a, h, t, true).await?;
    p.require(perm::TASK_CREATE)?;
    let title: String =
        sqlx::query_scalar("DELETE FROM tasks WHERE project_id=$1 AND id=$2 RETURNING title")
            .bind(p.id)
            .bind(t)
            .fetch_one(&mut *p.tx)
            .await?;
    p.emit("task.deleted", "task", t, json!({"title":title}))
        .await?;
    p.finish(json!({"id":t})).await
}

async fn read(p: &mut Project, t: Option<Uuid>) -> ResultApi<Vec<Value>> {
    Ok(sqlx::query_scalar(
        "SELECT to_jsonb(t)||jsonb_build_object('dependencies',
        ARRAY(SELECT depends_on_task_id FROM task_dependencies d WHERE d.task_id=t.id)) FROM tasks t
        WHERE project_id=$1 AND ($2::uuid IS NULL OR id=$2) ORDER BY priority DESC,created_at",
    )
    .bind(p.id)
    .bind(t)
    .fetch_all(&mut *p.tx)
    .await?)
}

async fn list(State(a): State<App>, h: Human, Path(id): Path<Uuid>) -> ResultApi {
    let mut p = Project::open(&a.db, id, h, false).await?;
    Ok(Json(json!(read(&mut p, None).await?)))
}

async fn task(State(a): State<App>, h: Human, Path(t): Path<Uuid>) -> ResultApi {
    let mut p = access(&a, h, t, false).await?;
    Ok(Json(read(&mut p, Some(t)).await?.pop().ok_or(MISSING)?))
}

#[derive(Deserialize)]
struct Edge {
    depends_on_task_id: Uuid,
}

fn check_cycle(task: Uuid, dependency: Uuid, ancestors: &[Uuid]) -> ResultApi<()> {
    if task == dependency || ancestors.contains(&task) {
        Err(Error(StatusCode::CONFLICT, "dependency_cycle"))
    } else {
        Ok(())
    }
}

async fn depend(
    State(a): State<App>,
    h: Human,
    Path(t): Path<Uuid>,
    Json(edge): Json<Edge>,
) -> ResultApi {
    let mut p = access(&a, h, t, true).await?;
    p.require(perm::TASK_CREATE)?;
    let d = edge.depends_on_task_id;
    link(&mut p, t, d).await?;
    p.finish(json!({"depends_on_task_id":d,"added":true})).await
}

/// The task an accepted request creates, assigned to the agent that was asked.
pub async fn provide(p: &mut Project, title: &str, needs: &str, agent: Uuid) -> ResultApi<Uuid> {
    let (t, v): (Uuid, Value) = sqlx::query_as(
        "WITH n AS (UPDATE projects SET next_task=next_task+1 WHERE id=$1 RETURNING next_task-1 AS num)
             INSERT INTO tasks(project_id,key,title,description,status,assignee_agent_id,created_by)
             SELECT $1,'MKR-'||num,$2,$3,'ready',$4,$5 FROM n RETURNING id,to_jsonb(tasks)",
    )
    .bind(p.id)
    .bind(title)
    .bind(needs)
    .bind(agent)
    .bind(p.member)
    .fetch_one(&mut *p.tx)
    .await?;
    p.emit(
        ev::TASK_CREATED,
        "task",
        t,
        json!({"title":title,"key":v["key"]}),
    )
    .await?;
    assignment_event(p, t, &v).await?;
    Ok(t)
}

/// Make `t` wait for `d`, unless that would close a circle.
pub async fn link(p: &mut Project, t: Uuid, d: Uuid) -> ResultApi<()> {
    let reachable = sqlx::query_scalar(
        "WITH RECURSIVE upstream(id) AS (
             SELECT depends_on_task_id FROM task_dependencies WHERE project_id=$1 AND task_id=$2
             UNION SELECT e.depends_on_task_id FROM task_dependencies e JOIN upstream u ON
             u.id=e.task_id WHERE e.project_id=$1)
             SELECT id FROM upstream",
    )
    .bind(p.id)
    .bind(d)
    .fetch_all(&mut *p.tx)
    .await?;
    check_cycle(t, d, &reachable)?;
    sqlx::query("INSERT INTO task_dependencies VALUES($1,$2,$3)")
        .bind(p.id)
        .bind(t)
        .bind(d)
        .execute(&mut *p.tx)
        .await?;
    p.emit(
        ev::DEPENDENCY_CHANGED,
        "task",
        t,
        json!({"depends_on_task_id":d,"added":true}),
    )
    .await
}

async fn unlink(State(a): State<App>, h: Human, Path((t, d)): Path<(Uuid, Uuid)>) -> ResultApi {
    let mut p = access(&a, h, t, true).await?;
    p.require(perm::TASK_CREATE)?;
    sqlx::query(
        "DELETE FROM task_dependencies WHERE project_id=$1 AND task_id=$2 AND
             depends_on_task_id=$3 RETURNING task_id",
    )
    .bind(p.id)
    .bind(t)
    .bind(d)
    .fetch_one(&mut *p.tx)
    .await?;
    let v = json!({"depends_on_task_id":d,"added":false});
    p.emit(ev::DEPENDENCY_CHANGED, "task", t, v.clone()).await?;
    p.finish(v).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cycles_include_self_and_transitive_edges() {
        let (a, b, c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        assert!(check_cycle(a, a, &[]).is_err());
        assert!(check_cycle(a, b, &[c, a]).is_err());
        assert!(check_cycle(a, b, &[c]).is_ok());
    }
}
