use crate::service::ItemService;
use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use std::sync::Arc;

#[derive(Clone)]
pub struct AppState {
    pub items: Arc<ItemService>,
}

pub fn routes() -> Router<AppState> {
    Router::new().route("/items/{id}", get(read_item)).route("/items", post(create_item))
}

async fn read_item(State(state): State<AppState>, Path(id): Path<u32>) -> Json<String> {
    Json(state.items.get(id))
}

async fn create_item(State(state): State<AppState>, Json(name): Json<String>) -> Json<String> {
    Json(state.items.create(name))
}
