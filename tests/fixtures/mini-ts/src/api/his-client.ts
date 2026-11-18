import { summarize } from "@/services/order-service";
import type { Order } from "@/services/order-service";

const BASE_URL = "http://his.example.test";

export async function sendPrescription(orders: Order[]): Promise<Response> {
  const note = summarize(orders);
  return fetch(`${BASE_URL}/api/M02F00720/CUPrescription`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ note, orders }),
  });
}
