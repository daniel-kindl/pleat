# Contributing

- Read [AGENTS.md](AGENTS.md) for the commands and rules, and
  [docs/spec.md](docs/spec.md) for the approved requirements.
- Commits and pull request titles use Conventional Commits:
  `type(scope): description`, 50 characters or fewer, imperative.
  Types: `feat`, `fix`, `docs`, `refactor`, `test`, `perf`, `build`, `ci`,
  `chore`.
- One topic per pull request. Pull requests are squash-merged.
- Write a failing test first for each behavior change and bug fix.
- Every CI check must pass. Warnings are errors. Suppress a lint only on one
  line, with a comment that gives the reason.
- Name the requirement IDs (R-NNN) a change implements and update
  [docs/evidence.md](docs/evidence.md) when a check exists or runs.
