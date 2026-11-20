import { Body, Controller, Get, Post } from "@nestjs/common";
import { OrderService } from "../services/order-service";

@Controller("orders")
export class OrdersController {
  constructor(private readonly orders: OrderService) {}

  @Get()
  findAll() {
    return this.orders.list();
  }

  @Post()
  create(@Body() body: { item: string; qty: number }) {
    return this.orders.create(body.item, body.qty);
  }
}
