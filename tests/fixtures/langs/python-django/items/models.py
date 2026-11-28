from django.db import models


class Item(models.Model):
    name = models.CharField(max_length=80)


def fetch_item(item_id):
    return Item.objects.get(pk=item_id)


def insert_item(payload):
    return Item.objects.create(name=payload["name"])
