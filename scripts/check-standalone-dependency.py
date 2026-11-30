#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Validate the versioned sibling path used for the local qubit-value dependency."""
import sys
import tomllib
from pathlib import Path

root = Path(__file__).resolve().parent.parent
with (root / "Cargo.toml").open("rb") as stream:
    manifest = tomllib.load(stream)
dependency = manifest["dependencies"]["qubit-value"]
if not isinstance(dependency, dict) or dependency.get("version") != "^0.14":
    sys.exit("qubit-value must declare version ^0.14")
if dependency.get("path") != "../rs-value":
    sys.exit("qubit-value must use the sibling repository path ../rs-value")
if "git" in dependency:
    sys.exit("qubit-value must not use a Git dependency override")
print("versioned sibling qubit-value dependency declaration: OK")
