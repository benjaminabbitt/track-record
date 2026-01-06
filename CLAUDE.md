<!-- SCM:BEGIN -->
@.scm/context.md
<!-- SCM:END -->

# Rust Development Guidelines

Project-specific: `CLAUDE.project.md` overrides these.

## TDD
- Red: Write failing test first, verify it fails correctly
- Green: Minimal code to pass, no extras
- Refactor: SOLID, remove duplication, improve naming
- Test naming: `test_<action>_<condition>_<result>` (snake_case)
- Integration tests: build/run actual binaries, mark slow with `#[ignore]`

## Tooling
- Version: Specify in Cargo.toml
- Test: `#[cfg(test)]` inline, `tests/*.rs` integration
- Acceptance: cucumber-rs with `tests/acceptance/features/*.feature`
- Lint: clippy
- Format: rustfmt
- Audit: cargo-audit
- Logging: tracing
- Task runner: just (justfile)
- Git hooks: lefthook

## Project Structure
```
project/
├── src/
│   ├── lib.rs
│   ├── logmsg.rs
│   ├── errmsg.rs
│   └── module.rs (tests inline)
├── tests/
│   ├── integration_test.rs
│   └── acceptance/features/*.feature
├── .devcontainer/
├── justfile
├── lefthook.yml
└── Cargo.toml
```

## Error Constants
```rust
pub mod errmsg {
    pub const DIVIDE_BY_ZERO: &str = "cannot divide by zero";
}

#[derive(Error, Debug)]
pub enum AppError {
    #[error("{}", errmsg::DIVIDE_BY_ZERO)]
    DivideByZero,
}
```

## Log Constants
```rust
pub const USER_CREATED: &str = "user_created";

info!(message = logmsg::USER_CREATED, username = %username);
```

## IoC Pattern
```rust
impl<R: UserRepository, E: EmailService> UserService<R, E> {
    pub fn new(user_repo: R, email_service: E) -> Self {
        Self { user_repo, email_service }
    }
}

pub type DefaultUserService = UserService<SqlUserRepository, SmtpEmailService>;

impl DefaultUserService {
    pub fn create(db: Database) -> Self {
        Self::new(SqlUserRepository::new(db), SmtpEmailService::new())
    }
}
```

## Memory
- Read-heavy: `Arc<RwLock<T>>`
- Write-heavy: `Arc<Mutex<T>>`
- Parameters: accept `&str`

## Concurrency
- Thread-safe operations
- Minimal lock hold times
- Consistent lock order, document ordering

## Error Handling
- Return `Result<T, E>`, use `?` operator
- NEVER `unwrap()`/`expect()` in library code
- Specific error types, fail fast with clear messages
- Log errors with context

## Code Quality
- `cargo fmt` before commit
- Fix all clippy warnings
- `///` doc comments explain WHY
- Low coupling, high cohesion
- Composition over inheritance
- Type annotations required

## Pre-commit
```
just lint && just fmt && just test
```
Fix all issues before committing.

## Code Markers
- `TODO` - work needed
- `FIXME` - known bugs
- `NOTE` - important warnings
- `HACK` - non-ideal solutions

## Review Checklist
- Domain semantics correct
- No race conditions
- All inputs validated
- Errors documented
- Test coverage >80%
- Clear separation of concerns

## Security
- No secrets in code (use env vars)
- Validate external input
- Parameterized queries
- Updated dependencies
- Least privilege

## justfile
```just
TOP := `git rev-parse --show-toplevel`

test:
    cargo test

lint:
    cargo clippy -- -D warnings

fmt:
    cargo fmt

audit:
    cargo audit
```

## Communication
- State limitations immediately
- Ask when ambiguous, multiple approaches, or trade-offs need input
- Lead with key info, rationale last
- Cite sources for claims
- No sycophancy, be direct

## MCP Tasks
If available, use `CLAUDE.todo.md` for task tracking across sessions.
