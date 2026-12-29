# Contributing to moments

We welcome bug reports, documentation fixes and pull requests. For a change
to the public API or to a numerical guarantee, please open an issue first
so we can agree on the behavior and a way to test it.

If a bug has security implications, please follow the
[security policy](SECURITY.md) before posting any details.

## Propose a change

Fork the repository and create a topic branch from the latest `main`.
Keep each pull request focused on one change. Sign every commit with
`git commit -S` using a signing key registered with GitHub. Check that
GitHub recognizes the signature before requesting review.

For a bug fix, include a regression test that fails on the previous version.
For a numerical change, explain the invariant that makes the result correct.
For example, show that adding and removing a batch recovers the original
statistics even when the intermediate sum rounds away the smaller terms.
Use small, synthetic inputs that anyone can share and reproduce.

## Check your work

Run the relevant checks from the repository root. The Rust workspace uses
Rust 1.86 or later. CI also checks formatting and lints on stable Rust.

```sh
cargo fmt --all -- --check
cargo test --locked --workspace
cargo test --locked --workspace --release
cargo clippy --locked --workspace --all-targets -- -D warnings -D clippy::missing_errors_doc
RUSTDOCFLAGS="-D warnings -D missing-docs" cargo doc --locked --workspace --no-deps
```

For binding changes, follow the [C](../ffi/README.md),
[C++](../ffi/CPP.md) or [Python](../python/README.md) guide. Mention
the platforms and tests you ran and any checks you could not run locally.

Open the pull request against `main`. A maintainer reviews changes from
forks before authorizing CI. The `native-ci` and `python-ci` checks cover
the native and Python test matrices. Keep the branch up to date and resolve
review conversations before merging. Release tags and registry uploads are
the maintainer's responsibility.
