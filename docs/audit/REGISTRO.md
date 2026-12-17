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

## Pendiente de auditar (no evaluado todavía)

Actualizador: espacio en disco, bloqueo de pacman, reanudación tras corte, rollback y snapshots
según el sistema de archivos real; migraciones (idempotencia, ejecución parcial); GDM y entrada
de teclado/ratón; recuperación si falla una extensión; kernel y hardware; rendimiento.

## Próxima revisión

Siguiente iteración: actualizador (descarga truncada, firma/hash incorrectos, espacio
insuficiente) y migraciones con pruebas desde estados previos.
