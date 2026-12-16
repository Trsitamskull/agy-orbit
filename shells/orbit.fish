# agy-orbit shell integration (Fish shell)
# Never touches ~/.gemini

if not contains "$HOME/.local/bin" $PATH
    set -gx PATH "$HOME/.local/bin" $PATH
end

function agy1
    orbit 1 $argv
end

function agy2
    orbit 2 $argv
end

if test -x "$HOME/.local/bin/orbit"
    functions -e orbit 2>/dev/null; or true
else
    function _orbit_email_from_file
        set -l file $argv[1]
        type -q python3; or return 0
        python3 -c '
import sys, json, base64

def find_email(obj):
    if isinstance(obj, dict):
        for key in ("id_token_email", "email"):
            val = obj.get(key)
            if isinstance(val, str) and "@" in val:
                return val
        tok = obj.get("id_token")
        if isinstance(tok, str) and tok.count(".") == 2:
            try:
                p = tok.split(".")[1]
                p += "=" * (-len(p) % 4)
                c = json.loads(base64.urlsafe_b64decode(p))
                if isinstance(c.get("email"), str) and "@" in c["email"]:
                    return c["email"]
            except Exception:
                pass
        for v in obj.values():
            res = find_email(v)
            if res:
                return res
    elif isinstance(obj, list):
        for v in obj:
            res = find_email(v)
            if res:
                return res
    return None

try:
    with open(sys.argv[1], "r", encoding="utf-8") as f:
        email = find_email(json.load(f))
    if email:
        print(email)
except Exception:
    pass
' "$file" 2>/dev/null
    end

    function _orbit_save
        set -l num $argv[1]
        if not string match -qr '^[1-9][0-9]*$' -- "$num"
            echo "Error: orbit number must be a positive integer (e.g. orbit save 1)." >&2
            return 1
        end

        set -l dir "$HOME/.agy-orbit"
        set -l file "$dir/orbit$num.json"
        set -l keyfile "$dir/.orbit$num.key"
        set -l tmp "$dir/.orbit$num.tmp"
        set -l key_used "antigravity-unified"

        mkdir -p "$dir"; and chmod 700 "$dir"

        set -l old_umask (umask)
        umask 077
        if secret-tool lookup service gemini username antigravity-unified > "$tmp" 2>/dev/null; and test -s "$tmp"
            mv -f "$tmp" "$file"
            chmod 600 "$file"
            printf 'antigravity-unified\n' > "$keyfile"
            chmod 600 "$keyfile"
            umask $old_umask
        else if secret-tool lookup service gemini username antigravity > "$tmp" 2>/dev/null; and test -s "$tmp"
            mv -f "$tmp" "$file"
            chmod 600 "$file"
            printf 'antigravity\n' > "$keyfile"
            chmod 600 "$keyfile"
            set key_used "antigravity"
            umask $old_umask
        else
            rm -f "$tmp"
            umask $old_umask
            echo "Error: no active Antigravity session found in the system keyring." >&2
            return 1
        end

        set -l email (_orbit_email_from_file "$file")
        if test -n "$email"
            echo "Saved Orbit $num to $file ($email) [key: $key_used]"
        else
            echo "Saved Orbit $num to $file [key: $key_used]"
        end
    end

    function _orbit_use
        set -l num $argv[1]
        set -l dir "$HOME/.agy-orbit"
        set -l file "$dir/orbit$num.json"
        set -l keyfile "$dir/.orbit$num.key"
        set -l key_used "antigravity-unified"

        if not test -s "$file"
            echo "Error: Orbit $num does not exist at $file. Sign in and run 'orbit save $num'." >&2
            return 1
        end

        if test -f "$keyfile"
            set -l stored_key (string trim (cat "$keyfile" 2>/dev/null))
            if test "$stored_key" = "antigravity"
                set key_used "antigravity"
            end
        end

        if test "$key_used" = "antigravity"
            secret-tool clear service gemini username antigravity-unified >/dev/null 2>&1; or true
            secret-tool store --label="Password for 'antigravity' on 'gemini'" service gemini username antigravity < "$file"; or return 1
        else
            secret-tool clear service gemini username antigravity >/dev/null 2>&1; or true
            secret-tool store --label="Password for 'antigravity-unified' on 'gemini'" service gemini username antigravity-unified < "$file"; or return 1
        end

        if test (count $argv) -ge 2
            agy $argv[2..-1]
        else
            agy
        end
    end

    function _orbit_eject
        secret-tool clear service gemini username antigravity-unified >/dev/null 2>&1; or true
        secret-tool clear service gemini username antigravity >/dev/null 2>&1; or true
        echo "Local keyring cleared (without revoking Google tokens)."
        echo "Run 'agy login' with your other account and then 'orbit save <N>'."
    end

    function _orbit_refresh
        set -l num $argv[1]
        if not string match -qr '^[1-9][0-9]*$' -- "$num"
            echo "Error: orbit number must be a positive integer (e.g. orbit refresh 1)." >&2
            return 1
        end
        set -l file "$HOME/.agy-orbit/orbit$num.json"
        if not test -s "$file"
            echo "Error: Orbit $num does not exist at $file. Use 'agy login && orbit save $num' to create it." >&2
            return 1
        end
        _orbit_eject
        echo "Starting 'agy login' to re-authenticate/upgrade Orbit $num..."
        agy login; or return 1
        _orbit_save "$num"
    end

    function _orbit_remove
        set -l num $argv[1]
        if not string match -qr '^[1-9][0-9]*$' -- "$num"
            echo "Error: orbit number must be a positive integer (e.g. orbit remove 2)." >&2
            return 1
        end
        set -l dir "$HOME/.agy-orbit"
        set -l file "$dir/orbit$num.json"
        set -l keyfile "$dir/.orbit$num.key"
        if not test -f "$file"
            echo "Error: Orbit $num does not exist at $file." >&2
            return 1
        end
        set -l email (_orbit_email_from_file "$file")
        rm -f "$file" "$keyfile"
        if test -n "$email"
            echo "Removed Orbit $num ($email)."
        else
            echo "Removed Orbit $num."
        end
    end

    function _orbit_status
        set -l dir "$HOME/.agy-orbit"
        set -l found 0
        if test -d "$dir"
            for file in "$dir"/orbit*.json
                test -s "$file"; or continue
                set found 1
                set -l base (basename "$file" .json)
                set -l num (string replace -r '^orbit' '' -- "$base")
                set -l keyfile "$dir/.orbit$num.key"
                set -l key_used "antigravity-unified"
                if test -f "$keyfile"
                    set -l stored_key (string trim (cat "$keyfile" 2>/dev/null))
                    if test "$stored_key" = "antigravity"
                        set key_used "antigravity"
                    end
                end
                set -l email (_orbit_email_from_file "$file")
                if test -n "$email"
                    echo "Orbit $num: $email [key: $key_used]"
                else
                    echo "Orbit $num: saved [key: $key_used]"
                end
            end
        end
        if test $found -eq 0
            echo "No saved orbits found in ~/.agy-orbit."
        end
        if type -q agy
            echo "---"
            agy login --status 2>&1; or true
        end
    end

    function orbit
        if test (count $argv) -eq 0; or test "$argv[1]" = "tui"
            echo "Note: Rust TUI binary (~/.local/bin/orbit) is not installed (cargo was unavailable)." >&2
            echo "Use CLI commands: orbit <N>, orbit save <N>, orbit status, orbit eject" >&2
            return 1
        end

        switch $argv[1]
            case save
                if test (count $argv) -lt 2
                    echo "Usage: orbit save <N>" >&2
                    return 1
                end
                _orbit_save $argv[2]
            case refresh
                if test (count $argv) -lt 2
                    echo "Usage: orbit refresh <N>" >&2
                    return 1
                end
                _orbit_refresh $argv[2]
            case remove rm delete
                if test (count $argv) -lt 2
                    echo "Usage: orbit remove <N>" >&2
                    return 1
                end
                _orbit_remove $argv[2]
            case status
                _orbit_status
            case usage
                if type -q agy
                    echo "Note: multi-orbit quota refresh requires the Rust 'orbit' binary; showing active session usage:" >&2
                    agy usage
                else
                    echo "Error: 'agy' was not found in PATH." >&2
                    return 1
                end
            case eject
                _orbit_eject
            case -h --help help
                echo "orbit (shell fallback) - Antigravity CLI account switcher"
                echo "Usage: orbit <N> [args] | orbit save <N> | orbit refresh <N> | orbit remove <N> | orbit status | orbit usage | orbit eject"
            case '*'
                if string match -qr '^[1-9][0-9]*$' -- "$argv[1]"
                    _orbit_use $argv
                else
                    echo "Error: unknown command '$argv[1]'. Use: orbit <N>, orbit save <N>, orbit refresh <N>, orbit remove <N>, orbit status, orbit usage, orbit eject." >&2
                    return 1
                end
        end
    end
end
