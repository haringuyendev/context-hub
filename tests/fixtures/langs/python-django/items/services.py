from items.models import fetch_item, insert_item


def load_item(item_id):
    return fetch_item(item_id)


def store_item(payload):
    return insert_item(payload)
