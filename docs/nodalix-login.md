# Acceso de Nodalix

Prototipo de laboratorio. El gestor selecciona la sesión y conduce la conversación de acceso antes de arrancar el escritorio. El bloqueo de una sesión que ya está abierta sigue a cargo de `nodalix-lock`.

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

## Integración que queda por verificar

El modo separado `--greetd` se reserva para un asiento de laboratorio con un compositor de bienvenida aislado. El prototipo usa el [protocolo IPC de greetd](https://man.archlinux.org/man/greetd-ipc.7.en) y delega la autenticación y apertura de sesión en el servicio y PAM. Exige una cuenta local dedicada sin privilegios y comprueba la identidad del extremo remoto. No debe ejecutarse dentro de un escritorio personal.

El modo Wayland inicia el compositor con `--session`. Recuperación solicita el lanzador de compatibilidad que ya incluye Nodalix. El nombre de usuario nunca forma parte de esos comandos. La selección queda fija durante la conversación. Una respuesta secreta pasa por la entrada protegida de la Shell. Esc o 60 segundos de inactividad en una pregunta cancelan el intento.

Esta rama no instala ni activa el gestor. Antes de plantear un cambio de gestor en el sistema instalado hay que probar en una máquina virtual desechable las dos sesiones, PAM, cancelación, pérdida del servicio, cierre de sesión con retorno a la bienvenida, varios monitores y la vuelta a GDM. También falta comprobar la convivencia con las migraciones de versiones antiguas que retiraban greetd.

## Comprobar el prototipo

```sh
cd compositor
cargo test --locked --bin nodalix-login
cargo clippy --locked --bin nodalix-login -- -D warnings
```

Las pruebas usan mensajes ficticios y comprueban la interfaz en memoria. Una de ellas interrumpe un par de sockets Unix y simula un servicio nuevo para comprobar la reconexión y la selección de recuperación. No necesitan una contraseña ni inician sesiones.
