use crate::service::ItemService;
use actix_web::{get, post, web, HttpResponse, Responder};

#[get("/items/{id}")]
async fn read_item(svc: web::Data<ItemService>, path: web::Path<u32>) -> impl Responder {
    HttpResponse::Ok().json(svc.get(path.into_inner()))
}

#[post("/items")]
async fn create_item(svc: web::Data<ItemService>, body: web::Json<String>) -> impl Responder {
    HttpResponse::Created().json(svc.create(body.into_inner()))
}
