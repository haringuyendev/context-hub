FROM oven/bun:1
RUN apt-get update && apt-get install -y --no-install-recommends git && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY package.json bun.lock* ./
RUN bun install --frozen-lockfile --production
COPY src ./src
ENV CTXHUB_ROOT=/data/hub PORT=7777
EXPOSE 7777
CMD ["bun", "src/server.ts"]
