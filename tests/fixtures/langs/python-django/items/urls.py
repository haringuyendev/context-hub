from django.urls import path

from items import views

urlpatterns = [
    path("items/<int:item_id>/", views.read_item),
    path("items/", views.create_item),
]
