package shop;

import org.springframework.stereotype.Service;

@Service
public class ItemService {
    private final ItemRepository itemRepository;

    public ItemService(ItemRepository itemRepository) {
        this.itemRepository = itemRepository;
    }

    public Item load(Long id) {
        return itemRepository.findById(id).orElse(null);
    }

    public Item store(Item item) {
        return itemRepository.save(item);
    }
}
