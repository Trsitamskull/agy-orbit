#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

ORBIT_START="# >>> agy-orbit >>>"
ORBIT_END="# <<< agy-orbit <<<"
OLD_SWITCHER_START="# >>> agy-account-switcher >>>"
OLD_SWITCHER_END="# <<< agy-account-switcher <<<"
OLD_INLINE_START="# --- Antigravity CLI: alternador de cuentas (sin tocar ~/.gemini) ---"
OLD_INLINE_END="# --- Fin Antigravity CLI: alternador de cuentas ---"

TARGET_SHELL=""
BUILD_TUI=1
DO_BACKUP=1

usage() {
  cat <<'EOF'
Usage: ./install.sh [options]

Options:
  --shell <zsh|bash|fish>  Target shell profile (defaults to $SHELL)
  --no-tui                 Skip building the Rust TUI binary and use shell fallback only
  --no-backup              Skip automatically saving active keyring session as orbit1.json
  -h, --help               Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --shell)
      [[ $# -ge 2 ]] || { echo "Error: --shell requires an argument (zsh|bash|fish)." >&2; exit 1; }
      TARGET_SHELL="$2"
      shift 2
      ;;
    --no-tui)
      BUILD_TUI=0
      shift
      ;;
    --no-backup)
      DO_BACKUP=0
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

if [[ -z "$TARGET_SHELL" ]]; then
  TARGET_SHELL="$(basename "${SHELL:-}")"
fi

case "$TARGET_SHELL" in
  zsh)
    RC_FILE="$HOME/.zshrc"
    SRC_SCRIPT="$SCRIPT_DIR/shells/orbit.sh"
    DEST_SCRIPT="$HOME/.agy-orbit/orbit.sh"
    SOURCE_LINE='[ -f "$HOME/.agy-orbit/orbit.sh" ] && source "$HOME/.agy-orbit/orbit.sh"'
    ;;
  bash)
    RC_FILE="$HOME/.bashrc"
    SRC_SCRIPT="$SCRIPT_DIR/shells/orbit.sh"
    DEST_SCRIPT="$HOME/.agy-orbit/orbit.sh"
    SOURCE_LINE='[ -f "$HOME/.agy-orbit/orbit.sh" ] && source "$HOME/.agy-orbit/orbit.sh"'
    ;;
  fish)
    RC_FILE="$HOME/.config/fish/config.fish"
    SRC_SCRIPT="$SCRIPT_DIR/shells/orbit.fish"
    DEST_SCRIPT="$HOME/.agy-orbit/orbit.fish"
    SOURCE_LINE='test -f "$HOME/.agy-orbit/orbit.fish"; and source "$HOME/.agy-orbit/orbit.fish"'
    ;;
  *)
    echo "Error: unsupported shell ('$TARGET_SHELL'). Use --shell zsh, --shell bash, or --shell fish." >&2
    exit 1
    ;;
esac

if [[ ! -f "$SRC_SCRIPT" ]]; then
  echo "Error: missing $SRC_SCRIPT." >&2
  exit 1
fi

if ! command -v secret-tool >/dev/null 2>&1; then
  echo "Warning: 'secret-tool' is not installed. Install libsecret before using orbit:"
  echo "  - Fedora:        sudo dnf install libsecret"
  echo "  - Ubuntu/Debian: sudo apt install libsecret-tools"
  echo "  - Arch Linux:    sudo pacman -S libsecret"
fi

if ! command -v agy >/dev/null 2>&1; then
  echo "Warning: 'agy' was not found in PATH. Make sure Antigravity CLI is installed."
fi

ORBIT_DIR="$HOME/.agy-orbit"
OLD_DIR="$HOME/.agy-cuentas"
LOCAL_BIN="$HOME/.local/bin"

mkdir -p "$ORBIT_DIR" "$LOCAL_BIN"
chmod 700 "$ORBIT_DIR"

# Migrate backups from ~/.agy-cuentas -> ~/.agy-orbit safely without overwriting existing files
if [[ -d "$OLD_DIR" ]]; then
  shopt -s nullglob
  for src_json in "$OLD_DIR"/cuenta*.json; do
    base="$(basename "$src_json")"
    num="${base#cuenta}"
    num="${num%.json}"
    if [[ "$num" =~ ^[1-9][0-9]*$ ]]; then
      dst_json="$ORBIT_DIR/orbit${num}.json"
      if [[ ! -e "$dst_json" ]]; then
        cp -p "$src_json" "$dst_json"
        chmod 600 "$dst_json"
        echo "Migrated $src_json -> $dst_json (mode 600)"
        src_key="$OLD_DIR/.cuenta${num}.key"
        dst_key="$ORBIT_DIR/.orbit${num}.key"
        if [[ -f "$src_key" ]] && [[ ! -e "$dst_key" ]]; then
          cp -p "$src_key" "$dst_key"
          chmod 600 "$dst_key"
          echo "Migrated $src_key -> $dst_key (mode 600)"
        fi
      fi
    fi
  done
  shopt -u nullglob
fi

# Build and install Rust TUI binary if cargo is available
TUI_INSTALLED=0
export PATH="$HOME/.cargo/bin:$PATH"
if [[ "$BUILD_TUI" -eq 1 ]]; then
  if command -v cargo >/dev/null 2>&1; then
    echo "Building Rust TUI/CLI binary (cargo build --release)..."
    cargo build --release --manifest-path "$SCRIPT_DIR/tui/Cargo.toml"
    cp -f "$SCRIPT_DIR/tui/target/release/orbit" "$LOCAL_BIN/orbit"
    chmod 755 "$LOCAL_BIN/orbit"
    TUI_INSTALLED=1
    echo "Installed binary: $LOCAL_BIN/orbit"
  else
    echo "Notice: 'cargo' not found. Skipping Rust TUI build and installing shell CLI fallback."
  fi
fi

# Install shell integration
cp -f "$SRC_SCRIPT" "$DEST_SCRIPT"
chmod 600 "$DEST_SCRIPT"

mkdir -p "$(dirname "$RC_FILE")"
touch "$RC_FILE"

strip_block() {
  local file="$1"
  local start="$2"
  local end="$3"
  local tmp
  tmp="$(mktemp)"
  awk -v s="$start" -v e="$end" '
    $0 == s { skip=1; next }
    $0 == e { skip=0; next }
    !skip { print }
  ' "$file" > "$tmp"
  mv -f "$tmp" "$file"
}

strip_block "$RC_FILE" "$OLD_INLINE_START" "$OLD_INLINE_END"
strip_block "$RC_FILE" "$OLD_SWITCHER_START" "$OLD_SWITCHER_END"
strip_block "$RC_FILE" "$ORBIT_START" "$ORBIT_END"

{
  printf '\n%s\n' "$ORBIT_START"
  printf '%s\n' "$SOURCE_LINE"
  printf '%s\n' "$ORBIT_END"
} >> "$RC_FILE"

echo "Installation complete for '$TARGET_SHELL':"
echo "  - Orbit directory:  $ORBIT_DIR (mode 700)"
echo "  - Shell script:     $DEST_SCRIPT (mode 600)"
echo "  - Shell profile:    $RC_FILE"
if [[ "$TUI_INSTALLED" -eq 1 ]]; then
  echo "  - TUI/CLI binary:   $LOCAL_BIN/orbit"
else
  echo "  - Mode:             shell fallback (agy1, agy2, orbit <N>|save|status|eject)"
fi

if [[ "$DO_BACKUP" -eq 1 ]] && command -v secret-tool >/dev/null 2>&1 && [[ ! -s "$ORBIT_DIR/orbit1.json" ]]; then
  if [[ "$TUI_INSTALLED" -eq 1 ]]; then
    "$LOCAL_BIN/orbit" save 1 || echo "Note: no active keyring session found (save one later with 'orbit save 1')."
  else
    bash -c 'source "$1" && orbit save 1' _ "$SCRIPT_DIR/shells/orbit.sh" || \
      echo "Note: no active keyring session found (save one later with 'orbit save 1')."
  fi
fi

echo ""
echo "Next steps:"
echo "  1. Reload your shell:  source $RC_FILE"
if [[ "$TUI_INSTALLED" -eq 1 ]]; then
  echo "  2. Launch the TUI:     orbit"
else
  echo "  2. Check status:       orbit status"
fi
echo "  3. Add account 2:      orbit eject && agy login && orbit save 2"
echo "  4. Quick launch:       agy1  or  agy2  (or orbit 1 / orbit 2)"
