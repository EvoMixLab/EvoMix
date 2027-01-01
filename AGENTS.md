# EvoMix guide

EvoMix is an AI agent workbench. A native client runs coding agents on your own computers. A server connects people and devices through groups, remote control and sharing.

This guide is for people and agents. The [issues](https://github.com/EvoMixLab/EvoMix/issues) and [milestones](https://github.com/EvoMixLab/EvoMix/milestones) hold the plan. Read the [architecture](https://github.com/EvoMixLab/EvoMix/issues/1) before your first change.

Notes for one machine are in `CLAUDE.local.md`, which Git ignores. A separate worktree does not contain it, so read it in the main checkout.

## Rules

1. **Start with an issue.** Every change reaches `main` through a branch and a pull request. Do not push to `main`.
2. **Keep the repository small.** Commit only what the project needs now. Specifications, plans and notes go in issues.
3. **The bot writes to GitHub.** Commits, pushes, issues, pull requests and comments are made as `evomix-bot[bot]`, never with a personal login. If the bot lacks a permission, stop and ask for it.
4. **The owner approves every merge.** The owner is the maintainer of the EvoMixLab organization. Approval covers that pull request only.
5. **No silent fallbacks.** When something cannot work, return an error the user can act on. A default, retry or degraded path that hides a failure needs the owner's agreement in the issue first.
6. **Report only what you ran.** Say which checks passed, which failed and which you skipped. Do not weaken or delete a test to make it pass.
7. **No secrets.** Keys, tokens and `.env` files stay out of the repository, logs and tests.
8. **Respect licenses.** Write our own code. Code from another project needs the owner's agreement, and keeps its license and copyright notices.

## Workflow

| Step | What to do |
|---|---|
| Design | Settle scope and approach with `superpowers:brainstorming`, then fill in the feature specification in the issue. The owner approves it before anyone writes code. |
| Plan | Break the work into small tasks with `superpowers:writing-plans`, and post the plan as a comment on the issue. |
| Build | Branch from the latest `main` in a separate worktree, for example `feat/12-session-list`. Write the failing test first, then the code. |
| Review | Open a pull request that starts with `Closes #12`, and have it reviewed as described below. |
| Merge | Once the review and all checks on GitHub have passed and the owner approves, squash and merge. Run the acceptance criteria on `main` and post the results in the issue. |

Work without product behavior, such as tooling, goes straight to Build. Commit messages follow [Conventional Commits](https://www.conventionalcommits.org). Keep the project board up to date.

### Review

1. Give the issue, the pull request and this guide to a new sub-agent that has not seen the work. It only reads and runs checks.
2. It reports Critical, Important and Minor findings. Each one has a `file:line`, a way to trigger it and what goes wrong.
3. Check every finding yourself. Fix the real Critical and Important ones, and say why you rejected the others.
4. Post the result on the pull request, with the full commit it covers. A new commit needs a new review.
5. A review passes when no real Critical or Important finding of any round is still open. Fix and review again until the newest commit has passed both its review and all checks on GitHub. Do not merge before that.

## Commands

Run these in the repository root. GitHub runs all of them except the two `run` commands on every pull request, as set up in `.github/workflows/checks.yml`.

The server and the shared code need Rust 1.94 or later. `evomix-host` compiles SQLite, so it also needs a C compiler. The server and its tests also need PostgreSQL 18 and Redis 8. The database in `DATABASE_URL` has to exist. Each test also creates one of its own, so the PostgreSQL role must be allowed to do that. The names are the same every time, so two test runs at once need two PostgreSQL servers:

```bash
export DATABASE_URL=postgres://user:password@127.0.0.1:5432/evomix
export REDIS_URL=redis://127.0.0.1:6379
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
LISTEN_ADDRESS=127.0.0.1:8080 cargo run -p evomix-server
```

The tests that measure how fast a terminal is do not run on GitHub. Their numbers only count on a computer that has nothing else to do:

```bash
cargo test -p evomix-host --release --test terminal_speed -- --ignored --nocapture --test-threads=1
```

The app needs [nsh](https://nsh.dev/docs/installation) 0.11.1, Rust 1.97 or later and npm. Running it also needs macOS 14 or later. Install its packages first. The first build compiles nsh and takes several minutes:

```bash
npm ci --prefix client
nsh check client
nsh test client
nsh run client
```

The app's Rust module is a Cargo workspace of its own, so check it separately:

```bash
cargo fmt --check --manifest-path client/ext/evomix-native/Cargo.toml
cargo clippy --all-targets --manifest-path client/ext/evomix-native/Cargo.toml -- -D warnings
```

Its lock file also lists the dependencies of `evomix-host` and `evomix-protocol`. A pull request that changes them updates this file too. Otherwise the App job fails for everybody after the merge:

```bash
cargo metadata --format-version 1 --manifest-path client/ext/evomix-native/Cargo.toml > /dev/null
```

## Code

| Unit | Review above | Hard limit |
|---|---:|---:|
| Source file | 300 lines | 500 lines |
| Function | 40 lines | 80 lines |
| UI component | 80 lines | 150 lines |
| Function parameters | 5 | 6 |

Generated files and lockfiles do not count. Split code where responsibilities differ, not to satisfy the numbers.

- **Comments** explain traps that the code cannot show, in one sentence. Do not describe what the code does.
- **Names** say what a thing is. No single-letter variables.
- **Rust**: `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` pass. No `unwrap` or `expect` on anything that can fail at run time. Async code never blocks a worker thread.
- **TypeScript**: strict mode, with no `any` and no `@ts-ignore`. Validate data that crosses a boundary.
- **nsh**: draw our screens with native views. A web view may show web content, but never our interface. Look APIs up in the [documentation](https://nsh.dev/docs) and the generated `client/.nsh/types/`, because nsh changes quickly. Stay on the stable release that `client/nsh.json` pins. Upgrade it in a pull request of its own, after reading the breaking changes of every release in between.
