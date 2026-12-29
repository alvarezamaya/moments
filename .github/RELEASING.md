# Releasing moments

## Rehearse on main

Open **Actions → Release → Run workflow**, select `main`, leave the tag empty
and the Rust checkbox clear. The equivalent command from a checkout is

```sh
gh workflow run release.yml --ref main -f publish_tag= -f publish_crate=false
```

No tag, registry account or signing key is needed. Pushes and pull requests
run ordinary CI. Only a manual dispatch starts this workflow.

The rehearsal runs both CI workflows against the dispatch commit. It packages
the Rust crate, checks the four tested wheels and one source distribution, and
records their SHA-256 checksums in the summary and the candidate artifact.
Download the artifact, unpack it and run `shasum -a 256 -c SHA256SUMS` from
its root. The approval, registry and GitHub Release jobs should be skipped.

## Enable live releases later

You can rehearse while the repository is private. The workflow requires
a public repository for a live release. A local `cargo publish` can upload
`moments` to crates.io even while the repository is private.

Complete these steps when preparing the first public release.

1. Make the repository public. In **Settings → Environments**, configure
   `release` with a required reviewer. If you both dispatch and approve, leave
   **Prevent self-review** off. Restrict deployments for `release`, `crates-io`
   and `pypi` to the `main` branch. Protect release tags against changes.
2. Set the repository Actions variable `RELEASE_SSH_PUBLIC_KEY` to the
   single-line SSH **public** key used for release tags. Never store the
   private key or a registry token in the workflow.
3. On [PyPI](https://pypi.org/manage/account/publishing/), configure a
   pending Trusted Publisher for `moments-py`, owner `alvarezamaya`, repository
   `moments`, workflow `release.yml` and environment `pypi`.
4. Check that the root manifest allows only `publish = ["crates-io"]` and
   both binding crates keep `publish = false`. Check that all three package
   versions match the intended stable `X.Y.Z` release. If you change them,
   refresh both lockfiles, commit the changes and push to `main`.

## Publish from a clean checkout

1. After CI passes, create an SSH-signed tag at the tip of `main` with
   `git tag -s v0.1.0 -m "moments 0.1.0"` and push it with
   `git push origin v0.1.0`. Keep `main` on this commit until dispatch.
2. Run **Release** from `main` with the signed tag in the text field. For the
   **first release**, leave the Rust checkbox clear. Wait for the workflow
   to reach `approve`. Review the commit, test results and checksums.
3. For the first Rust release, check that `git rev-parse HEAD` matches the
   commit you reviewed and `git status --short --untracked-files=all` prints
   nothing. Set `RUST_VERSION` to the version shown in the packaging
   summary. Check the package from the repository root.

   ```sh
   rustup toolchain install "$RUST_VERSION" --profile minimal
   cargo "+$RUST_VERSION" publish --dry-run --locked -p moments
   ```

   Only when ready to publish, verify your crates.io email and create a
   short-lived `publish-new` token restricted to `moments`. Run `cargo login`
   followed by `cargo "+$RUST_VERSION" publish --locked -p moments`.
   This upload is independent of GitHub approval. Revoke the token and
   run `cargo logout`.
4. Approve the `release` deployment. The workflow checks the approval and
   tag, checks the commit recorded in the crate on crates.io, publishes
   the approved Python files via PyPI Trusted Publishing and creates the
   GitHub Release for the existing tag.

For **subsequent releases**, configure crates.io Trusted Publishing for the
same repository and workflow with environment `crates-io`. Check the Rust
box at dispatch to let CI publish the update after approval. Cargo rebuilds
the upload from the approved commit with the Rust version recorded during
packaging. The Python job reuses the tested files.

## Recover from a partial release

Check both registries before retrying. Never move a published tag or
overwrite a version.

- If the Rust upload succeeded but the download check failed, rerunning
  the `crate` job with the Rust box checked would attempt a second upload.
  Confirm the published commit, then dispatch again with the same tag and
  the Rust box clear.
- If PyPI already has files, compare their SHA-256 checksums with the
  approved bundle. Only upload missing files from that bundle.
- If only the GitHub Release failed, check whether it exists before
  retrying that job.
