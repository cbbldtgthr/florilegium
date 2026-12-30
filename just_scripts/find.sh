#!/bin/sh
# Fuzzy-find an archive entry with fzf, print a `flor` code block that cites it,
# and copy the block to the clipboard (where pbcopy, wl-copy or xclip exists).
#
#     just_scripts/find.sh [--id] [QUERY...]
#
# With --id, print and copy only the entry's ID.
# The archive is $FLOR_ARCHIVE (just loads it from .env).
# Matching runs on book, chapter, text and note; the preview shows the whole
# entry as `resolve` prints it.
set -eu

id_only=false
if [ "${1:-}" = "--id" ]; then
    id_only=true
    shift
fi

archive="${FLOR_ARCHIVE:?set FLOR_ARCHIVE in .env (see .env.example)}"
cargo build --quiet --release --bin flor
bin="$(pwd)/target/release/flor"

line="$("$bin" list --archive "$archive" | fzf \
    --delimiter "$(printf '\t')" \
    --with-nth 2.. \
    --nth 1.. \
    --query "$*" \
    --prompt 'highlight> ' \
    --preview "\"$bin\" resolve {1} --archive \"$archive\"" \
    --preview-window 'down,45%,wrap')" || exit 1

id="$(printf '%s\n' "$line" | cut -f1)"
if $id_only; then
    citation="$id"
else
    title="$(printf '%s\n' "$line" | cut -f2)"
    citation="$(printf '```flor\n%s %s\n```' "$id" "$title")"
fi

printf '%s\n' "$citation"
# The copied block ends in a line break, so that text after the cursor doesn't
# land on its closing fence.
for copy in pbcopy wl-copy "xclip -selection clipboard"; do
    if command -v ${copy%% *} >/dev/null 2>&1; then
        if $id_only; then printf '%s' "$citation"; else printf '%s\n' "$citation"; fi \
            | $copy && echo "(copied to the clipboard)" >&2
        break
    fi
done
