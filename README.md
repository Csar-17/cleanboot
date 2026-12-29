# CleanBoot

Gestor minimalista, transparente y **reversible** de elementos de inicio, tareas programadas y servicios de Windows escrito en Rust (`eframe` + `glow`, sin `wgpu`, sin telemetría y con **0 ms de CPU en reposo**).

> **Nota sobre Windows SmartScreen:** los ejecutables de *Releases* no incluyen firma digital comercial, por lo que Windows puede mostrar una advertencia al abrirlos por primera vez (*Más información → Ejecutar de todas formas*). El código fuente completo está disponible en este repositorio si prefieres compilarlo tú mismo.

## Características principales (v0.2.0)

- **Inicio (`Run`, `RunOnce`, `WOW6432Node` y carpetas `Startup`):** lectura y alternancia reversible mediante `StartupApproved`, inspección de ejecutables, resolución de `.lnk`, detección de rutas rotas (`No encontrado`) y metadatos PE (`CompanyName` / `FileDescription`).
- **Tareas programadas (`schtasks /query /xml ONE`):** análisis independiente del idioma de Windows (sin depender de cabeceras CSV traducidas) y control reversible (`/enable` / `/disable`).
- **Servicios de Windows (Win32 SCM nativo):** enumeración por `EnumServicesStatusExW` y `QueryServiceConfigW`, filtro por defecto para ocultar servicios de Microsoft/Windows, protección explícita de servicios esenciales del sistema en solo lectura y cambio de inicio (`Automático`, `Manual`, `Deshabilitado`).
- **Eliminación segura con respaldo previo (solo rutas rotas / huérfanas):**
  - **Servicios (`DeleteService`):** exporta primero `HKLM\SYSTEM\CurrentControlSet\Services\<nombre>` a un archivo `.reg` dentro de `backups/` (`reg.exe export ... /y`) junto con el snapshot JSON; si la exportación falla o el servicio sigue en ejecución, el borrado se aborta.
  - **Inicio (`Run` / `RunOnce`):** respalda el valor exacto, la clave `.reg` y `StartupApproved` antes de usar `RegDeleteValueW`.
  - **Carpetas de inicio:** mueve el archivo a `backups/startup_removed/` en lugar de borrarlo de forma permanente.
  - **Tareas programadas:** exporta el XML de la tarea en `backups/` antes de ejecutar `schtasks /delete /tn "<ruta>" /f`.
  - Todos los cambios y eliminaciones pueden revertirse desde la pestaña **Respaldos → Restaurar**.
- **Asistente transparente `Sugerencias`:**
  - Analiza el catálogo curado [`data/services_db.json`](data/services_db.json) sobre los datos ya cargados.
  - **Grupo A:** entradas huérfanas (`No encontrado`) candidatas a limpieza segura con respaldo.
  - **Grupo B:** servicios en `Automático` / `En ejecución` y actualizadores conocidos con descripción, riesgo y nota de efecto secundario (todos desmarcados por defecto; los servicios ya en `Manual + Detenido` no se marcan para deshabilitar).
  - Ningún cambio se aplica sin revisión con checkboxes y confirmación explícita (**`Aplicar seleccionados (con respaldo)`**).

## Compilación con Cargo

> En Windows con Visual Studio Build Tools, carga `vcvars64.bat` si `link.exe` no está en el `PATH`.

```powershell
# Formato y lint estricto
cargo fmt
cargo clippy --all-targets -- -D warnings

# Pruebas unitarias y validación del catálogo
cargo test

# Compilación optimizada (LTO, codegen-units = 1, strip)
cargo build --release
```

## Modo portable y verificación solo lectura

- Crea un archivo vacío llamado `portable` junto a `cleanboot.exe` para guardar los respaldos en `./backups/` en lugar de `%APPDATA%\cleanboot\backups\`.
- Ejecuta `cleanboot.exe --counts` para consultar por consola los totales detectados y las sugerencias en modo solo lectura sin abrir ventana ni modificar el sistema.

## Otras herramientas de la suite

- [`fastview`](https://github.com/Csar-17/fastview) — visor de imágenes ligero (`glow`).
- [`fastshot`](https://github.com/Csar-17/fastshot) — capturas nativas Win32 con *Pin to screen*.
- [`linkpull`](https://github.com/Csar-17/linkpull) — descargador de vídeo/audio sobre `yt-dlp` y `ffmpeg`.
- [`logpeek`](https://github.com/Csar-17/logpeek) — visor de logs pesados *(en pausa en `v0.1.0`)*.
