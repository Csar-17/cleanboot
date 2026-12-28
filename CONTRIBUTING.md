# Contribuir a CleanBoot

¡Gracias por tu interés en contribuir! Este proyecto sigue un flujo estándar con Cargo enfocado en seguridad y reversibilidad en Windows.

## Compilación y verificación local

```powershell
cargo check
cargo build
cargo test
```

## Formato y calidad de código

Antes de enviar cambios, verifica el formato y ejecuta Clippy sin advertencias:

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

Si `cargo fmt --check` reporta diferencias, formatéalo con:

```powershell
cargo fmt
```

## Reglas para Pull Requests

1. Crea una rama descriptiva desde `main` (`feat/...`, `fix/...`, `data/...`).
2. Mantén los cambios acotados a un único objetivo por PR.
3. Si modificas `data/services_db.json`, valida que cumpla `data/services_db.schema.json`.
4. Asegúrate de que `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` y `cargo test` pasen en local.
