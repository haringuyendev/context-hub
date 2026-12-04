# Contributing to Context Hub

Thanks for considering a contribution. Context Hub is a Rust workspace with integrations for coding agents; focused, reproducible changes are easiest to review and maintain.

## Development setup

You need:

- Rust 1.90 or newer
- Git
- Bun (only for the TypeScript integration tests and benchmark tools)

```bash
git clone https://github.com/haringuyendev/context-hub.git
cd context-hub

cargo build --manifest-path hub/Cargo.toml --release
```

## Run the checks

Run these before opening a pull request:

```bash
cargo fmt --manifest-path hub/Cargo.toml --all -- --check
cargo clippy --manifest-path hub/Cargo.toml --workspace --all-targets -- -D warnings
cargo test --manifest-path hub/Cargo.toml --workspace

bun install --frozen-lockfile
CTXHUB_BIN=hub/target/release/ctxhub bun test
```

The same checks run in GitHub Actions for pushes to `master` and pull requests.

## Contribution guidelines

- Keep pull requests focused and explain the user-visible problem they solve.
- Add or update tests for behavior changes and regression fixes.
- Update the relevant README or documentation when changing CLI commands, MCP tools, configuration, APIs, or supported integrations.
- State which operating systems and coding-agent versions you tested.
- Do not commit real repositories, customer source code, API tokens, credentials, local databases, or generated binaries.
- Keep secret redaction, bounded tool responses, source references, and authorization checks intact when changing indexing or retrieval behavior.

## Report a security issue

Please do not report vulnerabilities in a public issue. Use GitHub's private vulnerability reporting for this repository.

## Where to start

- [README](README.md): product overview and quick start
- [Vietnamese README](README.vi.md)
- [Usage reference](docs/usage.vi.md)
- [Hook contracts and compatibility notes](docs/hook-contract.md)
- [Architecture and contributor notes](AGENTS.md)
