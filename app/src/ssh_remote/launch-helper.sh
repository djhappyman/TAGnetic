# This runs through the account's existing SSH shell. The desktop sends one
# fixed instruction over stdin and never interpolates profile fields into this script.
umask 077
fail() { printf 'TAGNETIC/1 ERROR %s\n' "$1"; exit 1; }
case "${HOME:-}" in /*) ;; *) fail home ;; esac
[ "$HOME" != / ] || fail home
dir=$HOME/.tagnetic-remote
managed=$dir/helper
system=$(uname -s) || fail platform
arch=$(uname -m) || fail platform
owner_mode() {
    if [ "$system" = Darwin ]; then stat -f '%u:%Lp' "$1"; else stat -c '%u:%a' -- "$1"; fi
}
checksum() {
    if [ "$system" = Darwin ]; then shasum -a 256 < "$1"; else sha256sum < "$1"; fi
}
scope=missing
if [ -L "$dir" ] || { [ -e "$dir" ] && [ ! -d "$dir" ]; }; then
    fail directory
fi
if [ -d "$dir" ] && [ "$(owner_mode "$dir")" != "$(id -u):700" ]; then
    fail directory
fi
if [ -L "$managed" ] || { [ -e "$managed" ] && [ ! -f "$managed" ]; }; then
    fail directory
fi
if [ -x "$managed" ]; then
    scope=managed
    helper=$managed
elif helper=$(command -v tagnetic-remote); then
    scope=external
fi
installed=unknown
if [ "$scope" != missing ]; then
    installed=$("$helper" version 2>/dev/null) || installed=unknown
    case "$installed" in ''|*[!0-9.]*) installed=unknown ;; esac
fi
printf 'TAGNETIC/1 SERVER %s %s %s %s\n' "$system" "$arch" "$scope" "$installed"

IFS= read -r action || exit 1
case "$action" in
    run)
        [ "$scope" != missing ] || fail missing
        ;;
    remove)
        if [ "$scope" = managed ]; then
            outcome=$("$managed" uninstall-managed) || fail remove
            case "$outcome" in
                removed) ;;
                missing) scope=missing ;;
                busy) fail busy ;;
                *) fail remove ;;
            esac
        fi
        printf 'TAGNETIC/1 REMOVED %s\n' "$scope"
        exit 0
        ;;
    install)
        IFS=' ' read -r size digest version || fail transfer
        case "$size" in ''|*[!0-9]*) fail transfer ;; esac
        case "$digest" in ''|*[!0-9a-f]*) fail transfer ;; esac
        case "$version" in ''|*[!0-9.]*) fail transfer ;; esac
        [ "${#size}" -le 8 ] && [ "$size" -gt 0 ] && [ "$size" -le 67108864 ] && [ "${#digest}" = 64 ] || fail transfer
        if [ ! -d "$dir" ]; then
            mkdir -m 700 -- "$dir" 2>/dev/null || [ -d "$dir" ] || fail directory
        fi
        [ ! -L "$dir" ] && [ "$(owner_mode "$dir")" = "$(id -u):700" ] || fail directory
        temporary=$(mktemp "$dir/.helper.XXXXXXXX") || fail directory
        trap 'rm -f -- "$temporary"' 0
        trap 'exit 1' HUP INT TERM
        # Only the executable bytes arrive here. The desktop waits for READY
        # before sending the first JSON-RPC frame.
        head -c "$size" > "$temporary" || fail transfer
        printf 'TAGNETIC/1 VERIFYING\n'
        actual=$(checksum "$temporary") || fail integrity
        [ "${actual%% *}" = "$digest" ] || fail integrity
        chmod 700 -- "$temporary" || fail install
        [ "$("$temporary" version)" = "$version" ] || fail incompatible
        reply=$(printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"hello","params":{"protocol":1}}' | "$temporary" serve --managed --probe 2>/dev/null) || fail health
        printf '%s\n' "$reply" | "$temporary" verify-launch || fail health
        outcome=$("$temporary" publish "$temporary") || fail install
        case "$outcome" in
            published) ;;
            newer) fail newer ;;
            busy) fail busy ;;
            *) fail install ;;
        esac
        scope=managed
        helper=$managed
        ;;
    *) fail protocol ;;
esac
printf 'TAGNETIC/1 READY %s\n' "$scope"
if [ "$scope" = managed ]; then
    exec "$helper" serve --managed
fi
exec "$helper" serve
