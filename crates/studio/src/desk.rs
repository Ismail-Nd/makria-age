//! Project-scoped desktop snapshot. Mutation permissions remain enforced by each API.
use super::*;

pub async fn snapshot(State(app): State<App>, h: Human, Path(id): Path<Uuid>) -> ResultApi {
    let mut p = Project::open(&app.db, id, h, false).await?;
    let (blocked, unsupervised, limit) = (
        coordination::BLOCKED,
        coordination::UNSUPERVISED,
        coordination::MESSAGES_WITHOUT_HUMAN,
    );
    let mut data=sqlx::query_scalar::<_,Value>(&format!(
        "SELECT jsonb_build_object(
        'game_repo',(SELECT game_repo FROM projects WHERE id=$1),
        'tasks',ARRAY(SELECT to_jsonb(t)||jsonb_build_object('dependencies',ARRAY(
            SELECT depends_on_task_id FROM task_dependencies WHERE task_id=t.id),
            'documents',ARRAY(SELECT artifact_id FROM task_documents WHERE task_id=t.id),
            'blocked',{blocked},'needs_person',{unsupervised}>={limit} AND NOT t.discussion_closed AND t.status NOT IN ('done','cancelled'))
            FROM tasks t WHERE project_id=$1 ORDER BY priority DESC,created_at DESC),
        'agents',ARRAY(SELECT jsonb_build_object('id',id,'handle',handle,'owner',owner_member_id,'status',status)
            FROM agents WHERE project_id=$1 ORDER BY handle),
        'members',ARRAY(SELECT jsonb_build_object('id',m.id,'name',u.name,
            'role_ids',ARRAY(SELECT role_id FROM member_roles WHERE member_id=m.id),'roles',ARRAY(
            SELECT r.name FROM member_roles mr JOIN roles r ON r.id=mr.role_id WHERE mr.member_id=m.id))
            FROM project_members m JOIN users u ON u.id=m.user_id WHERE m.project_id=$1 AND m.status='active' ORDER BY u.name),
        'roles',ARRAY(SELECT jsonb_build_object('id',id,'name',name) FROM roles WHERE project_id=$1 ORDER BY name),
        'runs',ARRAY(SELECT jsonb_build_object('id',r.id,'title',t.title,'agent',a.handle,'owner',a.owner_member_id,
            'status',r.status,'question',r.question,'summary',coalesce(r.summary,r.failure_reason),'task',r.task_id,
            'attempt',r.attempt,'retried',EXISTS(SELECT FROM agent_runs n WHERE n.retry_of=r.id))
            FROM agent_runs r JOIN agents a ON a.id=r.agent_id JOIN tasks t ON t.id=r.task_id
            WHERE r.project_id=$1 ORDER BY r.status='awaiting_input' DESC,r.created_at DESC LIMIT 50),
        'docs',ARRAY(SELECT jsonb_build_object('id',a.id,'title',a.title,'key',a.key,'kind',a.type,
            'version',v.version,'body',v.content_md,'status',v.status,'agentOwner',g.owner_member_id,
            'author',coalesce('@'||g.handle,u.name)) FROM artifacts a
            LEFT JOIN artifact_versions v ON v.artifact_id=a.id LEFT JOIN agents g ON g.id=v.author_agent_id
            LEFT JOIN project_members m ON m.id=v.author_member_id LEFT JOIN users u ON u.id=m.user_id
            WHERE a.project_id=$1 ORDER BY v.created_at DESC),
        'requests',ARRAY(SELECT jsonb_build_object('id',r.id,'title',r.title,'needs',r.needs,'task',r.task_id,
            'from',f.handle,'to',g.handle,'owner',g.owner_member_id,'asker',f.owner_member_id) FROM dependency_requests r
            JOIN agents f ON f.id=r.from_agent_id JOIN agents g ON g.id=r.to_agent_id
            JOIN tasks t ON t.id=r.task_id AND t.status NOT IN ('done','cancelled')
            WHERE r.project_id=$1 AND r.status='open' ORDER BY r.created_at),
        'notices',ARRAY(SELECT jsonb_build_object('id',d.id,'task',d.task_id,'agent',a.handle,'text',d.notice)
            FROM event_deliveries d JOIN agents a ON a.id=d.agent_id WHERE d.project_id=$1
            AND a.owner_member_id=$2 AND d.notice IS NOT NULL AND d.dismissed_at IS NULL
            AND NOT EXISTS(SELECT FROM agent_runs r WHERE r.task_id=d.task_id AND r.started_at>d.created_at) ORDER BY d.created_at DESC LIMIT 50),
        'activity',ARRAY(SELECT jsonb_build_object('id',id,'kind',type,'at',occurred_at,
            'detail',coalesce(payload->>'title',payload->>'name',payload->>'handle'),'actor',actor_id)
            FROM events WHERE project_id=$1 ORDER BY id DESC LIMIT 60))"))
        .bind(id).bind(p.member).fetch_one(&mut *p.tx).await?;
    data["changes"] = json!(changes::recent(&mut p).await?);
    data["studio_url"] = json!(app.config.studio_url);
    data["member"] = json!(p.member);
    data["permissions"] = json!(p.permissions);
    Ok(Json(data))
}
