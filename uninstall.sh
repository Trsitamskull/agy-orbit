#!/usr/bin/env bash
set -euo pipefail

ORBIT_START="# >>> agy-orbit >>>"
ORBIT_END="# <<< agy-orbit <<<"
OLD_SWITCHER_START="# >>> agy-account-switcher >>>"
OLD_SWITCHER_END="# <<< agy-account-switcher <<<"
OLD_INLINE_START="# --- Antigravity CLI: alternador de cuentas (sin tocar ~/.gemini) ---"
OLD_INLINE_END="# --- Fin Antigravity CLI: alternador de cuentas ---"

PURGE=0

usage() {
  cat <<'EOF'
Usage: ./uninstall.sh [options]

Options:
  --purge     Also delete ~/.agy-orbit and all saved account JSON files
  -h, --help  Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --purge)
      PURGE=1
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

strip_block() {
  local file="$1"
  local start="$2"
  local end="$3"
  [[ -f "$file" ]] || return 0
  if grep -Fq "$start" "$file"; then
    local tmp
    tmp="$(mktemp)"
    awk -v s="$start" -v e="$end" '
      $0 == s { skip=1; next }
      $0 == e { skip=0; next }
      !skip { print }
    ' "$file" > "$tmp"
    mv -f "$tmp" "$file"
    return 0
  fi
  return 1
}

for rc in "$HOME/.zshrc" "$HOME/.bashrc" "$HOME/.config/fish/config.fish"; do
  removed=0
  strip_block "$rc" "$ORBIT_START" "$ORBIT_END" && removed=1 || true
  strip_block "$rc" "$OLD_SWITCHER_START" "$OLD_SWITCHER_END" && removed=1 || true
  strip_block "$rc" "$OLD_INLINE_START" "$OLD_INLINE_END" && removed=1 || true
  if [[ "$removed" -eq 1 ]]; then
    echo "Removed agy-orbit configuration from: $rc"
  fi
done

rm -f "$HOME/.local/bin/orbit"
rm -f "$HOME/.agy-orbit/orbit.sh" "$HOME/.agy-orbit/orbit.fish"

if [[ "$PURGE" -eq 1 ]]; then
  rm -rf "$HOME/.agy-orbit"
  echo "Removed $HOME/.agy-orbit (including all saved orbits)."
else
  echo "Uninstalled binary and shell hooks. Saved orbits in $HOME/.agy-orbit were preserved (use --purge to remove them)."
fi

echo "~/.gemini was not modified. Reload your shell to apply changes."
