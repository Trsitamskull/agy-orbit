# Alternador de cuentas para Antigravity CLI (compatible con bash y zsh)
# Sin tocar ~/.gemini

_agy_correo_archivo() {
  local archivo="$1"
  command -v python3 >/dev/null 2>&1 || return 0
  python3 - "$archivo" 2>/dev/null <<'PY'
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

_agy_guardar() {
  local num="$1"
  local dir="$HOME/.agy-cuentas"
  local archivo="$dir/cuenta${num}.json"
  local keyfile="$dir/.cuenta${num}.key"
  local tmp="$dir/.cuenta${num}.tmp"
  local key_usada="antigravity-unified"
  local rc=0
  local correo

  mkdir -p "$dir" && chmod 700 "$dir"

  (
    umask 077
    if secret-tool lookup service gemini username antigravity-unified > "$tmp" 2>/dev/null && [ -s "$tmp" ]; then
      mv -f "$tmp" "$archivo"
      chmod 600 "$archivo"
      rm -f "$keyfile"
      exit 0
    elif secret-tool lookup service gemini username antigravity > "$tmp" 2>/dev/null && [ -s "$tmp" ]; then
      mv -f "$tmp" "$archivo"
      chmod 600 "$archivo"
      printf 'antigravity\n' > "$keyfile"
      chmod 600 "$keyfile"
      exit 2
    else
      rm -f "$tmp"
      exit 1
    fi
  ) || rc=$?

  if [ "$rc" -eq 1 ]; then
    echo "Error: no se encontró ninguna sesión activa de Antigravity en el llavero." >&2
    return 1
  fi
  [ "$rc" -eq 2 ] && key_usada="antigravity"

  correo="$(_agy_correo_archivo "$archivo")"
  if [ -n "$correo" ]; then
    echo "Cuenta ${num} guardada en $archivo ($correo) [clave: $key_usada]"
  else
    echo "Cuenta ${num} guardada en $archivo [clave: $key_usada]"
  fi
}

_agy_usar() {
  local num="$1"
  shift
  local dir="$HOME/.agy-cuentas"
  local archivo="$dir/cuenta${num}.json"
  local keyfile="$dir/.cuenta${num}.key"
  local key_usada="antigravity-unified"
  local stored_key=""

  if [ ! -s "$archivo" ]; then
    echo "Error: no existe $archivo. Inicia sesión con esa cuenta y ejecuta 'agy-guardar${num}'." >&2
    return 1
  fi

  if [ -f "$keyfile" ]; then
    IFS= read -r stored_key < "$keyfile" || true
    if [ "$stored_key" = "antigravity" ]; then
      key_usada="antigravity"
    fi
  fi

  if [ "$key_usada" = "antigravity" ]; then
    secret-tool clear service gemini username antigravity-unified >/dev/null 2>&1 || true
    secret-tool store --label="Password for 'antigravity' on 'gemini'" service gemini username antigravity < "$archivo" || return 1
  else
    secret-tool clear service gemini username antigravity >/dev/null 2>&1 || true
    secret-tool store --label="Password for 'antigravity-unified' on 'gemini'" service gemini username antigravity-unified < "$archivo" || return 1
  fi

  agy "$@"
}

agy-guardar1() { _agy_guardar 1; }
agy-guardar2() { _agy_guardar 2; }
agy1() { _agy_usar 1 "$@"; }
agy2() { _agy_usar 2 "$@"; }

agy-limpiar() {
  secret-tool clear service gemini username antigravity-unified >/dev/null 2>&1 || true
  secret-tool clear service gemini username antigravity >/dev/null 2>&1 || true
  echo "Llavero limpiado localmente (sin revocar tokens en Google)."
  echo "Ahora ejecuta 'agy login' con la otra cuenta y luego 'agy-guardar2' (o 'agy-guardar1')."
}

agy-cuentas() {
  local dir="$HOME/.agy-cuentas"
  local num archivo keyfile key_usada stored_key correo
  for num in 1 2; do
    archivo="$dir/cuenta${num}.json"
    keyfile="$dir/.cuenta${num}.key"
    if [ -s "$archivo" ]; then
      key_usada="antigravity-unified"
      if [ -f "$keyfile" ]; then
        IFS= read -r stored_key < "$keyfile" || true
        [ "$stored_key" = "antigravity" ] && key_usada="antigravity"
      fi
      correo="$(_agy_correo_archivo "$archivo")"
      if [ -n "$correo" ]; then
        echo "Cuenta ${num}: guardada ($correo) [clave: $key_usada]"
      else
        echo "Cuenta ${num}: guardada [clave: $key_usada]"
      fi
    else
      echo "Cuenta ${num}: no guardada"
    fi
  done
  if command -v agy >/dev/null 2>&1; then
    echo "---"
    agy login --status 2>&1 || true
  fi
}
