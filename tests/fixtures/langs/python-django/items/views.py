from django.views.decorators.http import require_GET, require_POST

from items.services import load_item, store_item


@require_GET
def read_item(request, item_id):
    return load_item(item_id)


@require_POST
def create_item(request):
    return store_item(request.POST)
