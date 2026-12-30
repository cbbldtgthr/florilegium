#!/bin/sh
# Copy the Obsidian plugin into a vault. Its settings there are left alone.
#
#     just_scripts/install_obsidian.sh VAULT
set -eu

vault="${1:?give the path to the vault}"
if [ ! -d "$vault/.obsidian" ]; then
    echo "$vault has no .obsidian folder, so it isn't an Obsidian vault" >&2
    exit 1
fi
plugin="$vault/.obsidian/plugins/florilegium"
mkdir -p "$plugin"
cp integrations/obsidian/manifest.json integrations/obsidian/main.js \
    integrations/obsidian/styles.css "$plugin/"
echo "Installed in $plugin"
