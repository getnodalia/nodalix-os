# NXPM

NXPM (Nodalix Package Manager) vive en este repositorio, en `nxpm/`, porque es una herramienta del propio sistema. Nodalix Store (repositorio `tienda`) es un cliente que depende de su servicio D-Bus `os.nodalix.Nxpm1`.

El paquete de Arch es `nodalix-nxpm`. Instala `/usr/bin/nxpm`, el servicio de D-Bus de sesión, el temporizador de comprobación (sin activar) y la política de Polkit. Las operaciones con privilegios (`upgrade-system`, `install-package`, `undo-change` y `remove-package`) las ejecuta `pkexec` sobre programas de `/usr/lib/nodalix-nxpm/`, propiedad de root, que Polkit autoriza por ruta. `pkexec` nunca ejecuta el intérprete del usuario ni un módulo encontrado por su entorno. Fuera de una instalación del sistema, esas operaciones se rechazan.

## Requisitos

NXPM necesita Python 3.11.4 o superior. El servicio de sesión (`nxpm daemon`) usa los enlaces de Python para D-Bus y GObject (`dbus-python`, `PyGObject`). El backend Flatpak necesita la introspección de libflatpak, y el de pacman necesita `pyalpm` y `pycman`. Las dependencias de Arch están en el PKGBUILD de `nodalix-nxpm`.

## Métodos

La interfaz `os.nodalix.Nxpm1` ofrece:

| Método | Entrada | Salida |
| --- | --- | --- |
| `ApiVersion` | | `u` |
| `ListSources` | | `aa{sv}` |
| `ListInstalled` | `s` fuente, vacía para todas | `aa{sv}` |
| `ListCatalog` | `s` fuente (hoy solo `nodalia`) | `aa{sv}` |
| `Search` | `s` texto | `aa{sv}` |
| `GetDetails` | `s` id | `a{sv}` |
| `ListUpdates` | | `aa{sv}` |
| `Install` | `s` id, `s` fuente | `s` transacción |
| `Remove` | `s` id, `s` fuente | `s` transacción |
| `Update` | `s` id | `s` transacción |
| `UpgradeSystem` | | `s` transacción |
| `GetTransaction` | `s` id | `a{sv}` |
| `Cancel` | `s` id | `b` |
| `GetHistory` | `u` límite | `aa{sv}` |
| `Import` | `s` tipo (`appimage` o `deb`), `s` ruta | `s` transacción |
| `Preview` | `s` operación (`install` o `upgrade`), `s` id (vacío para `upgrade`) | `aa{sv}`, con `size` = bytes a descargar |
| `UpgradeAll` | | `s` transacción |
| `ListChanges` | `u` límite | `aa{sv}`: `id`, `time`, `summary`, `completed` |
| `Undo` | `s` id del cambio, vacío para el último | `s` transacción |
| `ListTransactions` | | `aa{sv}`: la que está en marcha y las que esperan |
| `GetPermissions` | `s` id Flatpak | `aa{sv}` |
| `ResetPermissions` | `s` id Flatpak de usuario | `aa{sv}` |

La señal `TransactionChanged` envía un `a{sv}` con el estado de la operación. `progress` va de 0 a 1, `message` dice el paso, `cancellable` indica si `Cancel` puede pararla ahora y `error_code` es uno de los códigos de la sección Errores.

`Search`, `ListInstalled`, `ListCatalog`, `GetDetails`, `ListUpdates` y `Preview` se responden fuera del bucle principal: una consulta lenta no retrasa las señales de progreso ni `Cancel`.

Los identificadores válidos son:

- `flatpak:user:app/org.ejemplo.App/x86_64/stable`
- `flatpak:system:runtime/org.freedesktop.Platform/x86_64/24.08`
- `pacman:nombre`
- `appimage:Nombre`
- `nodalia:brujula`

Cualquier otro texto se rechaza antes de tocar el sistema.

La versión 2 de la API añadió `ListCatalog` y la fuente `nodalia`. La versión 3 añadió `Preview`, `UpgradeAll`, `ListTransactions`, `ListChanges`, `Undo` y `error_code`; no se quitó nada.

## Estados

Una transacción está en `pending`, `running`, `succeeded`, `failed` o `cancelled`. En `pending` siempre se puede cancelar. En `running` solo mientras `cancellable` es verdadero, es decir, mientras se descarga. Cuando pacman ya está escribiendo paquetes no se interrumpe.

Las operaciones se ejecutan de una en una, también entre el servicio y la línea de órdenes (un candado en `~/.local/state/nxpm/transaction.lock`). Las terminadas se guardan en `~/.local/state/nxpm/history.json`, así que `history` y `status` funcionan aunque el servicio se haya cerrado.

## Fuentes a la vez

`Search`, `list` y `updates` preguntan a todas las fuentes en paralelo. Si una falla (sin red, una biblioteca rota) las demás responden igualmente. Las releases de las aplicaciones de Nodalia se consultan también en paralelo.

## Flatpak

El backend usa `Flatpak.Installation` de la introspección GObject. Busca en las instalaciones de usuario y de sistema, instala y retira referencias del usuario, y detecta actualizaciones con `list_installed_refs_for_update`. Los cambios de la instalación de sistema no se aplican desde el servicio de usuario. Una descarga se puede cancelar.

## Pacman

Las consultas usan `pyalpm` con la configuración que lee `pycman` desde `/etc/pacman.conf`, incluidos los repositorios y `IgnorePkg`. No se descarga la base de datos dentro de una búsqueda.

**Buscar actualizaciones** usa `checkupdates` (de `pacman-contrib`): sincroniza una copia propia de las bases en `~/.cache/nxpm/checkupdates`, como el usuario, sin tocar `/var/lib/pacman`. Así se ven las actualizaciones nuevas aunque nadie haya sincronizado el sistema. Si no se puede (sin red), se compara con lo último que se descargó.

**Instalar y actualizar** ejecutan el propio `pacman` como root, de modo que los ganchos, los scripts de los paquetes, el llavero, los reemplazos y el registro funcionan igual que en una terminal. Dos reglas:

- Un paquete oficial nunca se instala solo: siempre junto a una actualización completa (`pacman -Syu --needed -- paquete`). No hay actualizaciones parciales. Actualizar un solo paquete oficial sigue rechazado.
- Primero se descarga todo (`pacman -Syuw`) contra una base de datos aparte (`/var/cache/nxpm/staging-db`). Esa fase se puede cancelar y no deja nada cambiado. Después se instala, con la suspensión y el apagado retenidos (`systemd-inhibit`), y ya no se interrumpe.

Como el actualizador de Nodalix, deja fuera `linux-nodalix`. Antes de cada cambio se guarda el inventario `nombre versión`. Es un registro, no una instantánea de disco ni una vuelta atrás automática.

Quitar un paquete oficial (`nxpm remove nombre`) usa libalpm: si otro paquete instalado lo necesita, la operación termina en error y no cambia nada. No se usa `cascade` ni `recurse`.

Las órdenes con privilegios pasan por `pkexec` y los ayudantes `upgrade-system`, `install-package` y `remove-package`. Los nombres de paquete se validan (ninguno puede empezar por `-`) y van detrás de `--`. El ayudante informa del progreso línea a línea y sigue trabajando aunque se cierre la ventana que lo pidió.

## Volver atrás

`nxpm changes` lista las últimas transacciones de pacman, las hiciera NXPM, el actualizador de Nodalix o una terminal: se leen de `/var/log/pacman.log`, que solo root puede escribir. `nxpm undo [id]` (por defecto, el último) enseña qué cambiaría y vuelve a las versiones anteriores con los paquetes de la caché de pacman, y quita lo que aquel cambio añadió. No hace nada, y lo dice, si algún paquete ha vuelto a cambiar desde entonces, si algo instalado después necesita lo que aquel cambio añadió o si la versión anterior ya no está en la caché. Cuando hay que quitar y reinstalar, primero se quita lo añadido (puede exigir las versiones nuevas) y después `pacman -U` comprueba las dependencias; si falla, se vuelve a instalar lo quitado. Las dos transacciones quedan unidas en el registro con una línea `[NXPM] joined`, así que deshacer el deshacer recupera todo el estado anterior. El ayudante con privilegios solo acepta el id de un cambio, nunca un fichero ni un nombre. Las versiones no quedan fijadas: la siguiente actualización las vuelve a ofrecer.

Además, antes de instalar, actualizar o deshacer, NXPM pide el punto de recuperación de Nodalix (`nodalix-recovery pre-update`), el mismo del actualizador. Solo existe si la protección está activada (Btrfs); si está activada y no se puede crear, no se cambia nada.

## Aplicaciones

`~/Applications` es la carpeta de programas que el usuario añade, en el mismo sentido en que macOS usa `/Applications`. No sustituye a pacman ni a Flatpak.

```bash
PYTHONPATH=nxpm/src python -m nxpm import appimage ~/Descargas/Programa.AppImage
PYTHONPATH=nxpm/src python -m nxpm import deb ~/Descargas/programa.deb
PYTHONPATH=nxpm/src python -m nxpm permissions flatpak:user:app/org.ejemplo.App/x86_64/stable
PYTHONPATH=nxpm/src python -m nxpm permissions-reset flatpak:user:app/org.ejemplo.App/x86_64/stable
```

Un AppImage Type-2 (ELF con marca `AI\x02`) se copia y se registra en el menú del usuario. NXPM lee la sección ELF `.upd_info` sin ejecutar el archivo. Si el canal es `gh-releases-zsync`, Actualizar descarga el `.AppImage` publicado en GitHub por HTTPS a un fichero temporal (sin acumularlo entero en memoria) y lo sustituye solo si el archivo recibido sigue siendo un AppImage Type-2. Si el canal es `zsync`, NXPM lo muestra y no lo aplica. El catálogo de aplicaciones se escribe de forma atómica bajo un candado de fichero.

Los cambios de pacman se rechazan (código `busy`) mientras exista el candado del actualizador de Nodalix (`/var/lib/nodalix-updater/update.lock`) o el de ALPM (`/var/lib/pacman/db.lck`), para no solaparse con una migración o actualización del sistema.

Un `.deb` se abre como archivo `ar`, se desempaqueta `data.tar` y se ignoran los scripts de `control.tar`. No se llama a `dpkg`. Los bits setuid se quitan. El programa queda en un AppDir con un `AppRun` propio. `appimagetool`, si está en el `PATH`, genera además el AppImage; esta instalación de desarrollo no lo tiene, así que el resultado comprobado es el AppDir.

No todos los paquetes Debian pueden funcionar: sus bibliotecas no se instalan en el sistema. NXPM no promete compatibilidad con cualquier `.deb` o `.rpm`. El formato RPM no tiene extractor.

## Aplicaciones de Nodalia

La fuente `nodalia` ofrece las aplicaciones de la suite Nodalia para instalarlas y actualizarlas desde la Tienda sin ir a la web. Su catálogo es `nxpm/share/nodalia-apps.json` (instalado en `/usr/share/nodalix/nodalia-apps.json`; la variable `NXPM_NODALIA_CATALOG` apunta a otro, para pruebas). Cada entrada tiene `id` (minúsculas, cifras y guiones), `name`, `summary`, `repo` (`propietario/repositorio` de GitHub), `icon` (nombre del tema de iconos) y un `kind`:

- `appimage`: la release más reciente del repositorio publica un `.AppImage` (`asset` es un patrón, p. ej. `Brujula-*-x86_64.AppImage`) y, opcionalmente, un fichero de sumas (`checksums`, p. ej. `SHA256SUMS`, o `{asset}.sha256` si cada AppImage lleva su suma al lado). NXPM lo descarga por HTTPS, comprueba que es un AppImage Type-2 y, si hay sumas, su SHA-256 (si el fichero de sumas se anuncia pero falta, no instala). Lo deja en `~/Applications/<id>.AppImage`, crea la entrada de menú con el icono del catálogo y apunta la versión instalada. Actualizar repite la descarga cuando la release cambia; quitar borra el archivo y la entrada.
- `nodalix-apps`: aplicaciones que Nodalix OS ya instala con `nodalix-apps` bajo `~/.local/opt/nodalix/apps` (Vinilo). NXPM lee la versión instalada de `current/version`, pregunta a GitHub por la última release y, para instalar o actualizar, ejecuta `nodalix-apps update <manager>`. Quitarlas se hace desde la biblioteca de aplicaciones.

`Search` y `ListCatalog` no usan la red: muestran la última versión conocida si ya se consultó. La última release se consulta al pedir `GetDetails` o `ListUpdates` (y por tanto en `nxpm check`) y se recuerda una hora. Sin red, la comprobación de actualizaciones no da error: no ofrece nada. Las aplicaciones de Nodalia no aparecen además como AppImages sueltos.

## Permisos Flatpak

`GetPermissions` lee el grupo `Context` del metadato que publicó la aplicación y, en la instalación de usuario, el override local. El riesgo `high` marca acceso al sistema, al directorio personal, a todos los dispositivos o a los buses de sesión y de sistema. `ResetPermissions` borra el archivo de override de esa aplicación y deja exactamente los permisos declarados. No crea permisos nuevos.

## CLI

`nxpm` importa el motor. No reimplementa las operaciones ni llama a la tienda.

```bash
nxpm search firefox          # la coincidencia exacta primero
nxpm install firefox         # por nombre, desde la mejor fuente; pregunta antes
nxpm install firefox gimp --dry-run   # cuánto se descargaría
nxpm info git --source pacman
nxpm remove gimp
nxpm updates                 # qué hay nuevo
nxpm upgrade                 # actualiza el sistema y las aplicaciones
nxpm upgrade-system          # solo los paquetes oficiales
nxpm changes                 # qué cambió en el sistema
nxpm undo --dry-run          # qué devolvería el último cambio
nxpm undo                    # volver atrás
nxpm history
```

`install`, `remove`, `info` y `update` aceptan un nombre o un id. Con un nombre se elige la fuente como en la Tienda (una aplicación gráfica de Flatpak antes que el paquete oficial); `--source` la fuerza. Sin terminal, las órdenes que preguntan necesitan `-y`. `--json` da la salida para programas. Una operación que falla termina con código 1, una cancelada con 130 y un uso incorrecto con 2.

Desde el repositorio: `PYTHONPATH=nxpm/src python -m nxpm …`.

`nxpm check` escribe `~/.local/state/nxpm/updates.json` y, si hay avisos disponibles, muestra una notificación. No instala nada.

`nxpm install-session` copia el servicio de usuario y un temporizador de systemd que ejecuta `nxpm check` cada seis horas. El temporizador no queda activado hasta que se ejecute `systemctl --user enable --now nxpm-check.timer`.

## Errores

Los fallos usan códigos estables: `invalid-input`, `not-found`, `unsupported`, `authorization-required`, `disabled`, `offline` (no se pudo descargar), `busy` (otro gestor de paquetes en marcha), `cancelled` y `failed`. En D-Bus se traducen a nombres `os.nodalix.Nxpm1.Error.*`.
