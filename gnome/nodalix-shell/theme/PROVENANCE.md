# Parciales NDL de la hoja de GNOME Shell

Copia fijada de `packages/gnome-shell/dist/` de
https://github.com/getnodalia/nodalia-design (MIT), paquete
`@nodalia/gnome-shell` versión `0.1.0-alpha.1`, commit
`ff3bc6aa04fb8d0332c4fb385cc9a7c73463a246` (PR nodalia-design#156; si el PR se
fusiona con otro commit, actualizar aquí el commit y, si cambió algo,
las copias).

No se editan a mano: los genera `@nodalia/gnome-shell` desde los tokens. Para
actualizarlos, copia los cuatro ficheros del commit nuevo, actualiza este
fichero y `SHA256SUMS`, y ejecuta `sha256sum -c SHA256SUMS` desde este
directorio. `light-hc` no se copia: la shell solo tiene una variante de alto
contraste y es oscura.

`tools/prepare-nodalix-shell.py` los instala en `data/theme/gnome-shell-sass/`
del código de GNOME Shell y cambia las hojas de entrada para importarlos en
lugar de `_colors.scss`; ver `docs/nodalix-shell.md`.
