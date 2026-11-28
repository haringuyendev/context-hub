use crate::repo::ItemRepo;

pub struct ItemService {
    repo: ItemRepo,
}

impl ItemService {
    pub fn get(&self, id: u32) -> String {
        self.repo.find(id)
    }

    pub fn create(&self, name: String) -> String {
        ItemRepo::insert(name)
    }
}
