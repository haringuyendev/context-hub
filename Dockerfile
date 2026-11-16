FROM oven/bun:1
WORKDIR /app
COPY package.json bun.lock ./
# tree-sitter-c-sharp's postinstall stays blocked (not in trustedDependencies): the server never parses C#.
RUN bun install --frozen-lockfile --production
# src imports shared code from engine (secrets, types), so engine must be present.
COPY src ./src
COPY engine ./engine
ENV CTXHUB_DATA=/data PORT=7777
EXPOSE 7777
CMD ["bun", "src/server.ts"]
