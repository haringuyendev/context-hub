import express from "express";
import { ordersRouter } from "./routes/orders";

export const app = express();

app.use(express.json());
app.use("/orders", ordersRouter);

app.get("/health", (_req, res) => {
  res.json({ ok: true });
});

export function start(port: number): void {
  app.listen(port);
}
