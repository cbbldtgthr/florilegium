#!/bin/sh
# Fuzzy-find a source in the archive or calibre with fzf, print a Markdown link
# that cites it, and copy the link to the clipboard.
#
#     just_scripts/find_source.sh [QUERY...]
#
# The archive is $FLOR_ARCHIVE and the library $FLOR_CALIBRE_LIBRARY (just
# loads both from .env). Matching runs on titles and authors.
set -eu

cargo build --quiet --release --bin flor
bin="$(pwd)/target/release/flor"

line="$("$bin" sources | fzf \
    --delimiter "$(printf '\t')" \
    --with-nth 2,5,3 \
    --query "$*" \
    --prompt 'source> ' \
    --preview "\"$bin\" sources {1}" \
    --preview-window 'down,6,wrap')" || exit 1

link="$(printf '%s\n' "$line" | cut -f4)"
printf '%s\n' "$link"
printf '%s' "$link" | ./just_scripts/copy.sh
