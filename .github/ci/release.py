# SPDX-License-Identifier: Apache-2.0
"""Read-only checks for a moments release. No network or registry credentials."""

import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import tomllib
from email.parser import BytesHeaderParser
from pathlib import Path
from zipfile import ZipFile


def git(*args):
    return subprocess.check_output(["git", *args], text=True).strip()


def signed_tag(tag):
    """Require the named, annotated SSH tag on this exact commit."""
    ref = f"refs/tags/{tag}"
    if git("for-each-ref", "--format=%(tag)", ref) != tag:
        raise SystemExit("Expected an annotated tag with the requested name")
    if "\n-----BEGIN SSH SIGNATURE-----\n" not in git("cat-file", "tag", ref):
        raise SystemExit("Expected an SSH-signed tag")
    if git("rev-parse", f"{ref}^{{commit}}") != os.environ["GITHUB_SHA"]:
        raise SystemExit("Tag does not point to the workflow commit")

    key = os.environ.get("RELEASE_KEY", "").strip()
    # Accept plain OpenSSH keys, including FIDO security keys. Git verifies
    # the signature against the single key in the Git namespace below.
    if len(key.splitlines()) != 1 or not key.startswith(("ssh-", "ecdsa-sha2-", "sk-")):
        raise SystemExit("Configure RELEASE_SSH_PUBLIC_KEY with one public signing key")
    with tempfile.TemporaryDirectory() as tmp:
        allowed = Path(tmp, "allowed_signers")
        allowed.write_text(f'release namespaces="git" {key}\n')
        git("-c", f"gpg.ssh.allowedSignersFile={allowed}", "verify-tag", ref)
    return git("rev-parse", ref)


def plan():
    if os.environ["GITHUB_REF"] != "refs/heads/main":
        raise SystemExit("Dispatch this workflow from main")
    if git("rev-parse", "HEAD") != os.environ["GITHUB_SHA"]:
        raise SystemExit("Unexpected checkout")

    core, ffi, python = (
        tomllib.loads(Path(path).read_text())["package"]
        for path in ("Cargo.toml", "ffi/Cargo.toml", "python/Cargo.toml")
    )
    version = core["version"]
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise SystemExit("Expected a stable X.Y.Z version")
    if not version == ffi["version"] == python["version"]:
        raise SystemExit("The Rust, FFI and Python versions must match")
    if any(pkg.get("publish") is not False for pkg in (ffi, python)):
        raise SystemExit("Keep both binding crates private")

    tag = os.environ.get("TAG", "")
    tag_object = ""
    if tag:
        if tag != f"v{version}":
            raise SystemExit(f"Expected tag v{version}")
        if (
            os.environ["GITHUB_REPOSITORY"] != "alvarezamaya/moments"
            or os.environ["VISIBILITY"] != "public"
        ):
            raise SystemExit("Publishing requires the public upstream repository")
        if core.get("publish") != ["crates-io"]:
            raise SystemExit("Restrict the root crate to crates.io before publishing")
        tag_object = signed_tag(tag)
    elif os.environ.get("PUBLISH_CRATE") == "true":
        raise SystemExit("Leave the crates.io checkbox clear for a rehearsal")

    print(
        f"Release candidate {tag}"
        if tag
        else f"Rehearsing {version} without publishing"
    )
    with Path(os.environ["GITHUB_OUTPUT"]).open("a") as out:
        print(f"version={version}", file=out)
        print(f"tag_object={tag_object}", file=out)


def check_license_files(package: Path, root: str):
    """Verify the license and notice in each distribution without unpacking it."""
    names = ("LICENSE", "NOTICE")
    metadata = None
    if package.suffix == ".whl":
        info = f"{root}.dist-info"
        with ZipFile(package) as wheel:
            files = {name: wheel.read(f"{info}/licenses/{name}") for name in names}
            metadata = wheel.read(f"{info}/METADATA")
    else:
        members = names if package.suffix == ".crate" else (*names, "PKG-INFO")
        with tarfile.open(package, "r:gz") as archive:
            files = {}
            for name in members:
                member = archive.getmember(f"{root}/{name}")
                if not member.isfile():
                    raise SystemExit(f"{package.name}: expected a regular {name} file")
                files[name] = archive.extractfile(member).read()
            metadata = files.get("PKG-INFO")

    for name in names:
        # Windows checkouts may use CRLF.
        expected = Path(name).read_bytes().replace(b"\r\n", b"\n")
        if files[name].replace(b"\r\n", b"\n") != expected:
            raise SystemExit(f"{package.name}: {name} differs from the repository")
    if metadata is not None:
        headers = BytesHeaderParser().parsebytes(metadata)
        if not set(names).issubset(headers.get_all("License-File", [])):
            raise SystemExit(f"{package.name}: incomplete License-File metadata")


def collect():
    """Check each runner's output before flattening the four artifacts."""
    version = os.environ["VERSION"]
    stem = f"moments_py-{version}"
    wheel = f"{stem}-cp311-abi3-"
    expected = {
        "python-ubuntu-24.04": [
            f"{stem}.tar.gz",
            f"{wheel}*manylinux_2_17_x86_64*.whl",
        ],
        "python-ubuntu-24.04-arm": [f"{wheel}*manylinux_2_17_aarch64*.whl"],
        "python-macos-15": [f"{wheel}macosx_*_universal2*.whl"],
        "python-windows-2025": [f"{wheel}win_amd64.whl"],
    }
    root = Path("wheels")
    if {p.name for p in root.iterdir()} != expected.keys():
        raise SystemExit("Expected exactly four Python build artifacts")

    dist = Path("bundle/dist")
    dist.mkdir(parents=True)
    for name, patterns in expected.items():
        folder = root / name
        if len(list(folder.iterdir())) != len(patterns):
            raise SystemExit(f"Unexpected number of distributions in {name}")
        for pattern in patterns:
            matches = list(folder.glob(pattern))
            if len(matches) != 1 or not matches[0].is_file():
                raise SystemExit(f"Expected one {pattern} in {name}")
            check_license_files(matches[0], stem)
            shutil.copyfile(matches[0], dist / matches[0].name)

    crate = Path(f"target/package/moments-{version}.crate")
    check_license_files(crate, crate.stem)
    Path("bundle/rust").mkdir()
    shutil.copyfile(crate, Path("bundle/rust") / crate.name)


if __name__ == "__main__":
    {"plan": plan, "collect": collect}[sys.argv[1]]()
