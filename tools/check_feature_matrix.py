"""Check that each named Cargo feature of the AimDB crates has a Make recipe."""

import json
import os
from pathlib import Path
import shlex
import subprocess
import sys


ROOT = Path(__file__).resolve().parent.parent
TARGETS = ("build", "test", "clippy", "test-embedded", "test-wasm")


def command_output(*args):
    return subprocess.check_output(args, cwd=ROOT, encoding="utf-8")


def used_features(commands, packages):
    enabled = {name: set() for name in packages}
    for line in commands.splitlines():
        if not line.startswith(("cargo build ", "cargo test ", "cargo clippy ", "cargo check ")):
            continue
        options = shlex.split(line)
        if "--" in options:
            options = options[:options.index("--")]
        selected = [options[i + 1] for i, arg in enumerate(options)
                    if arg in ("--package", "-p")]
        flags = [flag for i, arg in enumerate(options) if arg in ("--features", "-F")
                 for flag in options[i + 1].replace(",", " ").split()]
        for name in selected:
            if name not in enabled:
                continue
            if "--all-features" in options:
                enabled[name].update(packages[name])
            if "--no-default-features" not in options:
                enabled[name].add("default")
            for flag in flags:
                prefix, separator, feature = flag.partition("/")
                if not separator:
                    enabled[name].add(prefix)
                elif prefix == name:
                    enabled[name].add(feature)
    return enabled


def missing_features(enabled, declared):
    expanded = set(enabled)
    pending = list(enabled)
    while pending:
        for feature in declared.get(pending.pop(), ()):
            if feature in declared and feature not in expanded:
                expanded.add(feature)
                pending.append(feature)
    return declared.keys() - expanded - {"default"}


def main():
    metadata = json.loads(command_output("cargo", "metadata", "--no-deps", "--format-version", "1"))
    packages = {
        package["name"]: package["features"]
        for package in metadata["packages"]
        if package["name"].startswith("aimdb-")
    }
    make = os.environ.get("AIMDB_MAKE", "make")
    commands = command_output(make, "--no-print-directory", "--dry-run", *TARGETS)
    enabled = used_features(commands, packages)
    missing = [(package, feature) for package, declared in packages.items()
               for feature in sorted(missing_features(enabled[package], declared))]

    if missing:
        for package, feature in sorted(missing):
            print(f"{package}: {feature} has no build or test recipe", file=sys.stderr)
        return 1
    print(f"Feature matrix covers every named feature of {len(packages)} AimDB crates.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
