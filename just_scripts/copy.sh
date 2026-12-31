#!/bin/sh
# Copy standard input to the clipboard, where pbcopy, wl-copy or xclip exists.
set -eu

for copy in pbcopy wl-copy "xclip -selection clipboard"; do
    if command -v ${copy%% *} >/dev/null 2>&1; then
        $copy && echo "(copied to the clipboard)" >&2
        break
    fi
done
