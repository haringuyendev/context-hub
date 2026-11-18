export type Order = { id: number; item: string; qty: number };

export class OrderService {
  private orders: Order[] = [];

  list(): Order[] {
    return this.orders;
  }

  async create(item: string, qty: number): Promise<Order> {
    const order = { id: this.orders.length + 1, item, qty };
    this.orders.push(order);
    return order;
  }
}

export const orderService = new OrderService();

export const totalQty = (orders: Order[]): number => orders.reduce((sum, o) => sum + o.qty, 0);

export function summarize(orders: Order[]): string {
  return `${orders.length} orders, ${totalQty(orders)} items`;
}
