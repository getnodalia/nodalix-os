# Registro de auditoría y estabilidad de Nodalix OS

Registro persistente: cada iteración actualiza esta página en el mismo PR. Estados:
**medido** (comprobado con ejecución), **leído** (revisado en código, sin ejecutar),
**no evaluado**.

## Ciclo 1 (2026-12-17)

| Id | Prioridad | Hallazgo | Estado |
|----|-----------|----------|--------|
| U1 | P3 | `updater/nodalix-updater` pasaba `maxsplit` como argumento posicional a `re.split` (3 usos); Python 3.13 lo marca como obsoleto | Corregido (`maxsplit=1`), prueba `DeprecatedCallTests` (falla con el código anterior, medido) |

Los usos de `re.split` en scripts de shell incrustados (`install.sh`, `tools/ci-*.sh`) no pasan
límite, no afectados.

## Ciclo 2 (2026-12-21)

| Id | Prioridad | Hallazgo | Estado |
|----|-----------|----------|--------|
| U2 | P2 | El bloqueo de pacman solo se miraba al llegar a `pacman -U`, tras descargar y migrar | Corregido, con prueba |
| U3 | P2 | `sudo nodalix-updater update` no comprobaba el espacio libre (solo lo hacía el envoltorio de Ajustes y los temporizadores) | Corregido, con prueba |
| U4 | P3 | Un disco lleno durante la descarga se anunciaba como error de red | Corregido, con prueba |
| U5 | P2 | Un segundo actualizador simultáneo sobrescribía `status.json` del que estaba en marcha | Corregido, con prueba |
| M1 | P2 | Una migración cortada tras la copia de un enlace simbólico fallaba siempre al repetirse | Corregido, con prueba |
| M2 | P3 | Repetir una migración borraba del `manifest.json` la lista de copias anteriores | Corregido, con prueba |
| M3 | P3 | La consulta `pacman -Qo` de las migraciones leía el mensaje traducido; en idiomas distintos de inglés y español abortaba | Corregido (`LC_ALL=C`), con prueba |

Leído y sin cambios: la descarga truncada ya era error de red (con prueba); un SHA-256
incorrecto borra el archivo y aborta; la firma es obligatoria cuando la instalación trae la clave.

## Ciclo 3 (2026-12-21): arranque, GDM y recuperación

| Id | Prioridad | Hallazgo | Estado |
|----|-----------|----------|--------|
| R1 | P2 | Si fallaba el punto de recuperación previo, el actualizador lo anunciaba como fallo de `pacman` y ocultaba el motivo | Corregido, con prueba |
| M4 | P3 | La migración a GNOME fallaba siempre al repetirse si ya había guardado un enlace simbólico de `/etc/hypr` y similares | Corregido, con prueba |

Leído sin cambios: la extensión del fondo de GDM solo añade widgets no reactivos; los módulos de
la shell que fallan se aíslan y `disable-user-extensions` omite los del usuario. Los problemas de
teclado o ratón en GDM no se han reproducido (no evaluado en hardware). Un `enable()` asíncrono
que no termine frenaría los módulos siguientes (P3, sin reproducir).

## Ciclo 4 (2026-12-22): interrupciones del actualizador

| Id | Prioridad | Hallazgo | Estado |
|----|-----------|----------|--------|
| U6 | P2 | Los ficheros de estado se sustituían sin `fsync`: un apagado podía dejarlos vacíos | Corregido, con prueba |
| U7 | P3 | Una línea cortada en `history.jsonl` hacía fallar `nodalix-updater history` | Corregido, con prueba |
| U8 | P3 | Una descarga interrumpida abortaba la actualización sin reintentar | Corregido (3 intentos), con prueba |
| U9 | P3 | El aviso de pacman ocupado no mencionaba el bloqueo huérfano tras un apagado | Corregido (no se borra solo) |

| K1 | P1 | `nodalix-hardware-profile apply` fijaba el kernel optimizado como arranque predeterminado sin comprobar que existiera su initramfs; si el hook de mkinitcpio fallaba, el equipo quedaba apuntando a una entrada que no arranca | Corregido, con prueba |

## Ciclo 5 (2026-12-22): rendimiento, gaming y trabajo (0.8.0)

| Id | Prioridad | Hallazgo | Estado |
|----|-----------|----------|--------|
| G1 | P2 | `gamemode` era opcional y no estaba en la ISO: en una instalación limpia el modo juego automático y la reserva de rendimiento no hacían nada | Corregido (dependencia e ISO), con prueba; sin probar con un juego |
| P1 | P3 | `steam-desktop-sync` arrancaba Python cada 30 s aunque no hubiera Steam (medido: 46 ms de CPU y 16 MB por arranque en la nube, 4 núcleos) | Corregido con `ConditionPathExists`, con prueba |

Leído sin cambios: zram con zswap desactivado, `power-profiles-daemon` activo, controladores Vulkan
de AMD, Intel y Nouveau en la ISO, reserva de perfil que respeta el cambio manual del usuario.

Decidido por Daniel (2026-12-22):
- Impresoras de red: `avahi` y `nss-mdns` se instalan y activan una sola vez. El equipo pasa a
  anunciarse y escuchar mDNS en la red local; quien lo desactive lo conserva desactivado.
- Documentos de Office: se instalan Liberation, Carlito y Caladea (excepción a «sin fuentes
  extra»; la fuente de la interfaz no cambia).

Sin probar con una impresora real ni con una instalación limpia.

No evaluado: fotogramas y latencia en juegos, Steam/Proton/Heroic, NVIDIA propietario, VRR/HDR,
arranque y memoria en reposo en hardware real, suspensión.

## Pendiente de auditar

Actualizador: reanudación tras un
corte durante `pacman -U`, rollback y snapshots según el sistema de archivos real (no evaluado);
GDM y entrada de teclado/ratón; recuperación si falla una extensión; kernel y hardware;
rendimiento (no evaluados).

## Próxima revisión

Arranque y sesión gráfica (GDM, teclado y ratón, extensiones que fallan) y recuperación.
