#!/usr/bin/env bash
set -euo pipefail

MARKER_START="# >>> agy-account-switcher >>>"
MARKER_END="# <<< agy-account-switcher <<<"
PURGE=0

usage() {
  cat <<'EOF'
Uso: ./uninstall.sh [opciones]

Opciones:
  --purge     Elimina también ~/.agy-cuentas y las sesiones guardadas (cuenta1.json, cuenta2.json)
  -h, --help  Muestra esta ayuda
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
      echo "Opción desconocida: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

remove_block() {
  local file="$1"
  [[ -f "$file" ]] || return 0
  if grep -Fq "$MARKER_START" "$file"; then
    local tmp
    tmp="$(mktemp)"
    awk -v start="$MARKER_START" -v end="$MARKER_END" '
      $0 == start { skip=1; next }
      $0 == end { skip=0; next }
      !skip { print }
    ' "$file" > "$tmp"
    mv -f "$tmp" "$file"
    echo "Bloque eliminado de: $file"
  fi
}

remove_block "$HOME/.zshrc"
remove_block "$HOME/.bashrc"
remove_block "$HOME/.config/fish/config.fish"

rm -f "$HOME/.agy-cuentas/switcher.sh" "$HOME/.agy-cuentas/switcher.fish"

if [[ "$PURGE" -eq 1 ]]; then
  rm -rf "$HOME/.agy-cuentas"
  echo "Eliminado $HOME/.agy-cuentas (incluidas las cuentas guardadas)."
else
  echo "Scripts desinstalados. Se conservaron tus sesiones en $HOME/.agy-cuentas (usa --purge para borrarlas)."
fi

echo "No se modificó ~/.gemini. Recarga tu shell para aplicar los cambios."
