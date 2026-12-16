# Alternador de cuentas para Antigravity CLI (Fish shell)
# Sin tocar ~/.gemini

function _agy_correo_archivo
    set -l archivo $argv[1]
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
' "$archivo" 2>/dev/null
end

function _agy_guardar
    set -l num $argv[1]
    set -l dir "$HOME/.agy-cuentas"
    set -l archivo "$dir/cuenta$num.json"
    set -l keyfile "$dir/.cuenta$num.key"
    set -l tmp "$dir/.cuenta$num.tmp"
    set -l key_usada "antigravity-unified"

    mkdir -p "$dir"; and chmod 700 "$dir"

    set -l old_umask (umask)
    umask 077
    if secret-tool lookup service gemini username antigravity-unified > "$tmp" 2>/dev/null; and test -s "$tmp"
        mv -f "$tmp" "$archivo"
        chmod 600 "$archivo"
        rm -f "$keyfile"
        umask $old_umask
    else if secret-tool lookup service gemini username antigravity > "$tmp" 2>/dev/null; and test -s "$tmp"
        mv -f "$tmp" "$archivo"
        chmod 600 "$archivo"
        printf 'antigravity\n' > "$keyfile"
        chmod 600 "$keyfile"
        set key_usada "antigravity"
        umask $old_umask
    else
        rm -f "$tmp"
        umask $old_umask
        echo "Error: no se encontró ninguna sesión activa de Antigravity en el llavero." >&2
        return 1
    end

    set -l correo (_agy_correo_archivo "$archivo")
    if test -n "$correo"
        echo "Cuenta $num guardada en $archivo ($correo) [clave: $key_usada]"
    else
        echo "Cuenta $num guardada en $archivo [clave: $key_usada]"
    end
end

function _agy_usar
    set -l num $argv[1]
    set -l dir "$HOME/.agy-cuentas"
    set -l archivo "$dir/cuenta$num.json"
    set -l keyfile "$dir/.cuenta$num.key"
    set -l key_usada "antigravity-unified"

    if not test -s "$archivo"
        echo "Error: no existe $archivo. Inicia sesión con esa cuenta y ejecuta 'agy-guardar$num'." >&2
        return 1
    end

    if test -f "$keyfile"
        set -l stored_key (string trim (cat "$keyfile" 2>/dev/null))
        if test "$stored_key" = "antigravity"
            set key_usada "antigravity"
        end
    end

    if test "$key_usada" = "antigravity"
        secret-tool clear service gemini username antigravity-unified >/dev/null 2>&1; or true
        secret-tool store --label="Password for 'antigravity' on 'gemini'" service gemini username antigravity < "$archivo"; or return 1
    else
        secret-tool clear service gemini username antigravity >/dev/null 2>&1; or true
        secret-tool store --label="Password for 'antigravity-unified' on 'gemini'" service gemini username antigravity-unified < "$archivo"; or return 1
    end

    if test (count $argv) -ge 2
        agy $argv[2..-1]
    else
        agy
    end
end

function agy-guardar1
    _agy_guardar 1
end

function agy-guardar2
    _agy_guardar 2
end

function agy1
    _agy_usar 1 $argv
end

function agy2
    _agy_usar 2 $argv
end

function agy-limpiar
    secret-tool clear service gemini username antigravity-unified >/dev/null 2>&1; or true
    secret-tool clear service gemini username antigravity >/dev/null 2>&1; or true
    echo "Llavero limpiado localmente (sin revocar tokens en Google)."
    echo "Ahora ejecuta 'agy login' con la otra cuenta y luego 'agy-guardar2' (o 'agy-guardar1')."
end

function agy-cuentas
    set -l dir "$HOME/.agy-cuentas"
    for num in 1 2
        set -l archivo "$dir/cuenta$num.json"
        set -l keyfile "$dir/.cuenta$num.key"
        if test -s "$archivo"
            set -l key_usada "antigravity-unified"
            if test -f "$keyfile"
                set -l stored_key (string trim (cat "$keyfile" 2>/dev/null))
                if test "$stored_key" = "antigravity"
                    set key_usada "antigravity"
                end
            end
            set -l correo (_agy_correo_archivo "$archivo")
            if test -n "$correo"
                echo "Cuenta $num: guardada ($correo) [clave: $key_usada]"
            else
                echo "Cuenta $num: guardada [clave: $key_usada]"
            end
        else
            echo "Cuenta $num: no guardada"
        end
    end
    if type -q agy
        echo "---"
        agy login --status 2>&1; or true
    end
end
