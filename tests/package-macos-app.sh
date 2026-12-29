#!/usr/bin/env bash
set -euo pipefail

repo_root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
temp_dir=$(mktemp -d)
trap 'rm -rf "$temp_dir"' EXIT

fixture_binary="$temp_dir/madamiru"
printf '#!/usr/bin/env bash\nprintf "fixture\\n"\n' > "$fixture_binary"
chmod +x "$fixture_binary"

staging_dir="$temp_dir/staging"
archive="$temp_dir/madamiru-v1.2.3-mac.tar.gz"

bash "$repo_root/scripts/package-macos-app.sh" "$fixture_binary" 1.2.3 "$staging_dir" "$archive"

app="$staging_dir/Madamiru.app"
plist="$app/Contents/Info.plist"

test -x "$app/Contents/MacOS/Madamiru"
test -f "$app/Contents/Resources/Madamiru.icns"
test ! -e "$staging_dir/madamiru"
test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$plist")" = "Madamiru"
test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$plist")" = "com.mtkennerly.madamiru"
test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$plist")" = "1.2.3"
test "$(tar --list --gzip --file="$archive" | /usr/bin/grep -x 'Madamiru.app/Contents/MacOS/Madamiru')" = "Madamiru.app/Contents/MacOS/Madamiru"

extracted_dir="$temp_dir/extracted"
mkdir "$extracted_dir"
tar --extract --gzip --file="$archive" --directory="$extracted_dir"
test -x "$extracted_dir/Madamiru.app/Contents/MacOS/Madamiru"
test ! -e "$extracted_dir/madamiru"
