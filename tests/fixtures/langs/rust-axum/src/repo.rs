use crate::models::Item;

pub struct ItemRepo;

impl ItemRepo {
    pub fn find(&self, id: u32) -> String {
        let item = Item { id, name: String::from("x") };
        item.name
    }

    pub fn insert(name: String) -> String {
        let item = Item { id: 0, name };
        item.name
    }
}
