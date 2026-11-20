/** The text form of a tool's `tool_response`: a string as is, MCP content blocks joined, anything else as JSON. */
export function responseText(response: unknown): string {
  if (typeof response === "string") return response;
  if (response === undefined || response === null) return "";
  const blocks = Array.isArray(response) ? response : (response as any)?.content;
  if (Array.isArray(blocks) && blocks.every((b) => b && typeof b === "object" && b.type === "text" && typeof b.text === "string")) {
    return blocks.map((b: { text: string }) => b.text).join("\n");
  }
  try { return JSON.stringify(response) ?? ""; } catch { return ""; }
}
