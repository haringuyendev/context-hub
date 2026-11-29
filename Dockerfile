FROM rust:1.90-bookworm AS build
WORKDIR /src
COPY hub ./hub
RUN cd hub && cargo build --release -p ctxhub

FROM debian:bookworm-slim
COPY --from=build /src/hub/target/release/ctxhub /usr/local/bin/ctxhub
ENV CTXHUB_DATA=/data PORT=7777
EXPOSE 7777
CMD ["ctxhub", "serve"]
