# agy-orbit shell integration (compatible with bash and zsh)
# Never touches ~/.gemini

case ":$PATH:" in
  *":$HOME/.local/bin:"*) ;;
  *) export PATH="$HOME/.local/bin:$PATH" ;;
esac

agy1() { orbit 1 "$@"; }
agy2() { orbit 2 "$@"; }

if [ -x "$HOME/.local/bin/orbit" ]; then
  unset -f orbit 2>/dev/null || true
else
  _orbit_email_from_file() {
    local file="$1"
    command -v python3 >/dev/null 2>&1 || return 0
    python3 - "$file" 2>/dev/null <<'PY'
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
PY
  }

  _orbit_save() {
    local num="$1"
    local dir="$HOME/.agy-orbit"
    local file="$dir/orbit${num}.json"
    local keyfile="$dir/.orbit${num}.key"
    local tmp="$dir/.orbit${num}.tmp"
    local key_used="antigravity-unified"
    local rc=0
    local email=""

    case "$num" in
      ''|*[!0-9]*|0)
        echo "Error: orbit number must be a positive integer (e.g. orbit save 1)." >&2
        return 1
        ;;
    esac

    mkdir -p "$dir" && chmod 700 "$dir"

    (
      umask 077
      if secret-tool lookup service gemini username antigravity-unified > "$tmp" 2>/dev/null && [ -s "$tmp" ]; then
        mv -f "$tmp" "$file"
        chmod 600 "$file"
        printf 'antigravity-unified\n' > "$keyfile"
        chmod 600 "$keyfile"
        exit 0
      elif secret-tool lookup service gemini username antigravity > "$tmp" 2>/dev/null && [ -s "$tmp" ]; then
        mv -f "$tmp" "$file"
        chmod 600 "$file"
        printf 'antigravity\n' > "$keyfile"
        chmod 600 "$keyfile"
        exit 2
      else
        rm -f "$tmp"
        exit 1
      fi
    ) || rc=$?

    if [ "$rc" -eq 1 ]; then
      echo "Error: no active Antigravity session found in the system keyring." >&2
      return 1
    fi
    [ "$rc" -eq 2 ] && key_used="antigravity"

    email="$(_orbit_email_from_file "$file")"
    if [ -n "$email" ]; then
      echo "Saved Orbit ${num} to $file ($email) [key: $key_used]"
    else
      echo "Saved Orbit ${num} to $file [key: $key_used]"
    fi
  }

  _orbit_use() {
    local num="$1"
    shift
    local dir="$HOME/.agy-orbit"
    local file="$dir/orbit${num}.json"
    local keyfile="$dir/.orbit${num}.key"
    local key_used="antigravity-unified"
    local stored_key=""

    if [ ! -s "$file" ]; then
      echo "Error: Orbit ${num} does not exist at $file. Sign in and run 'orbit save ${num}'." >&2
      return 1
    fi

    if [ -f "$keyfile" ]; then
      IFS= read -r stored_key < "$keyfile" || true
      [ "$stored_key" = "antigravity" ] && key_used="antigravity"
    fi

    if [ "$key_used" = "antigravity" ]; then
      secret-tool clear service gemini username antigravity-unified >/dev/null 2>&1 || true
      secret-tool store --label="Password for 'antigravity' on 'gemini'" service gemini username antigravity < "$file" || return 1
    else
      secret-tool clear service gemini username antigravity >/dev/null 2>&1 || true
      secret-tool store --label="Password for 'antigravity-unified' on 'gemini'" service gemini username antigravity-unified < "$file" || return 1
    fi

    agy "$@"
  }

  _orbit_eject() {
    secret-tool clear service gemini username antigravity-unified >/dev/null 2>&1 || true
    secret-tool clear service gemini username antigravity >/dev/null 2>&1 || true
    echo "Local keyring cleared (without revoking Google tokens)."
    echo "Run 'agy login' with your other account and then 'orbit save <N>'."
  }

  _orbit_refresh() {
    local num="$1"
    local file="$HOME/.agy-orbit/orbit${num}.json"
    case "$num" in
      ''|*[!0-9]*|0)
        echo "Error: orbit number must be a positive integer (e.g. orbit refresh 1)." >&2
        return 1
        ;;
    esac
    if [ ! -s "$file" ]; then
      echo "Error: Orbit ${num} does not exist at $file. Use 'agy login && orbit save ${num}' to create it." >&2
      return 1
    fi
    _orbit_eject
    echo "Starting 'agy login' to re-authenticate/upgrade Orbit ${num}..."
    agy login || return 1
    _orbit_save "$num"
  }

  _orbit_remove() {
    local num="$1"
    local dir="$HOME/.agy-orbit"
    local file="$dir/orbit${num}.json"
    local keyfile="$dir/.orbit${num}.key"
    local email=""
    case "$num" in
      ''|*[!0-9]*|0)
        echo "Error: orbit number must be a positive integer (e.g. orbit remove 2)." >&2
        return 1
        ;;
    esac
    if [ ! -f "$file" ]; then
      echo "Error: Orbit ${num} does not exist at $file." >&2
      return 1
    fi
    email="$(_orbit_email_from_file "$file")"
    rm -f "$file" "$keyfile"
    if [ -n "$email" ]; then
      echo "Removed Orbit ${num} ($email)."
    else
      echo "Removed Orbit ${num}."
    fi
  }

  _orbit_status() {
    local dir="$HOME/.agy-orbit"
    local found=0
    local num file keyfile key_used stored_key email

    if [ -d "$dir" ]; then
      for file in "$dir"/orbit*.json; do
        [ -s "$file" ] || continue
        found=1
        num="${file##*/orbit}"
        num="${num%.json}"
        keyfile="$dir/.orbit${num}.key"
        key_used="antigravity-unified"
        if [ -f "$keyfile" ]; then
          IFS= read -r stored_key < "$keyfile" || true
          [ "$stored_key" = "antigravity" ] && key_used="antigravity"
        fi
        email="$(_orbit_email_from_file "$file")"
        if [ -n "$email" ]; then
          echo "Orbit ${num}: $email [key: $key_used]"
        else
          echo "Orbit ${num}: saved [key: $key_used]"
        fi
      done
    fi

    if [ "$found" -eq 0 ]; then
      echo "No saved orbits found in ~/.agy-orbit."
    fi

    if command -v agy >/dev/null 2>&1; then
      echo "---"
      agy login --status 2>&1 || true
    fi
  }

  orbit() {
    if [ $# -eq 0 ] || [ "$1" = "tui" ]; then
      echo "Note: Rust TUI binary (~/.local/bin/orbit) is not installed (cargo was unavailable)." >&2
      echo "Use CLI commands: orbit <N>, orbit save <N>, orbit status, orbit eject" >&2
      return 1
    fi

    case "$1" in
      save)
        [ $# -ge 2 ] || { echo "Usage: orbit save <N>" >&2; return 1; }
        _orbit_save "$2"
        ;;
      refresh)
        [ $# -ge 2 ] || { echo "Usage: orbit refresh <N>" >&2; return 1; }
        _orbit_refresh "$2"
        ;;
      remove|rm|delete)
        [ $# -ge 2 ] || { echo "Usage: orbit remove <N>" >&2; return 1; }
        _orbit_remove "$2"
        ;;
      status)
        _orbit_status
        ;;
      usage)
        if command -v agy >/dev/null 2>&1; then
          echo "Note: multi-orbit quota refresh requires the Rust 'orbit' binary; showing active session usage:" >&2
          agy usage
        else
          echo "Error: 'agy' was not found in PATH." >&2
          return 1
        fi
        ;;
      eject)
        _orbit_eject
        ;;
      -h|--help|help)
        echo "orbit (shell fallback) - Antigravity CLI account switcher"
        echo "Usage: orbit <N> [args] | orbit save <N> | orbit refresh <N> | orbit remove <N> | orbit status | orbit usage | orbit eject"
        ;;
      *[!0-9]*|'')
        echo "Error: unknown command '$1'. Use: orbit <N>, orbit save <N>, orbit refresh <N>, orbit remove <N>, orbit status, orbit usage, orbit eject." >&2
        return 1
        ;;
      *)
        _orbit_use "$@"
        ;;
    esac
  }
fi
