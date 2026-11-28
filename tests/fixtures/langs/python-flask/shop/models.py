from flask_sqlalchemy import SQLAlchemy

db = SQLAlchemy()


class Item(db.Model):
    id = db.Column(db.Integer, primary_key=True)
    name = db.Column(db.String(80))


def fetch_item(item_id):
    return Item.query.get(item_id)


def insert_item(payload):
    return Item(name=payload.get("name"))
