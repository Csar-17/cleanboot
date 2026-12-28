# CleanBoot

Gestor visual seguro de elementos de inicio, servicios y tareas programadas de Windows escrito en Rust.

## Estado actual

**Esqueleto inicial:** el repositorio contiene únicamente la estructura base de módulos (`db`, `platform`, `safety`, `ui`), el manifiesto `assets/app.manifest`, los archivos iniciales de catálogo en `data/` y la configuración de Cargo y CI/CD. La lógica de integración con las APIs de Windows e interfaz gráfica está pendiente.

## Compilación con Cargo

```powershell
# Verificación rápida
cargo check

# Compilación de desarrollo
cargo build

# Compilación optimizada (LTO, codegen-units = 1, strip)
cargo build --release

# Ejecutar pruebas
cargo test
```

## Assets pendientes

La carpeta `assets/` ya incluye `app.manifest` (`asInvoker`), además de un marcador `.gitkeep`. Los recursos gráficos pendientes (`icon.ico`, `demo.gif`) se añadirán en futuras iteraciones.
