//! Bearer authentication of the /api routes and the role gate (`devOnly` of src/api.ts).
use crate::api::{http, ApiError};
use crate::app::AppState;
use axum::extract::{Request, State};
use axum::http::header::AUTHORIZATION;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use ctxhub_store::auth::{require_role, user_by_token, Role, User};

/// Puts the signed-in user in the request, or answers 401 `unauthorized` (the same body for no token, a wrong one and a revoked one).
pub async fn authenticate(State(state): State<AppState>, mut req: Request, next: Next) -> Response {
    let bearer = req
        .headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let store = state.store.clone();
    let found = tokio::task::spawn_blocking(move || user_by_token(&store, &bearer)).await;
    match found {
        Ok(Ok(Some(user))) => {
            req.extensions_mut().insert(user);
            next.run(req).await
        }
        Ok(Ok(None)) => http(401, "unauthorized").into_response(),
        Ok(Err(e)) => ApiError::from(e).into_response(),
        Err(e) => ApiError::from(anyhow::Error::from(e)).into_response(),
    }
}

/// 403 `role <role> không được phép` unless the user is a dev or an admin.
pub fn dev_only(user: &User) -> Result<(), ApiError> {
    Ok(require_role(user, &[Role::Dev, Role::Admin])?)
}
