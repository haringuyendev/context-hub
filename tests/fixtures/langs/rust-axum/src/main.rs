use axum::Router;

mod handlers;
mod models;
mod repo;
mod service;

fn app(state: handlers::AppState) -> Router {
    Router::new().nest("/api", handlers::routes()).with_state(state)
}
