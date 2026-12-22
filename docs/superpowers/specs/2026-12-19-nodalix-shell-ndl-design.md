# Nodalix Shell propia en NDL (0.8.0): diseño

Estado: **borrador para aprobación de Daniel**. No hay código de producto todavía.

## Intención

Nodalix Shell debe dejar de ser «GNOME Shell con extensiones de terceros» y
pasar a ser la shell de Nodalix: el mismo aspecto y las mismas funciones que
tiene hoy, pero dibujada con NDL y con el código de cada función dentro del
repo, mantenido por nosotros. El objetivo de fondo es que el sistema sea
nuestro: que lo que se ve y se toca en el escritorio sea NDL de punta a punta.

Decisión de Daniel (2026-12-19): **Shell NDL sobre Mutter, por fases.** Mutter
sigue siendo el compositor; la interfaz es nuestra. Un compositor propio queda
fuera de la 0.8.0.

## Cómo está hoy (verificado en `main`, 0.7.0)

- Fork de GNOME Shell 51.1 fijado a un commit (`packaging/nodalix-gnome-shell`),
  parcheado por `tools/prepare-nodalix-shell.py` con anclas que fallan si
  upstream cambia. El código propio entra como `js/nodalix/` en la gresource.
- 11 módulos empaquetados que se cargan desde `modules.js`, no desde el gestor
  de extensiones. Casi todos son extensiones de terceros con sus esquemas:
  dash-to-dock (~14k líneas JS), blur-my-shell (~16k), tiling-assistant (~13k),
  multi-monitors-bar (~11k), global-menu (~4k), rounded-window-corners (~1,4k),
  glocalsend (~1,8k), más cinco módulos pequeños nuestros (auto-tiling,
  shake-pointer, web-search, startup-cursor, connect). Hanabi y nowplaying
  completan la lista.
- El aspecto lo da la hoja de GNOME Shell (Adwaita). `nodalia-design` tiene
  adaptadores para GTK, QML, Qt widgets, egui y web, pero **ninguno para la
  hoja St de la shell**.
- La sesión se llama «Nodalix (GNOME)», con `XDG_CURRENT_DESKTOP=GNOME`.
- El perfil de Daniel vive en `gnome/nodalix-shell/profile.json` y se aplica
  con `gnome/migration/nodalix_profile.py` (set-if-unset).

## Objetivos

1. Toda la interfaz de la shell en NDL: barra, dock, vista de apps
   (Súper+Espacio), ajustes rápidos, notificaciones y calendario, selector de
   ventanas, OSD, bloqueo y acceso (GDM), diálogos del sistema.
2. Paridad de funciones con la 0.7.0 para el uso de Daniel: dock, barra en
   todos los monitores, blur, esquinas redondeadas, mosaico, menú global,
   búsqueda web, shake pointer, reproductor en la barra, Enlace móvil,
   GLocalSend, fondo animado y la transición de acceso.
3. Cada función es código propio dentro de la shell, con nombre y esquema
   propios (`os.nodalix.shell.*`), sin cargar una copia de una extensión de
   terceros.
4. Migración sin pérdidas: los ajustes que el usuario ya tiene (dconf de las
   extensiones) se leen una vez y se pasan a los esquemas nuevos.
5. Estabilidad por encima de novedades: la prioridad que Daniel marcó
   (actualizador, migraciones, recuperación, arranque) no se rebaja.

## No objetivos

- Compositor nuevo (Smithay, wlroots): queda como línea futura. Los tokens y
  componentes NDL de esta fase se diseñan para poder reutilizarlos.
- Salir de GJS/St/Clutter en esta fase.
- Soportar extensiones de terceros que sustituyan piezas de la shell.
  Las extensiones opcionales del usuario siguen funcionando por el gestor
  estándar.
- Cambiar el diseño que Daniel ya tiene: «muy similar al de ahora».

## Anti-objetivos (fracaso aunque «funcione»)

- Una sesión que no arranca o se queda en negro tras actualizar.
- Perder ajustes del usuario en la migración.
- Perder pantalla compartida, VRR, multimonitor o teclado por tocar la shell.
- Una hoja NDL que se vea bien en claro y ilegible en oscuro (ya pasó con
  el texto blanco en tema claro; ver `nodalia-design#126`).
- Degradados o brillos decorativos que NDL no tiene.

## Aproximaciones consideradas

1. **Shell NDL sobre Mutter, por fases (elegida).** Reutiliza Mutter y el
   motor de la shell; reescribe interfaz y módulos como código propio.
   Riesgo medio, cabe en 0.8.0 por olas.
2. Compositor propio en Rust: máximo control, pero hay que rehacer GPU,
   multimonitor, escala fraccionaria, IME, pantalla compartida, accesibilidad
   y GDM. Descartada para 0.8.0.
3. Solo hoja de estilos NDL sobre la shell actual: rápido, pero las
   funciones seguirían siendo extensiones ajenas. Descartada.

## Diseño

### Capa 0: adaptador NDL para St

- Nuevo paquete `packages/gnome-shell` en `nodalia-design` que genera, desde
  los tokens DTCG, `nodalix-shell.css` (claro, oscuro, acento) con las mismas
  variables `--ndl-*` que GTK. St admite un subconjunto de CSS: el adaptador
  resuelve los tokens a valores fijos al compilar y tiene tests de que no
  aparece nada que St no entienda.
- `prepare-nodalix-shell.py` sustituye la hoja de tema de GNOME por esta
  (ancla nueva, falla cerrada como las demás). Fuente: Adwaita Sans.
- Criterio de aceptación: las capturas de la shell en claro y oscuro con el
  acento amarillo de Daniel, comparadas con las de hoy, cambian solo en los
  detalles NDL (radios, tipografía, tamaños), no en la disposición.

### Capa 1: módulos propios en `js/nodalix/`

Cada módulo tiene la misma interfaz mínima (`enable()`, `disable()`,
esquema `os.nodalix.shell.<módulo>`) y un interruptor propio. `modules.js`
carga módulos nativos y, durante la transición, puede cargar el equivalente
heredado.

| Módulo propio | Sustituye a | Cómo se hace |
|---|---|---|
| `panel` | barra GNOME + multi-monitors-bar | Barra NDL en cada monitor, con el reloj, ajustes rápidos y menú global |
| `dock` | dash-to-dock | Dock NDL; se parte de la lógica de dash-to-dock que Daniel usa, recortada a lo usado, con nuestro nombre y esquema |
| `appview` | vista de apps de GNOME | Súper+Espacio con carpetas, búsqueda y rejilla NDL |
| `effects` | blur-my-shell + rounded-window-corners | Efectos Clutter propios (blur y recorte redondeado) solo para barra, dock, menús y ventanas |
| `tiling` | tiling-assistant + auto-tiling | Un solo módulo de mosaico con los atajos y huecos de Daniel |
| `globalmenu` | global-menu | Port del menú global actual |
| `nowplaying`, `websearch`, `shake`, `cursor`, `connect` | módulos pequeños | Se mueven tal cual a `js/nodalix/` |
| `localsend`, `wallpaper` | glocalsend, hanabi | Se mantienen como módulos opcionales, con su estilo NDL |

«Port» significa conservar el aviso de copyright y la licencia del
original en el fichero y en `NOTICE`, como ya hace `gnome/extensions/UPSTREAM.md`.

### Ajustes y migración

- Esquema nuevo `os.nodalix.shell` con subesquemas por módulo.
- `nodalix_profile.py` gana un paso de migración «una vez»: lee las claves de
  los esquemas antiguos (`org.gnome.shell.extensions.*`) y escribe las nuevas
  solo si el usuario no las tiene. Marcador `…-shell-ndl.done`. Los esquemas
  antiguos se quedan para poder volver atrás.
- Ajustes propios (`apps/ajustes`) gana una página «Shell»: dock, barra,
  efectos, mosaico.

### Sesión e identidad

- Nombre de sesión «Nodalix». Propuesta a validar en VM:
  `XDG_CURRENT_DESKTOP=Nodalix:GNOME`, para que portales y apps que buscan
  «GNOME» sigan funcionando. Si algo se rompe, se queda como hoy.
- Interruptor de emergencia `NODALIX_SHELL_LEGACY_MODULES=1`
  (`~/.config/environment.d/`) que carga los módulos heredados en vez de los
  propios, igual que `NODALIX_LOGIN_TRANSITION=0` hoy.

### Pruebas

- Tests unitarios de la prepare-script y del adaptador NDL (ya hay patrón en
  `tests/test_nodalix_shell.py`).
- CI de VM existente (clean-install, migrate, upgrade-history, iso) con una
  comprobación nueva: la sesión arranca con los módulos propios, y con el
  interruptor de emergencia vuelve a los heredados.
- Capturas de la shell: se valorará `gnome-shell --devkit` o una VM con
  captura por D-Bus; pendiente de comprobar qué funciona en CI.
- Prueba final en hardware de Daniel (multimonitor, suspensión, bloqueo,
  pantalla compartida) antes de publicar.

## Fases (cada una se fusiona sola y deja el sistema usable)

0. **Adaptador NDL para St** y hoja de la shell. Sin cambiar funciones.
1. **Panel, ajustes rápidos, notificaciones, vista de apps** en NDL
   (restyle de las piezas de GNOME más los módulos `panel` y `appview`).
2. **Dock y efectos** propios; se apagan dash-to-dock, blur-my-shell y
   rounded-window-corners.
3. **Mosaico, menú global y módulos pequeños** movidos; se apagan los
   heredados. Migración de ajustes completa.
4. **Bloqueo, acceso (GDM) y diálogos del sistema** en NDL; página «Shell»
   en Ajustes; documentación y notas de la 0.8.0.

Propuesta de entrega: 0.8.0 lleva las fases 0 a 3 como defecto, con la fase 4
si la validación en hardware es limpia. Lo que no llegue sale en 0.8.x.
La fase 4 no bloquea la release.

## Riesgos

- **Rebase a GNOME 52:** cada ancla nueva de `prepare-nodalix-shell.py` es
  deuda. Se limita añadiendo solo las anclas imprescindibles y moviendo todo
  lo posible a módulos fuera de los ficheros de GNOME.
- **Blur y esquinas redondeadas** son lo que más rendimiento cuesta: medir
  fotogramas en la VM y en el PC de Daniel antes de apagar los heredados.
- **Compatibilidad de portales** si cambia `XDG_CURRENT_DESKTOP`.
- **Tiempo de revisión:** son unas 50k líneas de JS ajenas hoy; el trabajo
  propio parte de recortar a lo usado, no de reescribir todo.
- Mientras esto no se pueda compilar en la nube (la shell se construye en Arch),
  la verificación depende de la CI y del PC de Daniel.

## Qué decide el implementador (marcado como llamada mía)

- Dock: portar y recortar dash-to-dock, no reescribir desde cero (llamada mía:
  menos riesgo para la 0.8.0; se puede reescribir después).
- El adaptador St vive en `nodalia-design/packages/gnome-shell`, como los
  demás adaptadores (llamada mía).
- Nombres de esquema y de módulos: `os.nodalix.shell.*` (llamada mía).
- Orden de las fases (llamada mía; se puede reordenar).

## Pendiente de Daniel

1. Aprobar este diseño y el orden de fases.
2. Qué funciones de hoy podrían caer si cuestan mucho: hay candidatas
   (GLocalSend, fondo animado, now playing). Por defecto se conservan todas.
3. Si la 0.8.0 puede salir con fases 0 a 3 y dejar la 4 para 0.8.x.
