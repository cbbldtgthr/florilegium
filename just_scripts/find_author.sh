#!/bin/sh
# Fuzzy-find an author in the archive with fzf, print a Markdown link to them,
# and copy the link to the clipboard.
#
#     just_scripts/find_author.sh [QUERY...]
#
# The archive is $FLOR_ARCHIVE and the library $FLOR_CALIBRE_LIBRARY (just
# loads both from .env). Matching runs on names, other names included.
set -eu

cargo build --quiet --release --bin flor
bin="$(pwd)/target/release/flor"

line="$("$bin" authors | fzf \
    --delimiter "$(printf '\t')" \
    --with-nth 2,6,3 \
    --query "$*" \
    --prompt 'author> ' \
    --preview "\"$bin\" authors {1}" \
    --preview-window 'down,40%,wrap')" || exit 1

link="$(printf '%s\n' "$line" | cut -f4)"
printf '%s\n' "$link"
printf '%s' "$link" | ./just_scripts/copy.sh
