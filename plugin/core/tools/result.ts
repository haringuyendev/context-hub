export type ToolResult = { content: { type: "text"; text: string }[]; isError?: boolean };

export const ok = (text: string): ToolResult => ({ content: [{ type: "text", text }] });
export const fail = (text: string): ToolResult => ({ content: [{ type: "text", text }], isError: true });
export const byteLen = (s: string): number => Buffer.byteLength(s);
export const str = (v: unknown): string | undefined => (typeof v === "string" ? v : undefined);
