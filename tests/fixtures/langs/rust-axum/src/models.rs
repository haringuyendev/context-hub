#[derive(Debug, sqlx::FromRow)]
#[sqlx(rename_all = "snake_case")]
pub struct Item {
    pub id: u32,
    pub name: String,
}
