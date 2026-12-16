#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MARKER_START="# >>> agy-account-switcher >>>"
MARKER_END="# <<< agy-account-switcher <<<"

TARGET_SHELL=""
DO_BACKUP=1

usage() {
  cat <<'EOF'
Uso: ./install.sh [opciones]

Opciones:
  --shell <zsh|bash|fish>  Especifica el shell manualmente (por defecto detecta $SHELL)
  --no-backup              No guarda automáticamente la sesión activa en cuenta1.json
  -h, --help               Muestra esta ayuda
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --shell)
      [[ $# -ge 2 ]] || { echo "Error: --shell requiere un argumento (zsh|bash|fish)." >&2; exit 1; }
      TARGET_SHELL="$2"
      shift 2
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
      echo "Opción desconocida: $1" >&2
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
    SRC_SCRIPT="$SCRIPT_DIR/shells/agy-switcher.sh"
    DEST_SCRIPT="$HOME/.agy-cuentas/switcher.sh"
    SOURCE_LINE='[ -f "$HOME/.agy-cuentas/switcher.sh" ] && source "$HOME/.agy-cuentas/switcher.sh"'
    ;;
  bash)
    RC_FILE="$HOME/.bashrc"
    SRC_SCRIPT="$SCRIPT_DIR/shells/agy-switcher.sh"
    DEST_SCRIPT="$HOME/.agy-cuentas/switcher.sh"
    SOURCE_LINE='[ -f "$HOME/.agy-cuentas/switcher.sh" ] && source "$HOME/.agy-cuentas/switcher.sh"'
    ;;
  fish)
    RC_FILE="$HOME/.config/fish/config.fish"
    SRC_SCRIPT="$SCRIPT_DIR/shells/agy-switcher.fish"
    DEST_SCRIPT="$HOME/.agy-cuentas/switcher.fish"
    SOURCE_LINE='test -f "$HOME/.agy-cuentas/switcher.fish"; and source "$HOME/.agy-cuentas/switcher.fish"'
    ;;
  *)
    echo "Error: shell no soportado ('$TARGET_SHELL'). Usa --shell zsh, --shell bash o --shell fish." >&2
    exit 1
    ;;
esac

if [[ ! -f "$SRC_SCRIPT" ]]; then
  echo "Error: no se encontró $SRC_SCRIPT." >&2
  exit 1
fi

if ! command -v secret-tool >/dev/null 2>&1; then
  echo "Aviso: 'secret-tool' no está instalado. Instálalo antes de usar el alternador:"
  echo "  - Fedora:        sudo dnf install libsecret"
  echo "  - Ubuntu/Debian: sudo apt install libsecret-tools"
  echo "  - Arch Linux:    sudo pacman -S libsecret"
fi

if ! command -v agy >/dev/null 2>&1; then
  echo "Aviso: no se encontró 'agy' en PATH. Asegúrate de tener instalado Antigravity CLI."
fi

mkdir -p "$HOME/.agy-cuentas"
chmod 700 "$HOME/.agy-cuentas"

cp -f "$SRC_SCRIPT" "$DEST_SCRIPT"
chmod 600 "$DEST_SCRIPT"

mkdir -p "$(dirname "$RC_FILE")"
touch "$RC_FILE"

remove_existing_block() {
  local file="$1"
  local tmp
  tmp="$(mktemp)"
  awk -v start="$MARKER_START" -v end="$MARKER_END" '
    $0 == start { skip=1; next }
    $0 == end { skip=0; next }
    !skip { print }
  ' "$file" > "$tmp"
  mv -f "$tmp" "$file"
}

remove_existing_block "$RC_FILE"

{
  printf '\n%s\n' "$MARKER_START"
  printf '%s\n' "$SOURCE_LINE"
  printf '%s\n' "$MARKER_END"
} >> "$RC_FILE"

echo "Instalación completada para '$TARGET_SHELL':"
echo "  - Carpeta de cuentas: $HOME/.agy-cuentas (permisos 700)"
echo "  - Script instalado:   $DEST_SCRIPT (permisos 600)"
echo "  - Configuración:      $RC_FILE"

if [[ "$DO_BACKUP" -eq 1 ]] && command -v secret-tool >/dev/null 2>&1 && [[ ! -s "$HOME/.agy-cuentas/cuenta1.json" ]]; then
  if bash -c 'source "$1" && agy-guardar1' _ "$SCRIPT_DIR/shells/agy-switcher.sh"; then
    :
  else
    echo "Nota: no se detectó una sesión activa en el llavero (puedes guardarla luego con 'agy-guardar1')."
  fi
fi

echo ""
echo "Siguientes pasos:"
echo "  1. Recarga tu shell:  source $RC_FILE"
echo "  2. Si aún no guardaste cuenta1: agy-guardar1"
echo "  3. Para registrar cuenta2 sin cerrar sesión en Google:"
echo "       agy-limpiar && agy login && agy-guardar2"
echo "  4. Alterna con: agy1  o  agy2"
