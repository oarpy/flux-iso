# flux-iso — diseño

Fecha: 2026-12-17
Estado: aprobado (2026-12-17)

## Intención

Una ISO booteable que instala un sistema completo con Flux en un solo recorrido.
Arrancás desde un USB, un asistente en la terminal te guía paso a paso
(distribución, idioma, disco, usuario, compositor, apps) y al terminar tenés
Arch Linux o CachyOS instalado con **Flux Shell** listo para usar.

Reemplaza a [oarpy/Om](https://github.com/oarpy/Om): de Om se toma la idea y el
conocimiento de **OMI** (el instalador del sistema), no su código. OMS (apps,
compositores, shell propio, agentes de IA) ya está cubierto por Flux y se
descarta. El instalador tiene que verse como parte de Flux: misma paleta, mismo
wordmark, misma pantalla de progreso que el instalador actual
(`flux/install/tui.py`).

## Objetivos

- Una ISO UEFI x86_64 que arranca directo en el instalador.
- Distribuciones: **Arch Linux** y **CachyOS**.
- Asistente **paso a paso** (una pregunta por pantalla, lista de pasos a la
  izquierda, barra de avance arriba), con la estética de Flux.
- Instalación sobre un disco completo, con btrfs o ext4, LUKS2 opcional y
  `/home` opcional en un segundo disco.
- Al primer arranque, Flux queda instalado con el compositor y las apps que se
  eligieron en el asistente.
- Placas **NVIDIA** desde GTX 16 / RTX 20 (Turing) en adelante funcionan desde
  el primer arranque, con el driver abierto. AMD e Intel no necesitan nada
  aparte.
- Modo simulación: fuera de la ISO, el asistente entero se recorre sin tocar
  nada, y muestra cada comando que correría.
- Todo en Rust, un solo binario.

## No objetivos

- Omarchy (Omarchy 4 solo se instala desde su propia ISO, y además es un
  escritorio completo que choca con Flux).
- Otras distribuciones, arranque BIOS/legacy, Secure Boot.
- Dual boot, redimensionar particiones o instalar junto a otro sistema: siempre
  se borra el disco elegido.
- Instalación sin conexión a internet.
- Drivers de NVIDIA para placas anteriores a Turing (driver cerrado viejo o
  `nouveau` a mano) y herramientas para alternar GPU en notebooks híbridas.
- Un instalador gráfico (ventanas); es una TUI.
- Pasar el instalador actual de Flux (`flux/install/tui.py`) a Rust. Puede
  venir después (ver "Más adelante").

## Anti-objetivos (aunque funcione, sería un fracaso si…)

- …toca un disco que el usuario no eligió, o borra uno que está en uso.
- …escribe una contraseña o la passphrase de LUKS en un log, un plan o la
  pantalla.
- …ejecuta scripts remotos sin verificar (`curl | bash`). Todo lo que se baja
  está fijado a una versión.
- …se ve como un instalador genérico y no como parte de Flux.
- …deja un sistema que no arranca sin explicar qué falló y dónde está el log.

## Enfoques considerados

| Enfoque | Ventajas | Desventajas |
|---|---|---|
| **Todo en Rust** (elegido) | Mismo lenguaje que flux-core, flux-audio, flux-gamma, flux-todo y fily; un binario sin Python en la ISO; plan tipado y testeable | Hay que reescribir el motor de OMI y recrear la estética de Flux en Rust |
| Python + motor bash de OMI | Reutiliza `tui.py` y un motor ya probado en VMs; mismo esquema que el instalador de Flux | Dos lenguajes; arrastra parte de `core/lib` de Om |
| Python + archinstall | Menos código propio | archinstall no instala CachyOS; poco control del particionado; el progreso depende de interpretar su salida |

Elegido por el usuario: **todo en Rust**. La lógica y la documentación de OMI
(`docs/omi.md` y `modules/omi/` en Om) son la especificación de referencia del
motor.

## Lo que ve el usuario

### Arranque

La ISO arranca y abre el instalador sin pedir login. Para que la estética de
Flux se vea completa (truecolor, medios bloques, buena fuente), el instalador
corre dentro de un kiosco Wayland mínimo: **`cage` + `foot`** a pantalla
completa. Si no hay gráficos (por ejemplo con `nomodeset`), corre directo en la
consola de Linux y el tema baja a 16 colores, igual que hace el `Theme` de Flux
con `depth`. *(Decisión del diseñador.)*

### Pantalla de bienvenida

El logo grande de Flux con el wordmark en degradado cyan→violeta, la versión,
un resumen del hardware (CPU, GPU, RAM, discos), y el estado: UEFI y red.
Si hay una NVIDIA anterior a Turing, un aviso en amarillo: se instala igual,
pero sin driver de NVIDIA y Flux puede no arrancar bien en esa placa.
Si no hay red, aparece antes un paso **Red** para elegir una Wi-Fi y escribir
la clave (vía `iwd`, que ya viene en la ISO de Arch). Sin red no se puede
seguir.

### El asistente (estilo C, aprobado)

Una pregunta por pantalla. A la izquierda, la lista de pasos (● hecho, ▸
actual, ○ pendiente, con el valor elegido en gris al lado de los hechos);
arriba, el mini wordmark, la distro elegida, "paso N de 9" y una barra de
avance; abajo, la barra de teclas. Mockup de referencia:
`.superpowers/brainstorm/` en `flux-workspace` (opción C).

| # | Paso | Qué se elige | Notas |
|---|---|---|---|
| 1 | Distribución | Arch Linux o CachyOS | CachyOS muestra el nivel de CPU detectado (x86-64, v3, v4) y su kernel |
| 2 | Idioma y teclado | locale UTF-8 y keymap | el keymap se aplica en el momento; el idioma elegido también cambia el idioma del instalador si hay traducción |
| 3 | Zona horaria | lista filtrable de `zone1970.tab` + UTC | se propone una según el idioma |
| 4 | Disco | disco del sistema; `/home` en otro disco (opcional); tamaños | reglas de discos de OMI (abajo) |
| 5 | Almacenamiento | btrfs (por defecto) o ext4; cifrado LUKS2 sí/no y passphrase; bootloader systemd-boot (por defecto) o GRUB | |
| 6 | Usuario | nombre del equipo, usuario, contraseña (dos veces) | el usuario queda en `wheel`; root bloqueado |
| 7 | Compositor | Hyprland, Niri, Sway, Mango o Umbriel | los que soporta Flux |
| 8 | Apps y agentes | apps opcionales y agentes de IA de Flux | mismo catálogo que el instalador de Flux (`optional-packages.json`), agrupado por categoría, selección con Espacio |
| 9 | Resumen | todos los valores, más una línea **GPU** (por ejemplo "NVIDIA RTX 3070 · driver nvidia-open") que no se elige: se detecta | Enter sobre un valor vuelve a su paso; "Guardar plan"; "Instalar" |

Teclas: ↑↓ elegir, Enter siguiente, Esc atrás, Tab salta al resumen (solo
cuando los pasos obligatorios ya tienen valor), `/` filtra en las listas
largas. Esc en el paso 1 pregunta si salir.

Antes de instalar se pide **escribir el nombre del disco** (o "BORRAR") para
confirmar el borrado, como en OMI.

### Instalación

La misma pantalla de progreso del instalador de Flux: lista de pasos con
spinner y tiempos a la izquierda; a la derecha, paso actual, barra general y
del paso, y la salida en vivo (`l` alterna log completo). Si un paso falla: se
detiene, muestra el error, la ruta del log y las opciones Reintentar / Ver log
/ Salir.

### Final

Pantalla de resumen (tiempo total, distro, disco, compositor) con **Reiniciar**
o **Salir a la terminal**. Al reiniciar se pide sacar el USB.

### Primer arranque

El sistema nuevo arranca una única vez directo en la terminal de Flux (`cage` +
`foot`, con el usuario creado) y abre el **instalador de Flux de siempre**, con
el compositor y las apps ya marcados. El usuario solo confirma "Install" y
escribe su contraseña cuando Flux la pide (el modal de sudo que ya tiene). Al
terminar, ese arranque único se desactiva y el sistema sigue a SDDM con Flux.
Si falla, se puede reintentar o saltar; en el próximo arranque se vuelve a
ofrecer hasta que termine bien o el usuario lo descarte.

Por qué en el primer arranque y no dentro del instalador: `install.sh` de Flux
no corre como root, usa `sudo`, construye paquetes del AUR y activa servicios
de usuario (`systemctl --user`), cosas que en un chroot no funcionan bien.
Corriéndolo en el sistema real se usa tal como está pensado.

## Reglas que importan

### Modos

Cambia el sistema solo si se cumplen **todas**: corre como root, en la ISO
(`/run/archiso` existe) y sin `--dry-run`. Si no, **simulación**: cada pantalla
lo muestra ("◆ Simulación · sin cambios"), y cada comando que cambiaría algo se
registra en vez de ejecutarse.

### Discos (de OMI)

- Se lista cada disco de `lsblk` (sin particiones, ópticos, loop ni zram), con
  modelo, tamaño, transporte y qué tiene adentro (sistemas detectados, sistemas
  de archivos).
- Un disco se guarda por un **identificador estable** (`/dev/disk/by-id` con
  prefijo de hardware, después otro by-id, después by-path), nunca por nombre
  del kernel.
- No se ofrece: menos de 20 GiB, solo lectura, sin identificador estable.
- "En uso" (no se puede elegir en modo real): tiene algo montado o swap activa,
  volúmenes crypt/lvm/raid abiertos, o un `iso9660` (el USB de instalación).
- Particiones: ESP 1 GiB FAT32 en `/boot`; resto ext4 o btrfs (dentro de LUKS2
  si se cifra). Btrfs con subvolúmenes `@`, `@home`, `@log`, `@pkg`,
  `@snapshots` y `noatime,compress=zstd`. `/home` en otro disco: una partición
  que ocupa todo ese disco.
- Tamaño de `/`: sin tamaño, `/` ocupa todo el disco del sistema después de la
  ESP; con un tamaño (`root_size_gib`), `/` mide eso y el resto del disco queda
  sin asignar (libre). `/home` vive dentro de `/` salvo que se elija otro disco.

### Motor de instalación

Mismos pasos que OMI, en orden; se detiene en el primero que falla:

1. preflight (root, ISO, UEFI, red, comandos; lee los archivos que se copian de la ISO y compara la imagen live del USB con su `airootfs.sha512`, para que un USB dañado falle antes de tocar los discos; NTP)
2. partition (`wipefs`, `sgdisk`)
3. encrypt (`cryptsetup luksFormat`/`open`; passphrase por stdin)
4. format
5. mount
6. repositories (CachyOS: importar su clave, repos por nivel de CPU, como
   `modules/omi/distros/cachyos/distro.sh`)
7. packages (`pacstrap -K`: base de la distro + microcódigo + herramientas del
   sistema de archivos + bootloader + compositor elegido si está en los
   repos oficiales + SDDM + NetworkManager + `cage` y `foot` para el primer
   arranque + driver de GPU, ver "NVIDIA")
8. fstab (`genfstab -U`)
9. system (zona horaria, locale, keymap, hostname, hosts, hooks de
   `mkinitcpio` para LUKS, crypttab del `/home` cifrado, NetworkManager y
   `fstrim.timer`)
10. users (usuario en `wheel`, contraseña por `chpasswd` vía stdin, root
    bloqueado, sudoers validado con `visudo`)
11. bootloader (systemd-boot o GRUB; entrada de firmware con `efibootmgr`,
    borrando antes las entradas de las particiones borradas; ver "Boot
    entries" en `docs/omi.md`)
12. keyboard (keymap a XKB con `kbd-model-map` para las sesiones gráficas)
13. flux (copiar el clon de Flux fijado que trae la ISO, dejar preparado el
    primer arranque con lo elegido en los pasos 7 y 8)
14. finalize (copiar el log a `/var/log/flux-iso/install.log`, desmontar,
    cerrar LUKS)

Todo comando que cambia el sistema pasa por **un solo punto** (un trait
`Exec` con implementación real y de simulación). El log de cada corrida guarda
la salida de los pasos y, en simulación, cada comando y el contenido de cada
archivo que se escribiría. Los secretos viajan solo por stdin y nunca se
registran.

### NVIDIA

- Detección en `probe/`: controladoras de video de `lspci` (vendor `10de`). Una
  placa es Turing o posterior según la tabla de IDs de dispositivo que soporta
  el driver abierto de NVIDIA. En notebooks híbridas (Intel/AMD + NVIDIA) se
  instala el driver igual.
- **CachyOS**: se usa su herramienta, `chwd -a` dentro del chroot, que elige el
  driver para el kernel de CachyOS.
- **Arch**: `nvidia-open` (para el kernel `linux`) y `nvidia-utils`; los
  módulos de NVIDIA en `mkinitcpio` (early KMS) y `nvidia_drm.modeset=1` en la
  línea del kernel, en systemd-boot y en GRUB.
- Una NVIDIA anterior a Turing no lleva driver de NVIDIA; queda el aviso de la
  bienvenida.
- La detección y los comandos se prueban en simulación con salidas de `lspci`
  guardadas (Turing, anterior a Turing, híbrida, sin NVIDIA). La primera
  versión que diga soportar NVIDIA tiene que haberse probado en una máquina real
  con NVIDIA, porque QEMU no puede probarlo.

### Plan

Todo lo que se elige en el asistente es un **plan**: un struct serializable a
JSON, sin secretos. `--export-plan FILE` corre el asistente y guarda el plan;
`--plan FILE` lo carga y va directo al resumen (los secretos se piden ahí). Un
plan se valida de nuevo al cargarlo y antes de instalar, discos incluidos.

### Flux en el sistema nuevo

- La ISO trae **una copia de Flux fijada a un commit** de `oarpy/flux`: un
  clon de git en ese commit, con su `.git`, como el que `install.sh` arma en
  `~/.cache/flux-installer`. El commit está escrito en `iso/flux-commit` y el
  build de la ISO falla si el clon no coincide. El paso 13 lo copia a
  `~/.cache/flux-installer` del usuario nuevo.
- **Antes de correr el instalador de Flux, ese clon pasa a la última release**
  de `oarpy/flux` (`flux-firstboot --fetch`, como el usuario): el tag sale de a
  dónde redirige `github.com/oarpy/flux/releases/latest` (sin la API, sin
  límite de pedidos) y se baja con `git fetch --depth 1` + `reset --hard`. Lo
  hacen los dos caminos: "Instalar Flux ahora" en la pantalla final (en el
  chroot) y el primer arranque (después de tener red; en un reintento se
  vuelve a probar mientras no haya funcionado). Si no hay release, el tag no
  parece una versión (`v<número>...`) o la descarga falla, se instala la copia
  de la ISO y se avisa en la terminal. Después Flux se actualiza solo, como
  siempre. Así una ISO vieja instala igual el Flux actual, e `iso/flux-commit`
  solo hace falta subirlo cuando cambia lo que flux-iso espera del instalador.
- El catálogo de apps del paso 8 sale del `optional-packages.json` de ese mismo
  commit.
- **Opciones del instalador de Flux** (SDDM, wallpapers, telemetría): la ISO no
  las pregunta ni las fija; en el primer arranque se ven con los valores por
  defecto de Flux y el usuario las cambia ahí si quiere. La ISO tampoco activa
  SDDM: lo hace Flux (`setup_sddm`). *(Decisión del diseñador.)*
- **Red en el sistema nuevo**: si la ISO se conectó por Wi-Fi, esa red se copia
  al sistema nuevo como perfil de NetworkManager de root (modo 600), para que el
  primer arranque tenga internet. La clave nunca va al log ni a la simulación
  (ahí aparece como `<oculta>`). Si igual no hay red, el primer arranque muestra
  `nmtui` antes de abrir Flux. *(Decisión del diseñador.)*
- **Si el primer arranque no termina**: hasta que Flux quede instalado o el
  usuario lo descarte, cada inicio vuelve a ofrecerlo. Si lo descarta, el
  sistema arranca a la consola con un mensaje que dice cómo correrlo después
  (`flux-firstboot`). No se instala una sesión gráfica de repuesto.
  *(Decisión del diseñador.)*
- **Cambios necesarios en Flux** (chicos, en `flux/install`):
  - una variable `FLUX_COMPOSITORS` para fijar el compositor sin detectarlo (en
    el primer arranque no hay ninguno corriendo, y Mango o Umbriel pueden no
    estar instalados todavía);
  - `FLUX_OPTIONAL_PKGS` ya deja esas apps marcadas en la TUI interactiva
    (`install.sh` llama a `set_optional_pkgs` antes de `run_installer_ui`, que
    se las pasa a `tui.py` como `optional_selected`); solo falta un test que lo
    fije.
  - Estos cambios van primero en el plan: el commit de Flux que fija la ISO
    tiene que incluirlos.

## Estructura del proyecto (propuesta)

Repo nuevo **`oarpy/flux-iso`** *(nombre: decisión del diseñador, cambiable)*,
Rust edition 2024 como los demás proyectos de Flux:

- `src/` — el binario `flux-iso`
  - `ui/` — tema (paleta y degradado de Flux, niveles de color), wordmark,
    pantallas del asistente, progreso, final; `ratatui` + `crossterm`
  - `plan/` — el plan, validación, carga/guardado
  - `probe/` — detección de hardware, discos (`lsblk --json`), red, UEFI, CPU
  - `engine/` — los 14 pasos, `Exec` real y simulado, log
  - `distro/` — Arch y CachyOS
  - `i18n/` — inglés y español para empezar
- `iso/` — perfil de archiso basado en `releng`: el binario, `cage`, `foot`, una
  fuente monoespaciada, el clon de Flux fijado, y el arranque automático del
  instalador
- `firstboot/` — el servicio de un solo uso del primer arranque
- `docs/`, `tests/`, CI que compila, testea y arma la ISO

## Pruebas

- Unitarias: validación del plan, reglas de discos con salidas de `lsblk`
  guardadas, nivel de CPU de CachyOS, kernel cmdline.
- Del motor en simulación: para planes de ejemplo (Arch/ext4, CachyOS/btrfs +
  LUKS, `/home` aparte, GRUB), la lista de comandos y archivos que se
  generarían se compara con una referencia guardada.
- NVIDIA: ver la sección "NVIDIA".
- De la interfaz: snapshots de cada pantalla con el `TestBackend` de ratatui,
  como hace `tui.py --snapshot`.
- En VM: QEMU + OVMF con uno y dos discos, para cada distro y bootloader, antes
  de cualquier release. Hasta que eso pase, el modo real pide
  `--experimental-install`, como OMI.

## Lo que queda a criterio del que construye

- Crates concretos (más allá de `ratatui`/`crossterm`/`serde`), estructura
  interna de módulos, manejo de errores.
- Cómo se dibujan el logo y el degradado en ratatui, siempre que se vea como
  `flux/install/tui.py`.
- Los tamaños mínimos de terminal y cómo se adapta a pantallas chicas.
- Cómo se arma la ISO en CI (contenedor de Arch, `mkarchiso`) y cómo se
  publican el ISO y su checksum.
- El detalle del servicio de primer arranque (autologin único, `cage` + `foot`,
  cómo se desactiva), respetando lo de "Primer arranque".

## Más adelante

- Sacar la estética a un crate `flux-tui` compartido y pasar el instalador de
  Flux a Rust.
- Snapshots de btrfs antes de cada `flux update`.
- Archivar `oarpy/Om` en GitHub una vez que flux-iso instale de verdad.
