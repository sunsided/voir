#!/bin/sh
# Writes assets/licenses.tsv: every crate built into voir on any platform, with its version and
# license expression, one per line, sorted. The About window shows this list.
#
# Run after changing dependencies; CI fails when the committed file is out of date.
set -eu
cd "$(dirname "$0")/.."
# The same order on every machine, whatever its locale.
export LC_ALL=C

# Release builds enable wayland-dnd, so list what they ship.
cargo tree --locked --color never --features wayland-dnd -e normal,build --target all --prefix none --format '{p}	{l}' |
    # cargo tree marks repeated subtrees and proc macros after the license; drop the marks.
    sed -e 's/ (\*)$//' -e 's/ (proc-macro)$//' |
    # "name v1.2.3 (path)" becomes "name", "1.2.3"; voir itself is the root and left out.
    awk -F '\t' 'BEGIN { OFS = "\t" }
        { split($1, p, " "); sub(/^v/, "", p[2]) }
        p[1] != "voir" { print p[1], p[2], ($2 == "" ? "unknown" : $2) }' |
    sort -u > assets/licenses.tsv
