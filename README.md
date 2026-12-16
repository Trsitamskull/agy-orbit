# agy-account-switcher

Alternador ligero para cambiar entre **dos cuentas de Google AI Pro** en **Antigravity CLI (`agy`)** en Linux (Fedora KDE, GNOME, Arch, Ubuntu, etc.) usando el llavero del sistema (`secret-tool` / `libsecret` / KWallet / GNOME Keyring), **sin borrar ni modificar `~/.gemini`**.

De esta manera conservas intactos todos tus chats, historial, extensiones, servidores MCP y configuración local mientras alternas de cuenta en segundos.

## Características

- **No toca `~/.gemini`**: tus conversaciones e historial permanecen siempre disponibles.
- **Compatible con `zsh`, `bash` y `fish`**: incluye instalador automático e idempotente (`./install.sh`) y desinstalador (`./uninstall.sh`).
- **Seguro por defecto**: guarda los tokens en `~/.agy-cuentas` con permisos `700` para la carpeta y `600` para cada archivo JSON.
- **Soporte automático de claves del llavero**: detecta si tu versión de Antigravity CLI guardó la sesión bajo `antigravity-unified` o `antigravity`, limpiando la clave opuesta al cambiar de cuenta para evitar conflictos de prioridad.
- **Paso limpio de argumentos**: puedes ejecutar `agy1 -c`, `agy2 -p "..."`, etc.

## Requisitos

- **Antigravity CLI (`agy`)** instalado (probado con v1.5.31).
- **`secret-tool`** (`libsecret`) y un llavero activo (KWallet en KDE Plasma o GNOME Keyring):
  - **Fedora**: `sudo dnf install libsecret`
  - **Ubuntu / Debian**: `sudo apt install libsecret-tools`
  - **Arch Linux**: `sudo pacman -S libsecret`
- **`python3`** *(opcional)*: se usa únicamente para mostrar el correo asociado al guardar o listar cuentas.

## Instalación rápida

```bash
git clone https://github.com/Trsitamskull/agy-account-switcher.git
cd agy-account-switcher
./install.sh
```

El instalador detectará tu shell activo (`$SHELL`), copiará el script a `~/.agy-cuentas/` con permisos `600`, agregará la carga automática a `~/.zshrc`, `~/.bashrc` o `~/.config/fish/config.fish` y, si ya tienes una sesión activa en el llavero, la respaldará automáticamente como `cuenta1.json`.

Después, recarga la configuración de tu shell:

- **zsh**: `source ~/.zshrc`
- **bash**: `source ~/.bashrc`
- **fish**: `source ~/.config/fish/config.fish`

Si deseas instalarlo para un shell específico:

```bash
./install.sh --shell zsh   # o bash / fish
```

## Instalación manual (opcional)

Si prefieres no usar `./install.sh`:

1. Crea `~/.agy-cuentas` con permisos `700`:
   ```bash
   mkdir -p ~/.agy-cuentas && chmod 700 ~/.agy-cuentas
   ```
2. Copia `shells/agy-switcher.sh` (para `zsh`/`bash`) o `shells/agy-switcher.fish` (para `fish`) y cárgalo en tu archivo de configuración (`~/.zshrc`, `~/.bashrc` o `~/.config/fish/config.fish`).

## Cómo registrar tus 2 cuentas paso a paso

> **Importante:** Al registrar la segunda cuenta, **no uses `agy logout`**, ya que `agy logout` puede revocar el token de sesión en los servidores de Google e invalidar `cuenta1.json`. Usa `agy-limpiar` para vaciar solo el llavero local.

1. **Guarda tu cuenta actual como Cuenta 1** *(si el instalador no lo hizo ya)*:
   ```bash
   agy-guardar1
   ```
2. **Limpia el llavero localmente** (mantiene intacto `cuenta1.json`):
   ```bash
   agy-limpiar
   ```
3. **Inicia sesión con tu segunda cuenta de Google AI Pro**:
   ```bash
   agy login
   ```
4. **Guarda esa sesión como Cuenta 2**:
   ```bash
   agy-guardar2
   ```
5. **Verifica el estado de tus cuentas**:
   ```bash
   agy-cuentas
   ```

## Comandos disponibles

| Comando | Descripción |
| :--- | :--- |
| `agy1 [args]` | Carga `cuenta1.json` en el llavero del sistema y ejecuta `agy [args]`. |
| `agy2 [args]` | Carga `cuenta2.json` en el llavero del sistema y ejecuta `agy [args]`. |
| `agy-guardar1` | Guarda la sesión activa actual del llavero en `~/.agy-cuentas/cuenta1.json` (`600`). |
| `agy-guardar2` | Guarda la sesión activa actual del llavero en `~/.agy-cuentas/cuenta2.json` (`600`). |
| `agy-cuentas` | Muestra qué cuentas están guardadas, su correo y el estado actual (`agy login --status`). |
| `agy-limpiar` | Borra la sesión activa solo del llavero local para iniciar sesión con otra cuenta sin revocar tokens guardados. |

## Cómo funciona internamente

Antigravity CLI almacena su token OAuth en el servicio de secretos del escritorio (`org.freedesktop.Secret`) bajo `service="gemini"` con uno de estos dos nombres de usuario según el flujo de inicio de sesión:

1. `username="antigravity-unified"` (flujo unificado de OAuth)
2. `username="antigravity"` (flujo clásico / respaldo)

Al ejecutar `agy`, el CLI revisa primero `antigravity-unified` y luego `antigravity`. Por eso:
- `agy-guardar1` / `agy-guardar2` buscan primero `antigravity-unified` y, si no existe, respaldan `antigravity` anotando la clave usada en `.cuentaN.key` (`chmod 600`).
- `agy1` / `agy2` eliminan la clave opuesta en el llavero local antes de cargar la cuenta elegida, evitando que una sesión anterior quede con mayor prioridad.

## Seguridad

- Los archivos `cuenta1.json` y `cuenta2.json` contienen credenciales OAuth de tu cuenta de Google. **Nunca los subas a Git ni los compartas.**
- `~/.agy-cuentas` se crea con permisos `700` (solo lectura/escritura/ejecución para tu usuario) y cada `.json` con permisos `600`.
- El archivo `.gitignore` del repositorio excluye explícitamente `cuenta*.json`, `.cuenta*.key` y `.agy-cuentas/`.

## Desinstalación

Para quitar los comandos de tu shell manteniendo tus respaldos en `~/.agy-cuentas`:

```bash
./uninstall.sh
```

Si también quieres borrar `~/.agy-cuentas` y todas las sesiones guardadas:

```bash
./uninstall.sh --purge
```

## Licencia

[MIT](LICENSE)
