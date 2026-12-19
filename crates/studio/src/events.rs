use super::*;
use axum::response::sse::{Event, KeepAlive, Sse};
use contracts::EventEnvelope;
use sqlx::postgres::PgListener;
use tokio::{
    sync::broadcast,
    time::{Duration, sleep},
};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/projects/{id}/events", get(feed))
        .route("/projects/{id}/stream", get(stream))
}
// A single listener wakes all interested streams. Notifications are only hints:
// cursors always read the durable log, including during reconnects and lag.
pub fn listen(db: PgPool) -> broadcast::Sender<Uuid> {
    let (tx, _) = broadcast::channel(128);
    let sender = tx.downgrade();
    tokio::spawn(async move {
        while !db.is_closed() && sender.upgrade().is_some() {
            if let Ok(mut listener) = PgListener::connect_with(&db).await
                && listener.listen("studio_events").await.is_ok()
            {
                while let Ok(n) = listener.recv().await {
                    let Some(out) = sender.upgrade() else { return };
                    if let Ok(id) = n.payload().parse() {
                        let _ = out.send(id);
                    }
                }
            }
            tracing::warn!("Listener disconnected, polling events");
            sleep(Duration::from_secs(5)).await;
        }
    });
    tx
}

#[derive(Deserialize)]
struct Page {
    cursor: Option<i64>,
    limit: Option<i64>,
}

async fn after(
    a: &App,
    h: Human,
    id: Uuid,
    cursor: i64,
    limit: i64,
) -> ResultApi<Vec<EventEnvelope>> {
    let mut p = Project::open(&a.db, id, h, false).await?;
    let rows=sqlx::query_scalar(
            "SELECT jsonb_build_object('id',id,'type',type,'project_id',project_id,
             'actor',jsonb_build_object('type',actor_type,'id',actor_id),
             'entity',jsonb_build_object('type',entity_type,'id',entity_id),'payload',payload,'occurred_at',occurred_at)
             FROM events WHERE project_id=$1 AND id>$2 ORDER BY id LIMIT $3",
        )
        .bind(id).bind(cursor).bind(limit).fetch_all(&mut *p.tx).await?;
    rows.into_iter().map(decode).collect()
}

async fn feed(
    State(a): State<App>,
    h: Human,
    Path(id): Path<Uuid>,
    Query(q): Query<Page>,
) -> ResultApi {
    let cursor = q.cursor.unwrap_or_default();
    let items = after(&a, h, id, cursor, q.limit.unwrap_or(50).clamp(1, 200)).await?;
    Ok(Json(
        json!({"events":items,"next_cursor":items.last().map_or(cursor,|e|e.id)}),
    ))
}

async fn stream(
    State(a): State<App>,
    h: Human,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Query(q): Query<Page>,
) -> ResultApi<Response> {
    let mut cursor = match headers.get("last-event-id") {
        Some(v) => v
            .to_str()
            .ok()
            .and_then(|s| s.parse().ok())
            .ok_or(INVALID)?,
        None => q.cursor.unwrap_or_default(),
    };
    let mut rx = a.wake.subscribe();
    let mut batch = after(&a, h, id, cursor, 100).await?;
    let stream = async_stream::stream! {
        loop {
            let full=batch.len()==100;
            for envelope in batch {
                cursor=envelope.id;
                let e=Event::default().id(cursor.to_string()).event(&envelope.event_type).json_data(&envelope).expect("serializable envelope");
                yield Ok::<_,std::convert::Infallible>(e);
            }
            if !full{
                let _=tokio::time::timeout(Duration::from_secs(3),async{
                    while let Ok(changed)=rx.recv().await{if changed==id{break}}
                }).await;
            }
            if h.expires<=chrono::Utc::now().timestamp(){break;}
            let Ok(next)=after(&a,h,id,cursor,100).await else{break;};
            batch=next;
        }
    };
    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response())
}
