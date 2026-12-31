# ISO de Nodalix OS

Nodalix publica una ISO x86_64 para cada release estable.

La ISO se genera con Archiso usando exactamente los mismos paquetes que publica
el actualizador de Nodalix. El tag, `VERSION`, el manifiesto, los paquetes y la
ISO deben pertenecer a la misma versión.

## Instalación gráfica en desarrollo para 0.8.0

El arranque normal de la ISO abre el instalador NodUI a pantalla completa en el
compositor Wayland de Nodalix. No hay controles de ventana. Durante la instalación
no se puede cerrar, minimizar ni apartar el asistente con atajos de escritorio.
Puedes volver atrás y apagar el equipo desde el primer paso, con confirmación,
antes de iniciar la escritura. Al terminar podrás reiniciar.

En las nuevas imágenes de pruebas, elige «Probar Nodalix sin instalar» en
el menú UEFI o BIOS. En la ISO publicada de 0.8.0-beta.1, añade
`nodalix.mode=desktop` a la línea del kernel en el menú de arranque.
La [beta 2](release-notes/v0.8.0-beta.2.md) se distribuye por el actualizador. Desde esa sesión puedes abrir «Instalar
Nodalix» cuando quieras empezar. La vista previa fuera de la ISO se puede cerrar
y no permite escribir en el disco.

1. Elige idioma, teclado y zona horaria. El nombre del equipo por omisión es
   `nodalix`. Abre «Wi-Fi» o «Red por cable» para conectarte a Internet y pulsa
   «Atrás» para volver a la configuración sin salir del asistente.
2. Elige un disco interno completo. El asistente excluye el medio de arranque,
   los dispositivos extraíbles o USB y las unidades montadas o de solo lectura.
   El plan reserva 2 GiB para el arranque y al menos 32 GiB para el sistema.
   Elige Ext4 o Btrfs y, si quieres, reserva 8 GiB o más para una partición
   `/home` independiente. En BIOS, usa un disco de menos de 2 TiB.
3. Crea una cuenta administradora. El cifrado opcional LUKS protege la raíz y
   los datos personales. Guarda su clave de arranque en un lugar seguro.
4. Comprueba el dispositivo, el reparto de espacio y la cuenta. **La operación
   borra el disco entero, incluidas las particiones anteriores.** Haz una copia
   de tus archivos. Para continuar, escribe el texto que muestra el asistente
   y pulsa «Borrar e instalar». El flujo gráfico de esta versión no admite
   conservar particiones existentes ni redimensionarlas.
5. NodUI muestra la fase en curso mientras Archinstall ejecuta el plan. El
   reinicio solo se ofrece al terminar. La cuenta creada utiliza la sesión
   `nodalix-native` y el gestor de acceso conserva la sesión de recuperación.

El instalador coteja la identidad del disco al listar las unidades y al elegir una.
Si el disco cambia, borra la elección y vuelve a leer la lista.
El ayudante de la ISO comprueba el identificador de conexión del dispositivo,
su capacidad y todas sus particiones antes de escribir. Valida también el plan
interpretado por Archinstall y los SHA-256 de los paquetes y de la sesión.
Antes de ofrecer el reinicio, comprueba los 21 archivos del escritorio en el
disco de destino contra el manifiesto de la ISO, los permisos de los 12
ejecutables, la sesión Wayland de la cuenta y los ajustes compilados del dock.
Si falla alguna comprobación, el asistente avisa de que la instalación está
incompleta y no ofrece reiniciar desde el disco.

Las claves se envían por una tubería y la configuración se entrega en memoria.
Para recuperaciones se conserva la acción manual de Terminal y se puede
arrancar la sesión compatible añadiendo al núcleo
`systemd.mask=nodalix-live.service systemd.wants=gdm.service`.

La verificación de la ISO arranca dos máquinas virtuales independientes. La primera
comprueba la sesión nativa, el socket Wayland y dos configuraciones de Archinstall
en un disco virtual vacío, sin escribir en él. La segunda conserva la comprobación
del escritorio compatible. Antes de publicar, hay que comprobar además la
instalación completa y el arranque desde el destino en BIOS y UEFI.

La versión del instalador no está escrita manualmente en el código. Se obtiene
del archivo `VERSION` incluido durante la construcción de la imagen.

## Descargar la ISO completa

Si la imagen supera el límite por archivo de GitHub, la release la ofrece en
partes, conservando todos los paquetes y el firmware. La herramienta incluida
las descarga, reconstruye la ISO y verifica tanto cada parte como la imagen completa:

```sh
curl -fL https://github.com/getnodalia/nodalix-os/releases/download/0.3.0/nodalix-download-iso.py -o nodalix-download-iso.py
python3 nodalix-download-iso.py --version 0.3.0
```

Requiere Python 3 y espacio para la ISO. El resultado es
`nodalix-0.3.0-x86_64.iso`, listo para grabar en un USB con tu herramienta habitual.
También puedes descargar las partes desde el navegador y unirlas en su orden
numérico (`part01`, `part02`), comprobando después el archivo `.iso.sha256`.
El manifiesto publica el nombre de la imagen, su tamaño, su SHA-256 y los de cada parte.

## Publicación automática

Al publicar un tag estable, el workflow de release ejecuta:

1. Tests.
2. Construcción de paquetes Nodalix.
3. Generación de `nodalix-manifest.json`.
4. Construcción de la ISO mediante Archiso.
5. Verificación SHA-256 de la ISO.
6. División de las imágenes grandes e incorporación de la ISO y sus partes al manifiesto público.
7. Regeneración de `SHA256SUMS`.
8. Publicación de todos los assets en la misma GitHub Release.

Las prereleases pueden publicar paquetes para el canal beta, pero no generan
una ISO instalable estable.

## Assets de una release estable

Una release estable contiene los paquetes `.pkg.tar.zst`, además de:

```text
nodalix-manifest.json
SHA256SUMS
nodalix-X.Y.Z-x86_64.iso (o sus partes .part01, .part02)
nodalix-download-iso.py
nodalix-X.Y.Z-x86_64.iso.sha256
