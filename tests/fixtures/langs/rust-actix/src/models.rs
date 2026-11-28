use diesel::prelude::*;

#[derive(Queryable, Insertable)]
#[diesel(table_name = items)]
pub struct Item {
    pub id: u32,
    pub name: String,
}
