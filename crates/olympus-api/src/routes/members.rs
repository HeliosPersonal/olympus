use crate::{app::AppState, auth::config::AuthConfig};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use olympus_core::{
    domain::actor::Actor,
    ids::{MemberId, ProjectId, new_id},
    storage::audit::{NewAudit, append},
};
use serde::Deserialize;
use subtle::ConstantTimeEq;

fn error(status: StatusCode, code: &str) -> Response {
    (
        status,
        Json(serde_json::json!({"error":{"code":code,"message":code}})),
    )
        .into_response()
}
async fn owner(
    state: &AppState,
    config: Option<&AuthConfig>,
    headers: &HeaderMap,
) -> Result<MemberId, Response> {
    use sha2::{Digest, Sha256};
    let value = headers
        .get("cookie")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| {
            v.split(';')
                .filter_map(|s| s.trim().split_once('='))
                .find(|(k, _)| *k == "olympus_session")
                .map(|(_, v)| v)
        })
        .ok_or_else(|| error(StatusCode::UNAUTHORIZED, "unauthenticated"))?;
    let hash = Sha256::digest(value.as_bytes()).to_vec();
    let row: Option<(uuid::Uuid,String,String)> = sqlx::query_as("SELECT m.id,m.role::text,s.csrf_token FROM session s JOIN member m ON m.id=s.member_id WHERE s.token_hash=$1 AND s.revoked_at IS NULL AND s.expires_at>$2 AND m.status='active'").bind(hash).bind(state.clock.now()).fetch_optional(&state.pool).await.map_err(|_| error(StatusCode::INTERNAL_SERVER_ERROR,"internal_error"))?;
    let (id, role, csrf) = row.ok_or_else(|| error(StatusCode::UNAUTHORIZED, "unauthenticated"))?;
    let id = MemberId::from_uuid(id);
    let origin_ok = config
        .and_then(|c| c.public_origin.as_deref())
        .is_some_and(|origin| Some(origin) == headers.get("origin").and_then(|v| v.to_str().ok()));
    let csrf_ok = headers
        .get("x-csrf-token")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| bool::from(csrf.as_bytes().ct_eq(v.as_bytes())));
    if !origin_ok || !csrf_ok {
        return Err(error(StatusCode::FORBIDDEN, "csrf_failed"));
    }
    if role != "owner" {
        return Err(error(StatusCode::FORBIDDEN, "forbidden"));
    }
    Ok(id)
}
#[derive(Deserialize)]
pub struct CreateMember {
    issuer: String,
    subject: String,
    display_name: String,
    role: String,
    project_ids: Vec<ProjectId>,
}
pub async fn create(
    State(state): State<AppState>,
    config: Option<axum::Extension<AuthConfig>>,
    headers: HeaderMap,
    Json(body): Json<CreateMember>,
) -> Response {
    let actor = match owner(&state, config.as_deref(), &headers).await {
        Ok(actor) => actor,
        Err(response) => return response,
    };
    if body.role != "observer"
        || body.issuer.is_empty()
        || body.subject.is_empty()
        || body.display_name.is_empty()
        || body.display_name.chars().count() > 100
    {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request");
    }
    let mut tx = match state.pool.begin().await {
        Ok(tx) => tx,
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let id = new_id();
    if sqlx::query(
        "INSERT INTO member(id,issuer,subject,display_name,role) VALUES ($1,$2,$3,$4,'observer')",
    )
    .bind(id)
    .bind(&body.issuer)
    .bind(&body.subject)
    .bind(&body.display_name)
    .execute(&mut *tx)
    .await
    .is_err()
    {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
    }
    for project in body.project_ids {
        if sqlx::query("INSERT INTO project_grant(member_id,project_id) VALUES ($1,$2)")
            .bind(id)
            .bind(project.as_uuid())
            .execute(&mut *tx)
            .await
            .is_err()
        {
            return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_project");
        }
    }
    let audit = NewAudit {
        project_id: None,
        actor: Actor::Owner(actor),
        event_name: "auth.member.created",
        payload: serde_json::json!({"member_id":id.to_string()}),
        occurred_at: state.clock.now(),
    };
    if append(&mut tx, &audit).await.is_err() || tx.commit().await.is_err() {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
    }
    (StatusCode::CREATED,Json(serde_json::json!({"member":{"id":id.to_string(),"display_name":body.display_name,"role":"observer","status":"active"}}))).into_response()
}
pub async fn revoke(
    State(state): State<AppState>,
    config: Option<axum::Extension<AuthConfig>>,
    headers: HeaderMap,
    Path(id): Path<MemberId>,
) -> Response {
    let actor = match owner(&state, config.as_deref(), &headers).await {
        Ok(actor) => actor,
        Err(response) => return response,
    };
    if actor == id {
        return error(StatusCode::CONFLICT, "owner_is_immutable");
    }
    let mut tx = match state.pool.begin().await {
        Ok(tx) => tx,
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let now = state.clock.now();
    if sqlx::query("UPDATE member SET status='revoked',revoked_at=$2,updated_at=$2 WHERE id=$1 AND role='observer'").bind(id.as_uuid()).bind(now).execute(&mut *tx).await.is_err() || sqlx::query("UPDATE session SET revoked_at=$2 WHERE member_id=$1 AND revoked_at IS NULL").bind(id.as_uuid()).bind(now).execute(&mut *tx).await.is_err() {return error(StatusCode::INTERNAL_SERVER_ERROR,"internal_error");}
    let audit = NewAudit {
        project_id: None,
        actor: Actor::Owner(actor),
        event_name: "auth.member.revoked",
        payload: serde_json::json!({"member_id":id.to_string()}),
        occurred_at: now,
    };
    if append(&mut tx, &audit).await.is_err() || tx.commit().await.is_err() {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
    }
    StatusCode::NO_CONTENT.into_response()
}

#[derive(Deserialize)]
pub struct RoleChange {
    role: String,
    project_ids: Vec<ProjectId>,
}
pub async fn change_role(
    State(state): State<AppState>,
    config: Option<axum::Extension<AuthConfig>>,
    headers: HeaderMap,
    Path(id): Path<MemberId>,
    Json(body): Json<RoleChange>,
) -> Response {
    let actor = match owner(&state, config.as_deref(), &headers).await {
        Ok(actor) => actor,
        Err(response) => return response,
    };
    if actor == id {
        return error(StatusCode::CONFLICT, "owner_is_immutable");
    }
    if body.role != "observer" {
        return error(StatusCode::UNPROCESSABLE_ENTITY, "invalid_request");
    }
    let mut tx = match state.pool.begin().await {
        Ok(tx) => tx,
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    };
    let role: Result<Option<String>, _> =
        sqlx::query_scalar("SELECT role::text FROM member WHERE id=$1 FOR UPDATE")
            .bind(id.as_uuid())
            .fetch_optional(&mut *tx)
            .await;
    match role {
        Ok(Some(role)) if role == "observer" => {}
        Ok(Some(_)) => return error(StatusCode::CONFLICT, "owner_is_immutable"),
        Ok(None) => return error(StatusCode::NOT_FOUND, "member_not_found"),
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error"),
    }
    let old:Vec<ProjectId>=match sqlx::query_scalar("SELECT project_id FROM project_grant WHERE member_id=$1 AND revoked_at IS NULL ORDER BY project_id").bind(id.as_uuid()).fetch_all(&mut *tx).await {Ok(old)=>old.into_iter().map(ProjectId::from_uuid).collect(),Err(_)=>return error(StatusCode::INTERNAL_SERVER_ERROR,"internal_error")};
    if sqlx::query(
        "UPDATE project_grant SET revoked_at=$2 WHERE member_id=$1 AND revoked_at IS NULL",
    )
    .bind(id.as_uuid())
    .bind(state.clock.now())
    .execute(&mut *tx)
    .await
    .is_err()
    {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
    }
    for project in &body.project_ids {
        if sqlx::query("INSERT INTO project_grant(member_id,project_id) VALUES ($1,$2) ON CONFLICT (member_id,project_id) DO UPDATE SET revoked_at=NULL").bind(id.as_uuid()).bind(project.as_uuid()).execute(&mut *tx).await.is_err() {return error(StatusCode::UNPROCESSABLE_ENTITY,"invalid_project");}
    }
    let audit = NewAudit {
        project_id: None,
        actor: Actor::Owner(actor),
        event_name: "auth.member.role_changed",
        payload: serde_json::json!({"member_id":id,"old":{"role":"observer","project_ids":old},"new":{"role":"observer","project_ids":body.project_ids}}),
        occurred_at: state.clock.now(),
    };
    if append(&mut tx, &audit).await.is_err() || tx.commit().await.is_err() {
        return error(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
    }
    StatusCode::NO_CONTENT.into_response()
}
