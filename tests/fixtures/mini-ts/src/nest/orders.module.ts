import { Module } from "@nestjs/common";
import { OrderService } from "../services/order-service";
import { OrdersController } from "./orders.controller";

@Module({
  controllers: [OrdersController],
  providers: [OrderService],
})
export class OrdersModule {}
