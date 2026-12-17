# flux-iso — hoja de ruta de planes

Spec: `docs/superpowers/specs/2026-12-17-flux-iso-design.md`

El diseño cubre cinco piezas que se pueden construir y probar por separado. Cada
una tiene su propio plan; cada plan deja software que funciona y se prueba solo.
Los planes 3 a 5 se escriben cuando el anterior está hecho, para que partan del
código real y no de suposiciones.

| # | Plan | Repo | Deja funcionando | Estado |
|---|---|---|---|---|
| 1 | `2026-12-17-flux-compositors-env.md` | `oarpy/flux` | `FLUX_COMPOSITORS` fija el compositor del instalador de Flux; test que fija que `FLUX_OPTIONAL_PKGS` marca las apps en la TUI | escrito |
| 2 | `2026-12-17-flux-iso-wizard.md` | `oarpy/flux-iso` | el binario `flux-iso`: bienvenida, los 9 pasos, resumen, confirmación y `--export-plan`/`--plan`, en simulación, con la estética de Flux | escrito |
| 3 | motor de instalación | `oarpy/flux-iso` | `Exec` real/simulado, los 14 pasos para Arch y CachyOS, pantalla de progreso, error y final; referencias de comandos por plan de ejemplo | pendiente |
| 4 | NVIDIA | `oarpy/flux-iso` | detección Turing+, `chwd`/`nvidia-open`, aviso de placas viejas, línea GPU en el resumen | pendiente |
| 5 | ISO y primer arranque | `oarpy/flux-iso` | perfil archiso con `cage`+`foot`, paso Red (iwd), teclado del paso 2 aplicado en vivo (XKB en `cage`, `loadkeys` en consola), Flux fijado a un commit, servicio `flux-firstboot`, Wi-Fi copiada, pruebas en QEMU+OVMF, CI que publica la ISO | pendiente |

Orden: 1 y 2 pueden ir en paralelo (no se tocan). 3 necesita 2. 4 necesita 3.
5 necesita 1 y 3.
