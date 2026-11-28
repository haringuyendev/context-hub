from flask import Blueprint

from shop.services import load_item, store_item

bp = Blueprint("items", __name__, url_prefix="/api/items")


@bp.route("/<int:item_id>")
def read_item(item_id):
    return load_item(item_id)


@bp.route("/", methods=["POST"])
def create_item():
    return store_item({})
