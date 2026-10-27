#!/bin/sh
# Build medviet-context-hub.mcpb (Desktop Extension for Claude Desktop). Idempotent.
set -eu
cd "$(dirname "$0")/.."
npm install --prefix desktop mcp-remote@0.15.2 --omit=dev --no-audit --no-fund
npx --yes @anthropic-ai/mcpb@2.1.2 validate desktop/manifest.json
npx --yes @anthropic-ai/mcpb@2.1.2 pack desktop medviet-context-hub.mcpb
