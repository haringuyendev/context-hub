from sqlalchemy import Column, Integer, String
from sqlalchemy.orm import declarative_base

Base = declarative_base()


class Item(Base):
    __tablename__ = "items"
    id = Column(Integer, primary_key=True)
    name = Column(String)


def fetch_item(item_id):
    return Item.query.get(item_id)


def insert_item(payload):
    return Item(name=payload["name"])
