# Acceso de Nodalix

Desde la beta 5, Nodalix Login es el acceso principal en instalaciones estándar. Usa tu nombre de usuario local y tu contraseña. Elige **Nodalix Wayland** para usar el escritorio propio o **Recuperación** para abrir la sesión de compatibilidad. El bloqueo de una sesión abierta sigue a cargo de `nodalix-lock`.

## Recuperar el acceso

- Para arrancar una vez con GDM, añade `nodalix.gdm=1` a la línea del kernel en el menú de arranque. En el siguiente reinicio se volverá a usar Nodalix Login.
- Para dejar GDM activado hasta que decidas volver, abre una consola con Ctrl + Alt + F2, inicia sesión y ejecuta `sudo /usr/bin/python3 -I /usr/lib/nodalix/login/manager.py restore`. Reinicia el equipo. Si la interfaz no responde, también puedes arrancar con `systemd.unit=multi-user.target`.
- Para volver al acceso predeterminado después de esa restauración, ejecuta `sudo rm -f /etc/nodalix/use-gdm` y reinicia. Ninguna de estas operaciones cierra la sesión en curso.

El generador de systemd conserva en disco el enlace a GDM. Para cada arranque añade un enlace temporal a Nodalix Login en `generator.early`. Respeta los gestores personalizados y la sesión en vivo del instalador. Si la unidad falla repetidamente, systemd intenta arrancar GDM. Puedes revisar el registro con `journalctl -b -u nodalix-login.service`. Evita publicar datos privados.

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

### Comprobación en una instalación desechable

El paquete instala el ejecutable de greetd y las reglas PAM de Arch en rutas de proveedor. El acceso utiliza la cuenta de sistema `nodalix-greeter`. El paquete genérico de greetd puede retirarse en las actualizaciones desde versiones anteriores. El servicio de Nodalix tiene su propia configuración y no necesita habilitar `greetd.service`.

Verifica los requisitos con `sudo /usr/bin/python3 -I /usr/lib/nodalix/login/manager.py check`. Prueba la cancelación, el rechazo de una contraseña errónea y una sesión con una cuenta ficticia. Dentro del escritorio, `loginctl show-session auto -p Service` debe indicar `Service=greetd`. Comprueba bloqueo, desbloqueo y salida. Reinicia con el parámetro de recuperación y confirma que puedes entrar por GDM.

Si has activado la recuperación persistente y quieres ensayar el acceso durante un solo arranque, usa `sudo /usr/bin/python3 -I /usr/lib/nodalix/login/manager.py trial` antes de reiniciar. Este ensayo restaura GDM antes de abrir la bienvenida.

## Comprobar el gestor

```sh
/usr/bin/python3 -m unittest discover -s tests -p test_nodalix_login.py -v
cd compositor
cargo test --locked --bin nodalix-login
cargo clippy --locked --bin nodalix-login -- -D warnings
```

Las pruebas usan mensajes ficticios y comprueban la interfaz en memoria. Una de ellas interrumpe un par de sockets Unix y simula un servicio nuevo para comprobar la reconexión y la selección de recuperación. No necesitan una contraseña ni inician sesiones.
