# dotsync-tui

TUI y CLI en Rust para ver y reparar los **symlinks de tus dotfiles**. Compara
tu repo de dotfiles con tu `$HOME` y te dice, archivo por archivo, qué está
enlazado, qué falta, qué está roto, qué choca con un archivo real y qué tiene
cambios sin commitear.

```
┌ dotsync · 2 archivos · 1 sin enlazar ┐
│ conflicto .bashrc  ●sin commit        │
│ ok        .config/app/conf            │
└───────────────────────────────────────┘
```

## Instalación

```sh
cargo install dotsync-tui     # instala `dotsync-tui` (y el alias corto `dotsync`)
# asegurate de tener ~/.cargo/bin en tu PATH
# si ya tenés un alias o función llamada `dotsync`, usá siempre `dotsync-tui`
```

Linux, macOS y Windows (en Windows crear symlinks requiere modo desarrollador
o permisos de administrador).

## Uso

```sh
dotsync-tui                          # TUI; detecta ~/dotfiles, ~/.dotfiles o ~/.config/dotstate/storage
dotsync-tui --repo ~/dotfiles            # TUI con un repo explícito
dotsync-tui --repo ~/dotfiles --check    # sin TUI; sale con 1 si hay algo sin enlazar
dotsync-tui --repo ~/dotfiles --summary  # conteos por estado, problemas, sin commitear y backups
dotsync-tui --repo ~/dotfiles --fix      # enlaza lo que falta o está roto; omite conflictos
dotsync-tui --repo ~/dotfiles --fix --force  # también reemplaza links ajenos y respalda conflictos
export DOTSYNC_REPO=~/dotfiles       # para no repetir --repo
```

El repo tiene que **reflejar tu HOME**: `repo/.config/nvim/init.lua` se enlaza en
`~/.config/nvim/init.lua`. Si tu repo guarda todo bajo un prefijo, usá
`--subdir prefijo`. Un directorio padre enlazado entero al repo cuenta como
enlazado. Se ignoran `.git`, `.gitignore`, `README.md` y `LICENSE` de la raíz.

| Estado | Significa |
|---|---|
| `ok` | el destino resuelve al archivo del repo |
| `falta` | no existe nada en el destino |
| `roto` | symlink colgando |
| `otro-link` | symlink que apunta a otro lado |
| `conflicto` | hay un archivo real en el destino |

Teclas: `j`/`k` mover · `l` enlazar · `u` desenlazar · `L` enlazar todo lo que
falta · `d` diff · `r` recargar · `q` salir.

## Qué hace (y qué no)

- Enlazar un **conflicto** mueve tu archivo a `<archivo>.dotsync-bak`; no lo borra.
- `L` solo toca los que **faltan**; los conflictos los resolvés uno a uno con `l`.
- Desenlazar se niega a tocar algo que no sea un symlink.
- Nunca copia contenido *a través* de un symlink.
- No soporta layouts donde el nombre en el repo difiere del destino (por
  ejemplo `nvim/` → `~/.config/nvim`).

## Como librería

El crate expone `dotsync` (`scan`, `link`, `unlink`, `fix`, `summarize`, `status_of`, `git_dirty`).

## Desarrollo

```sh
cargo test && cargo clippy --all-targets
```

## Licencia

MIT
