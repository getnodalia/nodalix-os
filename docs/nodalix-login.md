# Acceso de Nodalix

El paquete de sesión incluye un gestor experimental. Nodalix Login selecciona el escritorio y muestra las preguntas de acceso. El equipo conserva GDM hasta que se elija explícitamente el nuevo gestor después de una prueba. El bloqueo de una sesión que ya está abierta sigue a cargo de `nodalix-lock`.

## Vista de prueba

Desde una sesión Wayland de desarrollo con las dependencias de compilación de la Shell y Sway instalado, ejecuta desde la raíz del repositorio

```sh
bash tools/preview-nodalix-login.sh
```

La ventana anidada utiliza Sway solo para proporcionar una superficie de prueba con el protocolo de capas. El compositor del usuario conserva sus permisos actuales. El script no necesita permisos administrativos y no modifica GDM.

- La cuenta ficticia **Demo** ignora la escritura. No introduzcas datos reales.
- Cambia entre **Nodalix Wayland** y **Recuperación** con Tab, las flechas o el ratón.
- Pulsa Intro para simular el acceso y vuelve a pulsarlo para regresar. Esc cierra la vista desde el selector. Cierra la ventana de prueba para salir del compositor anidado.

## Varios monitores y recuperación del servicio

El formulario aparece en la pantalla que tiene el foco del teclado. Las demás solo muestran la marca de Nodalix. Si el foco cambia de pantalla o se desconecta el monitor donde se escribía una respuesta, el gestor descarta esa respuesta.

Si se interrumpe la comunicación con el servicio, se borra la cuenta y se descarta la conversación. **Reconectar** o Intro abre una conexión nueva y comprueba de nuevo los permisos. Se conserva la elección de escritorio. Hay que volver a introducir el usuario y el gestor nunca reenvía la respuesta anterior.

## Acceso en una máquina virtual de prueba

El modo `--greetd` se ejecuta en una sesión aislada de Sway con Xwayland desactivado y sin cargar la configuración de escritorio del usuario. Nodalix Login usa el [protocolo IPC de greetd](https://man.archlinux.org/man/greetd-ipc.7.en) y delega la autenticación y apertura de sesión en el servicio y PAM. Exige una cuenta local dedicada sin privilegios y comprueba la identidad del extremo remoto. No debe ejecutarse dentro de un escritorio personal.

El modo Wayland inicia el compositor con `--session`. Recuperación solicita el lanzador de compatibilidad que ya incluye Nodalix. El nombre de usuario nunca forma parte de esos comandos. La selección queda fija durante la conversación. Una respuesta secreta pasa por la entrada protegida de la Shell. Esc o 60 segundos de inactividad en una pregunta cancelan el intento.

### Ensayo reversible

Usa una máquina virtual desechable ya instalada y actualizada con el paquete de esta rama. Crea una instantánea y verifica que puedes acceder a una consola de texto. Usa una cuenta ficticia. El entorno de bienvenida necesita los paquetes opcionales de Arch `greetd` y `sway` y conserva la configuración PAM de la distribución. No habilites la unidad genérica de greetd ni edites los archivos en `/etc/greetd`.

1. Comprueba los requisitos con `sudo /usr/bin/python3 -I /usr/lib/nodalix/login/manager.py check`. El programa rechaza el entorno live, archivos de sistema inseguros, una cuenta de bienvenida no apta o una migración pendiente.
2. Ejecuta `sudo /usr/bin/python3 -I /usr/lib/nodalix/login/manager.py trial` y reinicia. La unidad de un solo uso repone el enlace de GDM antes de solicitar el acceso de Nodalix. Si quieres cancelar antes de reiniciar, usa `restore`. También se puede elegir la prueba sin cambiar el enlace. En la edición **temporal** del menú de arranque añade `systemd.unit=nodalix-login-trial.target` a la línea del kernel para este único arranque. El destino de prueba deja intacto el enlace de GDM. Al reiniciar sin el parámetro volverá a aparecer GDM.
3. Comprueba el teclado antes de introducir credenciales de prueba. Verifica una contraseña incorrecta, cancelación, caducidad, ambos escritorios, varios monitores y el regreso al selector al cerrar cada sesión. El gestor no se habilita por instalar el paquete.
4. Si el servicio falla, systemd intenta arrancar GDM. Si la interfaz se bloquea, reinicia sin el parámetro. Comprueba el registro con `journalctl -b -u nodalix-login.service` sin incluir datos privados en los informes.

### Selección y recuperación

Solo dentro de una sesión local autenticada por greetd en el arranque de prueba, el administrador puede elegir el gestor para el próximo arranque con `sudo /usr/bin/python3 -I /usr/lib/nodalix/login/manager.py select`. Se sustituye el enlace conocido de GDM de forma atómica. Un gestor diferente o personalizado impide el cambio. El actualizador conserva greetd en el nuevo modo y durante el ensayo, pero sigue retirando el gestor del escritorio antiguo cuando corresponde.

Para volver a GDM ejecuta `sudo /usr/bin/python3 -I /usr/lib/nodalix/login/manager.py restore` y reinicia. Si la interfaz no responde, utiliza una consola de texto o arranca temporalmente con `systemd.unit=multi-user.target`. La restauración funciona aunque falten greetd o Sway. Ninguna de las dos operaciones interrumpe la sesión actual.

La autenticación real, la pérdida del servicio, las migraciones y la recuperación deben validarse en la máquina virtual antes de proponer este gestor como predeterminado.

## Comprobar el gestor

```sh
/usr/bin/python3 -m unittest discover -s tests -p test_nodalix_login.py -v
cd compositor
cargo test --locked --bin nodalix-login
cargo clippy --locked --bin nodalix-login -- -D warnings
```

Las pruebas usan mensajes ficticios y comprueban la interfaz en memoria. Una de ellas interrumpe un par de sockets Unix y simula un servicio nuevo para comprobar la reconexión y la selección de recuperación. No necesitan una contraseña ni inician sesiones.
