#!/bin/sh
# Regenerates the C header. Requires: cargo install cbindgen
set -e
cd "$(dirname "$0")"
cbindgen --config cbindgen.toml --crate fsip-ffi --output include/fsip.h
