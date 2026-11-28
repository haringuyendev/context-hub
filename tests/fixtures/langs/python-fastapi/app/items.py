from fastapi import APIRouter

from app.services import load_item, store_item

router = APIRouter(prefix="/items")


@router.get("/{item_id}")
async def read_item(item_id: int):
    return load_item(item_id)


@router.post("/")
def create_item(payload: dict):
    return store_item(payload)
