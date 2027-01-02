# Nodalix Shell

## Sesión Wayland de 0.8.0 en pruebas

La nueva sesión está en [compositor](../compositor/README.md). El compositor
de Nodalix controla las ventanas con Rust y Smithay. Sus procesos de interfaz
usan NodUI y los componentes de Nodalia Design. La sesión puede arrancar sin
GNOME Shell ni Mutter. Aún se usan servicios de Linux como PAM, polkit,
dconf, D-Bus y los portales.

Desde la versión 0.8.0-beta.2, el actualizador instala el paquete obligatorio
`nodalix-session`. Para probarlo desde 0.7.0 sigue la
[guía de actualización](release-notes/v0.8.0-beta.5.md). Desde la beta 5,
[Nodalix Login](nodalix-login.md) abre el escritorio Wayland por defecto.
La sesión de compatibilidad sigue disponible en **Recuperación**. Si falla el
acceso, añade `nodalix.gdm=1` al arranque para usar GDM una vez.

Para probarla desde un escritorio Linux, ejecutar `bash tools/preview-nodalix.sh`.
La prueba abre una ventana y se cierra con Alt+Mayús+E. En la ventana,
Alt+Espacio abre las aplicaciones, Alt+W la vista general y Alt+T el mosaico.
El modo anidado mantiene el bloqueo, el agente de permisos y la gestión de
energía en la sesión anfitriona.

El código de partida de `claude/motor-ventanas` se conserva en `d51a4db`.
Las aplicaciones, la Tienda, los temas y las fuentes siguen sus proyectos y
paquetes existentes. El dock y el lanzador usan la misma revisión de NodUI
y Nodalia Design que las aplicaciones del sistema.

Antes de cambiar la sesión predeterminada quedan por validar en equipos reales
el bloqueo y desbloqueo, la autorización, suspensión y reanudación, varias
pantallas y el rendimiento en reposo y durante las transiciones. El menú
global muestra las acciones que la aplicación enfocada publica por D-Bus.
La imagen de pruebas usa la sesión nativa y
comprueba por separado la sesión de compatibilidad que se describe debajo.

## Sesión de compatibilidad con GNOME Shell


## Visión

Nodalix Shell es una distribución **mantenida de GNOME Shell**, basada en
GNOME Shell y Mutter, no un compositor nuevo ni una colección de extensiones
independientes. Las funciones propias de Nodalix se integran en los módulos
JavaScript que compila GNOME Shell como GResources. La versión de Nodalix OS
fija la versión de la shell y el ABI de Mutter.

**Objetivo:** controlar diseño, comportamiento, regresiones y ritmo de
actualización en cada lanzamiento de Nodalix, sin depender de que extensiones
de terceros se adapten a una actualización imprevista de GNOME.

## Integración de Nodalix OS 0.5.0 (GNOME Shell 51.1)

- GNOME Shell 51.1 fijada al commit upstream
  `33da06854e229c256afd5872fedd83c28cbfa176` y Mutter 51.
- `tools/prepare-nodalix-shell.py` integra el arranque y el registro de módulos
  en los recursos compilados de GNOME.
- El paquete incluye el dock, las barras en todos los monitores, Blur My
  Shell, Tiling Assistant, el mosaico automático, el menú global, las esquinas
  redondeadas, la búsqueda web y los dos módulos de cursor. Utiliza las implementaciones
  mantenidas en Nodalix con sus esquemas y licencias.
- El arranque nativo se ejecuta tras crear la interfaz. En GDM solo activa
  los módulos compatibles con la sesión de acceso, incluido su fondo.
- **Enlace móvil** es un módulo interno de Nodalix Shell con un acceso en
  Quick Settings y observación del servicio D-Bus existente; no replica el
  servicio Bluetooth ni el backend de Phone Link.
- La Shell carga sus módulos desde el paquete. Conserva sus UUID y esquemas
  para leer los ajustes existentes y evita cargar una segunda copia como
  extensión. El gestor estándar sigue atendiendo las extensiones opcionales.
- `nodalix-gnome-shell` proporciona `gnome-shell=1:51.1` y entra en conflicto
  con el paquete stock y la vista previa anterior. El manifiesto firmado,
  el instalador y la sesión live lo seleccionan como componente obligatorio
  de 0.5.0. La transacción instala también las versiones compatibles de
  los paquetes de escritorio, Ajustes y fondos animados. Requiere reiniciar.
- El constructor antiguo `build-nodalix-shell-preview.sh` sigue disponible
  para pruebas explícitas; ese paquete no forma parte del manifiesto.

### Transición del acceso a la sesión (0.6.0)

Medido en hardware real (GDM en modo depuración): en cuanto se acepta la
contraseña, GDM salta al VT de la sesión nueva y la pantalla queda en negro
hasta que la Shell pinta su primer fotograma (unos 2 s). El greeter sigue vivo
como proceso unos segundos más, pero ya no se ve. GNOME Shell avisa a GDM dos
veces: `RegisterSession` al construir la interfaz y `RegisterDisplay` al
terminar el arranque; ninguno cambia la pantalla. Nodalix Shell actúa en
`gnome/nodalix-shell/transition.js`:

1. **El primer fotograma es el fondo del acceso**, con el mismo desenfoque y
   brillo que el greeter (`/var/lib/nodalix/login/background.jpg`, o el fondo
   de respaldo), en lugar del gris oscuro del sistema. El registro en GDM se
   retiene hasta 100 ms por si la sesión aún no puede pintar; si algo se
   atasca, se envía igualmente a los 3 s y la cubierta se retira a los 15 s:
   un inicio de sesión nunca se queda esperando.
2. **Los módulos del escritorio esperan a ese primer fotograma** (tope de
   1,5 s). Se cargan en el bucle principal de la Shell y, si fueran antes,
   retrasarían la imagen; así se cargan debajo de la cubierta, que ya se ve.
3. **La cubierta tapa el arranque.** La animación de arranque de GNOME y la
   carga de los módulos corren debajo. El desblur no empieza hasta que se
   cumplen a la vez tres condiciones, cada una con un tope: el escritorio está
   completo (módulos habilitados, 3 s), la cubierta se ha pintado y logind
   marca la sesión como activa (5 s; en la práctica ya lo está, y se mide con
   `session already active` en el diario). Entonces la cubierta se muestra
   400 ms y el desenfoque y el oscurecimiento se animan hasta cero durante
   650 ms. Si una condición no se cumple antes de su tope, el desblur empieza
   igualmente al vencer ese tope.
4. Hanabi (fondo de vídeo) espera a que termine el arranque de la Shell: se
   carga mientras la cubierta lo oculta, y no compite con la animación de
   arranque.

Lo que la sesión no puede tapar es el negro anterior a su primer fotograma
(el arranque de `gnome-session` y de la Shell, ~1 s cada tramo en el PC de
pruebas). Para acortarlo, el diario también anota cuándo carga cada módulo.

`NODALIX_LOGIN_TRANSITION=0` en el entorno de la sesión (por ejemplo en
`~/.config/environment.d/`) lo desactiva y restaura el comportamiento de
GNOME. Con las animaciones desactivadas en Ajustes el desblur es instantáneo.

Cada paso queda en el diario con la marca de tiempo relativa al fin de la
construcción de la interfaz, para medir en hardware real:

```bash
sudo journalctl -b -o short-precise --no-pager | grep -E 'Nodalix login transition|Registering session with GDM|GNOME Shell started'
```

`tools/prepare-nodalix-shell.py` añade cuatro puntos de enganche en
`ui/layout.js` y uno en `ui/main.js` y falla si el código de GNOME difiere.

### Aspecto NDL de la shell (0.8.0, fase 0)

La hoja de estilos de la shell toma sus colores y radios de NDL. Los parciales
Sass los genera `@nodalia/gnome-shell` (repo `nodalia-design`) desde los
tokens y se copian, con su procedencia y sumas, a `gnome/nodalix-shell/theme/`.
`tools/prepare-nodalix-shell.py` los instala en `data/theme/gnome-shell-sass/`,
cambia las tres hojas de entrada (claro, oscuro, alto contraste) para
importarlos en lugar de `_colors.scss` y hace que `_common.scss` lea los radios
de NDL (control 10 px, ventana emergente 16 px, diálogo 20 px). Si el código de
GNOME no coincide con las anclas, la preparación falla y no cambia nada.

La capa 0 cubre color y radios. La sesión usa Nodalia Arco y Arco Mono por
defecto y conserva las preferencias tipográficas del usuario. El tema Nodalix
aporta los iconos del sistema y del cursor. Los iconos sin equivalente propio
siguen resolviéndose mediante los temas heredados.
El acento sigue siendo el del escritorio (`-st-accent-color`). Comprobado:
`prepare` sobre el código de GNOME Shell 51.1 fijado y compilación con libsass
de las tres variantes. **No se ha visto en una sesión real**: hay que probar
la sesión (barra, menús, vista de actividades, ajustes rápidos, bloqueo) en
claro y oscuro en una VM y en el PC antes de publicar.

### Widgets NDL de la shell (0.8.0, fase 1)

`theme/nodalix-widgets.scss` se importa justo después de los widgets de GNOME
y cambia la forma de la barra superior, los menús, los ajustes rápidos, el
calendario, las notificaciones y la vista de apps: radios, borde, sombra y peso
de letra de NDL. Los módulos propios del reloj y de la rejilla se compilan
aparte de los estilos. El resto de la barra y el buscador siguen en la base
de GNOME Shell y sus módulos.

blur-my-shell dibuja el desenfoque de las ventanas emergentes con sus propios
radios, así que `90-nodalix-popup-radii.gschema.override` los iguala a los de la
hoja (menú, ajustes rápidos y calendario 20, submenú y notificación 16). El
paquete lo instala junto al esquema del módulo; un valor que el usuario haya
cambiado en dconf se respeta.

Comprobado: pruebas de `test_nodalix_shell.py`, compilación de las tres
variantes sobre GNOME Shell 51.1 y capturas en oscuro con GNOME Shell 50.1 sin
pantalla, sin blur-my-shell, dock ni menú global. **Falta verlo en una sesión
real**, y revisar a la vista el modo claro y el de alto contraste.

### Funciones compiladas en la shell (0.8.0, fase 3)

Cuatro funciones propias ya no se cargan como extensiones: agitar para encontrar
el puntero, el fin del cursor de apertura, la búsqueda web y el mosaico
automático. Sus fuentes siguen
en `gnome/extensions/<id>/` (el paquete de GNOME estándar las sigue instalando
como extensiones) y `tools/prepare-nodalix-shell.py` las compila en
`nodalix/features/` dentro de la shell. La lista está en `modules.json`
(`features`).

Cada una tiene un interruptor en el esquema `os.nodalix.shell`:

```bash
gsettings set os.nodalix.shell shake-pointer false
gsettings set os.nodalix.shell web-search true
gsettings set os.nodalix.shell auto-tiling false
```

El interruptor del mosaico decide si aparece en los ajustes rápidos. Sus ajustes
(activado, hueco, máximo de ventanas y atajos) siguen en
`com.nodalix.shell.extensions.autotiling`, que el paquete de la shell instala
para todo el sistema. La vista previa al arrastrar usa el color de acento y el
radio de ventana de NDL, y se desliza entre destinos salvo con las animaciones
desactivadas.

La primera vez, una función que el usuario tuviera desactivada como extensión
(`disabled-extensions`) queda apagada. Las listas de extensiones no se tocan,
así que volver a la versión anterior conserva lo elegido entonces.

Interruptor de emergencia: `NODALIX_SHELL_LEGACY_MODULES=1` en
`~/.config/environment.d/` vuelve a cargar las copias instaladas como antes. Lo
mismo ocurre si falta el esquema.

### Acceso, bloqueo y bajo consumo (desarrollo de 0.8.0)

El fondo de GDM se compila en la shell desde `gnome/settings/login-background`.
El perfil de GDM sigue decidiendo si se activa. La copia instalada sigue
disponible con `NODALIX_SHELL_LEGACY_MODULES=1` en el entorno de GDM.
El acceso y el desbloqueo conservan los controles de GNOME. Las reglas NDL
cubren las entradas, los avisos, las notificaciones de bloqueo y los diálogos
de Polkit y del llavero. La shell oculta Enlace móvil al bloquear, deja de
observar el servicio y lo vuelve a observar al desbloquear.

En **Ajustes → Escritorio y dock → Efectos del escritorio**, el modo de bajo
consumo pausa Hanabi, Blur My Shell y Rounded Window Corners sin alterar la
lista de extensiones. Viene desactivado. Para comparar la misma sesión con
y sin estos efectos, cambiar la clave `low-power` de `os.nodalix.shell.effects`.
El desenfoque propio del bloqueo sigue activo. Antes de publicar, comparar
CPU y memoria de la shell y del reproductor, así como el uso de GPU, con el
mismo fondo y los mismos monitores tras estabilizar la sesión en cada modo.
Comprobar que al volver al modo normal solo se recuperan los efectos elegidos.

Tomar al menos tres muestras por modo con `nodalix-diagnostics --sample 30 --json`.
En `performance`, verificar que `shell_low_power_start` y `shell_low_power_end`
coinciden con el modo elegido y comparar las medianas de `cpu_percent_one_core`
y `pss_bytes` del grupo `gnome-shell`. Un valor nulo indica que falta la
medición. El grupo `gjs` puede contener otros programas y el porcentaje de GPU
es una lectura instantánea del dispositivo entero.

**Ajustes → Actualizaciones** consulta al servicio de sesión las programaciones
de Nodalix, sistema, Flatpak y firmware. Solo se ofrecen las que devuelve el
servicio. Probar una autorización cancelada, una reparación parcial de Flatpak
y un usuario distinto del que dio permiso. Comprobar que al cerrar Ajustes y
abrirlo de nuevo se conserva el estado real de los temporizadores.

### Aplicaciones y favoritos (0.8.0)

`nodalix/appview.js` organiza la rejilla y las carpetas de Súper+Espacio.
Indexa las posiciones una vez por actualización y evita mover un icono que
ya está en su sitio. Conserva los actores, los filtros de visibilidad y el
control parental de la shell. Durante el arrastre con marcador provisional
se usa la rutina anterior.

El lanzador resuelve los identificadores antiguos al leer favoritos, páginas,
carpetas y exclusiones. Si una aplicación anterior sigue instalada, conserva
su acceso. Las entradas ocultas que instala Nodalix para compatibilidad con
Nautilus, Ajustes y Monitor se resuelven al identificador de su aplicación.
Si hay dos posiciones gana la asignada explícitamente a la aplicación nueva.
El módulo no escribe preferencias. Al editar el usuario una carpeta o mover un
favorito, la shell guarda la nueva selección con su procedimiento habitual.

En la VM, conservar una carpeta con exclusiones y un favorito de Nautilus desde
la versión anterior. Probar también un lanzador local, la coexistencia de dos
visores y aplicaciones restringidas. Mover un icono entre páginas, extraerlo de
una carpeta y fijarlo al dock. Comprobar la persistencia tras cerrar sesión.
Con `NODALIX_SHELL_LEGACY_MODULES=1` deben usarse los identificadores originales
y el algoritmo de GNOME.

### Panel del reloj y Tiempo (0.8.0)

El menú del reloj llama al modo sin ventana de Tiempo en el monitor que se abre.
La interfaz se compila como `nodalix/panel.js`. Las barras comparten una petición
mientras estén abiertas. El último cierre, el bloqueo y desactivar la tarjeta
cancelan la consulta. Sin una configuración guardada no se inicia el proceso.
En **Ajustes → Escritorio y dock → Barra superior** se puede desactivar Tiempo.
El esquema es `os.nodalix.shell.panel` y su clave es `weather`.

Para una ciudad elegida se usan el proveedor, la caché, la zona horaria y las
unidades de Tiempo. Para «Mi ubicación» solo se lee la previsión guardada. La
tarjeta nunca solicita acceso a la ubicación. Si falta el ejecutable compatible,
el esquema o se activa el modo de recuperación, se usa la sección anterior.
La instalación nueva ya no incluye GNOME Weather. Las actualizaciones conservan
el programa y sus datos para quien lo tenía instalado.

En la VM, abrir el reloj sin lugares guardados y pulsar la tarjeta para elegir
una ciudad. Comparar las cinco horas siguientes en ambos monitores, cambiar
unidades, desconectar la red, desactivar la tarjeta y bloquear con la consulta
en curso. Comprobar también la vuelta al modo heredado. El nombre de sesión
es Nodalix. Se mantiene la identidad GNOME para portales y servicios de sesión.

### Acciones del escritorio nativo

- Abre la edición del escritorio y elige una aplicación instalada. La cabecera inicia la aplicación. En las tarjetas de documentos, pulsa una fila para abrirla con esa aplicación o la carpeta para localizar el archivo en Archivador. El contador de página permite recorrer los demás documentos sin ampliar la tarjeta.
- Los editores compatibles muestran **Git** cuando hay repositorios locales. Cada fila indica el proyecto y su rama. Púlsala para abrir la carpeta con ese editor. Con **Archivos** vuelves a los documentos recientes. La Shell lee la referencia local sin ejecutar Git y comprueba la carpeta otra vez al abrirla.
- **Nuevo** crea un archivo privado sin sobrescribir otro. El formato depende de la aplicación. Por ejemplo, OpenSCAD recibe un sólido paramétrico editable, TeXstudio un documento LaTeX y los editores de notas un archivo Markdown. Las aplicaciones de solo lectura y los formatos sin plantilla ofrecen **Abrir**.
- En **Semana**, pulsa un número para abrir ese día en Calendario. El botón derecho sobre el número abre un borrador de cita para esa fecha. Solo se crea la cita al guardarla en Calendario. En la vista semanal, pulsa la fila de iniciales para abrir la aplicación sin elegir día. Amplía la tarjeta hasta ver el mes con las flechas de navegación y **Hoy**.
- Añade **Cronómetro** en **Personalizar → Widgets**. Puedes pausar y reanudar, marcar vueltas en marcha o reiniciar en pausa. Amplía la tarjeta para ver hasta seis vueltas, con el tiempo parcial a la izquierda y el acumulado a la derecha. Si pliegas el escritorio, la cuenta de Concentración tiene prioridad. El cronómetro continúa al cambiar de perfil y se borra al salir de la sesión.
- Desplaza la rueda sobre los indicadores de escritorio para ir al anterior o al siguiente, sin saltar del último al primero. Sobre el altavoz, la rueda usa los mismos pasos de volumen que las teclas multimedia. Subir el volumen también reactiva el sonido.
- En la barra, pulsa la campana para ver el historial o usa el botón derecho para alternar «No molestar». El botón central sobre el altavoz silencia o restaura la salida. En el reproductor, el botón central pausa o reanuda si la aplicación lo permite. El clic principal despliega los controles y el secundario cambia de fuente.
- El dock distingue la papelera vacía y llena en claro y oscuro. Pulsar abre la papelera. Para vaciarla se conserva la confirmación. El ajuste de transparencia reducida sigue teniendo prioridad.
- Los retratos de reserva de la Tienda proceden de [Nodalia Design](https://github.com/getnodalia/nodalia-design/tree/54e1205843c1333b0d753c96141c5390c6e3bbb3/packages/app-icon/crate/icons), variante oficial `face`. El icono elegido en la aplicación instalada sigue siendo el de su entrada de escritorio.

### Construcción y comprobación

Ejecutar exclusivamente en una VM/chroot Arch de pruebas, con los paquetes
necesarios y GNOME 51/Mutter 51 compatibles:

```bash
python3 -m unittest discover -s tests -p 'test_nodalix_shell.py' -v
bash tools/build-nodalix-shell.sh --prepare-only
bash tools/build-nodalix-shell.sh
```

El constructor deja la candidata `nodalix-gnome-shell` en `dist/packages`.
La actualización de desarrollo se prueba junto con los paquetes de GNOME,
Ajustes y fondos animados de la misma compilación. El canal estable publicado
permanece en 0.4.1 hasta publicar un nuevo manifiesto firmado. Antes de probar una
sesión, guardar snapshot. En la VM, hacer una instalación explícita del
paquete de prueba, iniciar sesión desde GDM, comprobar Quick Settings,
Wayland, bloqueo/desbloqueo, suspender/reanudar, varios monitores y registros.
Probar también una VM sin el servicio Phone Link y otra con el UUID antiguo
habilitado en dconf para detectar duplicados.

El paquete verifica sus recursos compilados y genera los esquemas de los módulos. Los tests de Meson de GNOME Shell requieren
la biblioteca privada `libmutter-test-51`, que el paquete habitual de
Mutter en Arch no incluye.

**Reversión en la VM:** desde TTY o sesión de recuperación, reinstalar el
paquete Arch `gnome-shell` compatible (con actualización coherente del
sistema), cerrar sesión y entrar de nuevo. Nunca sustituir binarios de la
sesión activa ni reiniciar GNOME Shell en caliente sobre Wayland.

### Política de actualización

Nodalix OS mantiene un manifiesto de componentes versionados. La candidata
incorpora la shell al manifiesto; su publicación requiere pruebas reales de
compilación, clean install, migración, rollback y VM contra la misma versión
de GNOME/Mutter.

No ejecutar actualizaciones mayores de GNOME automáticamente en el fork:
cada salto de ABI pasa por portado de módulos, comparativa de parches,
pruebas deterministas, paquete reproducible y lanzamiento de Nodalix.

### Módulos y compatibilidad

La compilación de desarrollo integra también Hanabi, la tarjeta multimedia
Now Playing Card, el cliente LocalSend que ya distribuye Nodalix y el fondo
de acceso de GDM. Hanabi, LocalSend y GDM comparten una copia del código con
sus paquetes de escritorio. Los enlaces para GNOME estándar sirven para
volver atrás conservando los mismos ajustes.

Tiling Assistant conserva la versión 56 de la sesión de referencia, con la
restauración tolerante a archivos dañados que mantiene Nodalix. El cierre
nativo cancela los refrescos pendientes de Hanabi antes de destruir los
actores del escritorio. Desactivar fondos animados durante la sesión sigue
restaurando los fondos estáticos.

Now Playing Card se obtiene del ZIP oficial de la versión 1.0.14, con SHA-256
fijado. Tras descomprimir el ZIP, `tools/patch-nowplaying-multimonitor.py`
extiende la extensión sin alterar licencia ni atribución: una sola fuente
MPRIS compartida alimenta actores independientes en el panel principal y en
cada barra secundaria de multi-monitors-bar, y el ocultador de controles
multimedia nativos actúa en todos los menús de fecha. El centro del panel
secundario admite varios indicadores a la vez (`_centerRow`). Nodalix Shell
ignora las copias instaladas de los módulos incorporados en la lista de
extensiones. Las copias personales y sus datos se conservan para que sigan
disponibles al volver a GNOME estándar.

## Perfil de escritorio incluido

La shell lleva empaquetada la configuración de referencia del escritorio de
Nodalix para no depender de ajustes manuales en cada instalación:

- `gnome/session/90-nodalix.gschema.override` fija los valores del sistema:
  tema oscuro, acento amarillo, esquinas activas desactivadas, aceleración
  plana del ratón, `Súper+Q`/`Alt+F4` para cerrar, `Súper+F` para pantalla
  completa, `Súper+Espacio` para abrir las aplicaciones (el cambio de teclado
  conserva la tecla de teclado dedicada) y espacios de trabajo en todos los
  monitores.
- `gnome/nodalix-shell/profile.json` contiene los valores de los módulos
  incorporados que difieren de sus esquemas (huecos de Tiling Assistant, menú
  global, paneles secundarios, Now Playing Card, desenfoque de panel, dock y
  ventanas emergentes, alias de LocalSend). El paquete lo valida contra los
  esquemas compilados y rechaza cualquier clave o valor desconocido.
- `gnome/migration/nodalix_profile.py` lo aplica una vez al iniciar sesión
  (`gnome-0.5.0-nodalix-shell-profile.done`). Solo escribe las claves que el
  usuario nunca ha definido, activa Now Playing Card si no se había
  desactivado y reintenta en el siguiente inicio si falta algún módulo.

El perfil excluye identificadores de monitores, huellas de LocalSend, rutas
personales, aplicaciones favoritas y fondos animados, que pertenecen a cada
usuario o a sus propios paquetes. La tipografía es Nodalia Arco
(`nodalix-fonts`), fijada en `90-nodalix.gschema.override`, y Arco Mono para
el código. Quien haya elegido otra conserva la suya.

## Definición de listo para uso diario

1. Compilación en Arch con GNOME 51.1 y tests de Meson aprobados.
2. Inicio de sesión GDM, bloqueo y retorno de suspensión probados en VM.
3. Actualizador, pacman, instalación limpia y rollback probados con snapshots.
4. Ausencia de extensiones Nodalix duplicadas y preservación de preferencias.
5. Sin regresiones en Wayland, accesibilidad, input, XWayland ni captura de pantalla.
6. Cada función nativa integrada queda sujeta a pruebas de Nodalix OS y
   se entrega únicamente en el lanzamiento de Nodalix correspondiente.

**Validación local.** GNOME Shell 51.1 compiló y arrancó en una sesión Wayland
aislada con dos monitores virtuales, trece módulos de usuario activos y una sola
entrada de Enlace móvil. Se comprobó también el fondo de GDM en dos monitores,
las barras y menús en tres monitores y el cambio de paquetes desde 0.4.1 con
retorno a GNOME estándar. Las pruebas de instalación y migración en QEMU
exigen ahora el paquete nativo y la ausencia de duplicados. El invitado de
pruebas realiza bloqueo/desbloqueo y suspensión por logind, y QMP verifica la
suspensión ACPI y el despertar. El ayudante de pruebas existe únicamente en
la VM desechable; nunca se distribuye en los paquetes ni en la ISO.
Los resultados de esas comprobaciones se registran en la CI de la candidata.
