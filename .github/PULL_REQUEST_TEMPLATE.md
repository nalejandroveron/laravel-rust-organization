## Summary

- What changed and why?

## Checklist

- [ ] `cargo fmt --all -- --check` passes
- [ ] `cargo clippy --workspace --all-targets -- -D warnings` passes
- [ ] `cargo test --workspace --all-targets && cargo test --workspace --doc` passes
- [ ] `RUSTDOCFLAGS="-Dwarnings" cargo doc --workspace --no-deps --features laravel-rust-organization/database-sqlite` passes
- [ ] Added or updated tests covering new behavior
- [ ] Updated `README.md` / doc comments if public APIs changed
