import { Router } from "express";
import { orderService } from "@/services/order-service";

export const ordersRouter = Router();

ordersRouter.get("/", async (_req, res) => {
  res.json(await orderService.list());
});

ordersRouter.post("/", async (req, res) => {
  const order = await orderService.create(req.body.item, req.body.qty);
  res.status(201).json(order);
});
