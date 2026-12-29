# SPDX-License-Identifier: Apache-2.0
"""Merge executable line records from each test binary and the installed wheel."""

import json
import subprocess
from pathlib import Path

from moments_py import moments_py


def rust_coverage(binary, sources):
    # Separate exports retain both the test and shared-library maps of the C ABI.
    profile = "core" if sources == "src" else "all"
    return subprocess.check_output(
        [
            "llvm-cov",
            "export",
            "--format=lcov",
            f"--instr-profile=target/{profile}.profdata",
            binary,
            "--sources",
            Path(sources).resolve(),
        ],
        text=True,
    )


def report(name, exports):
    # Count each line once across binaries and C++ template instantiations.
    covered = {}
    for export in exports:
        for record in export.splitlines():
            if record.startswith("SF:"):
                path = Path(record[3:])
                # These files place inline test modules at the end of the source.
                source = path.read_text().split("#[cfg(test)]\nmod tests {", 1)[0]
                is_test = path.name == "tests.rs" or path.name.endswith("_tests.rs")
                limit = 0 if is_test else len(source.splitlines())
            elif record.startswith("DA:"):
                number, count, *_ = record[3:].split(",")
                if int(number) <= limit:
                    key = (path, number)
                    covered[key] = covered.get(key, False) or int(count) > 0
    if not covered:
        raise SystemExit(f"No line records for {name}")
    hits = sum(covered.values())
    print(f"| {name} | {hits} / {len(covered)} | {hits / len(covered):.1%} |")


tests = {"src": [], "ffi/src": ["target/debug/libmoments_ffi.so"]}
for obj in map(json.loads, Path("target/tests.json").read_text().splitlines()):
    if obj.get("executable") and obj["profile"]["test"]:
        root = Path(obj["manifest_path"]).parent.relative_to(Path.cwd())
        tests[str(root / "src")].append(obj["executable"])

print("## Linux line coverage\n")
print("| Component | Executed lines | Coverage |")
print("| --- | ---: | ---: |")
report("Rust core", (rust_coverage(exe, "src") for exe in tests["src"]))
report("C ABI", (rust_coverage(exe, "ffi/src") for exe in tests["ffi/src"]))
report("C++ header", [Path("target/header.lcov").read_text()])
report("Python extension", [rust_coverage(moments_py.__file__, "python/src")])
