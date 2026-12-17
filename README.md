# agy-orbit

A hybrid **Rust TUI + fast CLI** account switcher for **Antigravity CLI (`agy`)** on Linux (`libsecret` / KDE KWallet / GNOME Keyring) that lets you switch between multiple Google AI Pro accounts **without touching `~/.gemini`**.

All your conversations, history, plugins, MCP servers, and local settings remain intact while you switch accounts in seconds.

## Features

- **Never touches `~/.gemini`**: preserves all chat history and workspace state across account switches.
- **Interactive Rust TUI (`ratatui` + `crossterm`)**: clean terminal UI with live plan & remaining-quota bars, instant cached startup, non-blocking background refresh, and active indicator (`● ACTIVE`).
- **Live quota & plan monitoring**: displays each orbit's plan (`Pro`, `Starter`, etc.), color-coded progress bar (`>50%` green, `20–50%` yellow, `<20%` red), and automatically refreshes expired access tokens back to `orbit<N>.json` (`600`).
- **Fast CLI subcommands**: `orbit <N>`, `orbit save <N>`, `orbit refresh <N>`, `orbit remove <N>`, `orbit usage`, `orbit status [--refresh]`, `orbit eject`, plus shell shortcuts `agy1` and `agy2`.
- **Cross-shell support (`zsh`, `bash`, `fish`)**: idempotent installer adds `~/.local/bin` to `PATH` and wires shell aliases.
- **Pure-shell fallback**: if `cargo` is not installed on a machine, `install.sh` automatically configures a pure-shell `orbit` fallback for all CLI subcommands.
- **Automatic migration**: seamlessly migrates legacy backups from `~/.agy-cuentas` (`cuenta*.json`) into `~/.agy-orbit` (`orbit*.json`) with strict `700`/`600` permissions.
- **Dual keyring key awareness**: handles both `antigravity-unified` and legacy `antigravity` keyring entries, clearing the opposite entry on switch so `agy` never hits a priority conflict.

## Requirements

- **Antigravity CLI (`agy`)** installed (tested with v1.5.31).
- **`secret-tool`** (`libsecret`) with an active Secret Service daemon (KDE KWallet or GNOME Keyring):
  - **Fedora**: `sudo dnf install libsecret`
  - **Ubuntu / Debian**: `sudo apt install libsecret-tools`
  - **Arch Linux**: `sudo pacman -S libsecret`
- **Rust / Cargo** *(recommended for the interactive TUI)*: if `cargo` is unavailable, `./install.sh` falls back to shell-only CLI mode.
- **`python3`** *(optional)*: only used by the shell fallback to extract email labels from JSON files.

## Installation

```bash
git clone https://github.com/Trsitamskull/agy-orbit.git
cd agy-orbit
./install.sh
```

What `./install.sh` does:
1. Creates `~/.agy-orbit` with permissions `700`.
2. Migrates any existing `~/.agy-cuentas/cuenta*.json` files to `~/.agy-orbit/orbit*.json` (`600`).
3. Compiles `tui/` in release mode (`cargo build --release`) and installs `~/.local/bin/orbit`.
4. Installs shell hooks (`zsh`, `bash`, or `fish`) and ensures `~/.local/bin` is in `PATH`.
5. Automatically backs up any currently active keyring session to `~/.agy-orbit/orbit1.json` (skip with `--no-backup`).

Reload your shell afterwards:

- **zsh**: `source ~/.zshrc`
- **bash**: `source ~/.bashrc`
- **fish**: `source ~/.config/fish/config.fish`

Optional installer flags:

```bash
./install.sh --shell zsh   # Explicitly select zsh, bash, or fish
./install.sh --no-tui      # Skip Rust build and install shell fallback only
./install.sh --no-backup   # Do not auto-save current keyring session
```

## Interactive TUI

Run `orbit` (or `orbit tui`) to open the interactive switcher—you can manage, add multiple accounts back-to-back, and upgrade `[legacy]` sessions without ever leaving the TUI:

```text
┌──────────────────────────────────────────────────────────────────────────────┐
│ ORBIT // Antigravity Account Switcher     Active keyring: user1@example.com  │
└──────────────────────────────────────────────────────────────────────────────┘
┌ Saved Orbits (~/.agy-orbit) ─────────────────────────────────────────────────┐
│ ❯ [1] user1@example.com   Pro · [███████░░░] 72% left · updated just now ● ACTIVE
│       5h:  91% (in 4h 12m · 14:35)  │  Weekly:  72% (in 6d 9h · Dec 23 09:35)
│   [2] user2@example.com   Pro · [██████████] 96% left · updated 2m ago       │
│       5h: 100% (full)               │  Weekly:  96% (in 3d 15h · Dec 20 15:42)
│   + [Add new orbit / account] (or press 'n')                                 │
└──────────────────────────────────────────────────────────────────────────────┘
┌ Details & Status ────────────────────────────────────────────────────────────┐
│ Quota: Google AI Pro | Gemini: weekly 72% (in 6d 9h · Dec 23 09:35), 5h 91%  │
│ Quotas updated (2/2).                                                        │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│ ↑/↓ Nav  Enter Launch  n New  r Upgrade  u Usage  d Del  e Eject  q Quit     │
└──────────────────────────────────────────────────────────────────────────────┘
```

### Live Quota Caching & Background Refresh

- On startup, `orbit` immediately displays cached quotas from `~/.agy-orbit/.orbit<N>.usage.json` (mode `600`), including **5-hour (`5h`)** and **weekly** reset countdowns in your local timezone.
- In parallel, a background thread queries live plan and quota limits across all saved orbits without blocking arrow-key navigation, automatically updating expired OAuth tokens in `orbit<N>.json` and restoring your active keyring right after.
- Press **`u`** inside the TUI anytime to trigger a manual refresh (`"Refreshing quotas..."`).

### Continuous Account Onboarding (Zero-Command Setup)

1. Run `orbit`.
2. Press **`n`** (or select `+ [Add new orbit / account]` with `↑`/`↓` and press `Enter`).
3. `orbit` automatically snapshots your active keyring, clears it locally without revoking tokens, runs `agy login`, saves the new session to `~/.agy-orbit/orbit<N>.json` (`600`), and **returns straight to the TUI** with the cursor on your new orbit.
4. Repeat `n` to register as many accounts as you want in one session, or press `Enter` to launch `agy`. If you cancel `agy login` (`Ctrl+C`), `orbit` restores your previous keyring session automatically.

### TUI Keybindings

| Key | Action |
| :--- | :--- |
| `↑` / `↓` or `j` / `k` | Navigate saved orbits and `+ [Add new orbit / account]` |
| `Enter` | On an orbit: activate it and launch `agy`; on `+ [Add new orbit]`: register the next orbit |
| `n` | Snapshot & clear local keyring, run `agy login`, save next `orbit<N>.json`, and return to TUI |
| `r` | Re-authenticate selected orbit (`orbit eject` -> `agy login` -> overwrite `orbit<N>.json` as `[unified]`) and return to TUI |
| `u` | Manually refresh live plan & quota for all saved orbits in the background |
| `d` / `Del` | Delete the selected orbit after confirmation (`y` to confirm; clears keyring if active) |
| `e` | Eject local keyring (`orbit eject`) without revoking saved tokens and refresh view |
| `q` / `Esc` | Quit without modifying the keyring |

## CLI Reference

| Command | Description |
| :--- | :--- |
| `orbit` / `orbit tui` | Open the interactive terminal UI. |
| `orbit <N> [args...]` | Activate `orbit<N>.json` in the keyring and execute `agy [args...]` (e.g. `orbit 2 -c`). |
| `agy1 [args...]` | Shortcut for `orbit 1 [args...]`. |
| `agy2 [args...]` | Shortcut for `orbit 2 [args...]`. |
| `orbit save <N>` | Save the active keyring session into `~/.agy-orbit/orbit<N>.json` (mode `600`). |
| `orbit refresh <N>` | Clear local keyring, run `agy login`, and overwrite `orbit<N>.json` with a fresh `[unified]` session. |
| `orbit remove <N>` | Delete saved orbit `<N>` (aliases: `rm`, `delete`). Clears the active keyring if that orbit was active. |
| `orbit usage` | Query and print live plan & remaining quota breakdown for all saved orbits without changing the active keyring. |
| `orbit status [--refresh]` | Print saved orbits and cached quotas (pass `--refresh` / `-r` to update live first) plus `agy login --status`. |
| `orbit eject` | Clear only the local keyring (`secret-tool clear`) without calling `agy logout`. |

## Registering Multiple Accounts (CLI Workflow)

> **Important:** Do **not** run `agy logout` when adding a second account—`agy logout` can revoke the refresh token on Google's servers and invalidate your saved `orbit1.json`. Use `orbit eject` instead (or press `n` inside the TUI).

1. **Save your current account as Orbit 1** *(if not already saved during installation)*:
   ```bash
   orbit save 1
   ```
2. **Clear the local keyring without revoking tokens**:
   ```bash
   orbit eject
   ```
3. **Sign in with your second Google AI Pro account**:
   ```bash
   agy login
   ```
4. **Save it as Orbit 2**:
   ```bash
   orbit save 2
   ```
5. **Switch anytime**:
   ```bash
   agy1        # or: orbit 1
   agy2 -c     # or: orbit 2 -c (continue last conversation)
   ```

## How It Works

Antigravity CLI stores OAuth credentials in the Linux Secret Service (`org.freedesktop.Secret`) under `service="gemini"` using one of two usernames:

1. `username="antigravity-unified"` (unified OAuth flow)
2. `username="antigravity"` (legacy / fallback flow)

When `agy` starts, it checks `antigravity-unified` first and falls back to `antigravity`. Whenever `orbit` saves an account, it records whether the session came from `antigravity` in `~/.agy-orbit/.orbit<N>.key`. When switching accounts, `orbit` clears the opposite key before storing the selected JSON so an older entry never takes precedence.

## Troubleshooting / Migrating Legacy Sessions

If an account was authenticated before updating Antigravity CLI (v1.5.31+), its token was saved under the older **`[legacy]`** keyring entry (`username="antigravity"`) instead of **`[unified]`** (`username="antigravity-unified"`). Because newer versions of `agy` prefer the unified OAuth flow, switching back to a `[legacy]` orbit may cause `agy` to open the browser and prompt you to sign in again.

In the `orbit` TUI, legacy orbits are highlighted in yellow as `[legacy - press 'r' to upgrade]`. Upgrade them to `[unified]` with either method:

- **From the TUI:**
  1. Run `orbit`.
  2. Select the `[legacy - press 'r' to upgrade]` orbit and press **`r`**.
  3. Complete `agy login` in the browser; `orbit` automatically clears the local keyring first (without revoking other accounts) and overwrites `orbit<N>.json` and `.orbit<N>.key` (`antigravity-unified`) with `600` permissions.

- **From the CLI:**
  ```bash
  orbit refresh 1   # replace 1 with the orbit number to upgrade
  ```
  Or manually:
  ```bash
  orbit eject && agy login && orbit save 1
  ```

## Security

- `~/.agy-orbit` is created with `700` permissions (owner-only access).
- Every `orbit<N>.json`, `.orbit<N>.key`, and `.orbit<N>.usage.json` file is written with `600` permissions.
- `orbit*.json`, `.orbit*.key`, `.orbit*.usage.json`, `.agy-orbit/`, and `tui/target/` are excluded in `.gitignore`.
- **Never commit or share `orbit*.json` files**—they contain active OAuth refresh tokens.

## Uninstallation

Remove the `orbit` binary and shell hooks while preserving your saved accounts in `~/.agy-orbit`:

```bash
./uninstall.sh
```

To remove everything including `~/.agy-orbit` and saved session files:

```bash
./uninstall.sh --purge
```

`~/.gemini` is never touched during installation, switching, or uninstallation.

## License

[MIT](LICENSE)
