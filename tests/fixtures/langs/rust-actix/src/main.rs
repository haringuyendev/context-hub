use actix_web::{web, App, HttpServer};

mod handlers;
mod models;
mod repo;
mod service;

fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(web::scope("/api").service(handlers::read_item).service(handlers::create_item));
}

fn serve() {
    HttpServer::new(|| App::new().configure(configure));
}
