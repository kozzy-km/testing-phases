# Verificación en device — checklist de esta rama y pendientes

Build de esta rama (o la release que la incluya). Adreno 619 o similar, Vulkan,
60 fps. El place de prueba para la app de grass: **Flat Terrain** (terrain
plano con grass). Para escenas grandes: Baseplate grande.

Cada sección: qué observar, qué esperar, qué reportar si falla. Nada acá cambia
de comportamiento salvo las secciones C y D (el restore del perfil, el pacing
del governor, y el fps del probe); lo demás son confirmaciones.

## A. B2 — escaneo incremental de partes "quiet"

1. Abrir el place, editar 10 s sin tocar nada.
2. Dev Log → filas `lt_records_rebuilt` y `lt_grid_cells`: esperadas en **0**.
3. Mover unas partes físicas (o tocar una estática con el gizmo): el journal
   debe reconstruir sólo lo marcado (`lt_records_rebuilt` > 0 por ese rato) y
   volver a 0 al asentarse.
4. Esperado: sin picos de CPU al quietarse; `vp_render` estable.
5. Red flag: `lt_grid_cells`/`lt_records_rebuilt` altos sin mover nada →
   el escaneo dejó de ser incremental; reportar.

## B. B3 — subida de buffers de instancias

1. Baseplate con 1 000+ partes estáticas.
2. Orbitar la cámara: `r_scene_encode` y `vp_sync_draws` deben mantenerse
   bajos y estables; el costo no escala con el total de partes quietas.
3. Contraprueba: mover muchas partes a la vez — nada desaparece, el resultado
   sigue siendo correcto.
4. Red flag: hitch al empezar a orbitar o partes que parpadean → reportar.

## C. PR #29 — restore del perfil al salir de Play

(Ver PERF_AUDIT §17–19; el mecanismo: snapshot al entrar, restore al salir si
la sesión logueó frames sobre-objetivo.)

1. Flat Terrain, Play. Mirar el cielo 30–45 s (el governor sube: `quality
   level` sube, `res scale pct` > 90%).
2. Mirar el grass: fps cae. Esperar a que el governor baje solo
   (`res scale pct` cae, posiblemente hasta ~50%; `tier low`).
3. **Stop Play.** Esperado en consola:
   `Detail quality restored to level N after Play ran M over-target frames`
   (si la sesión no registró frames sobre-objetivo, no aparece — correcto).
4. Dev Log tras salir: `quality level` al valor de entrada de la sesión; si la
   evidencia acompaña, sube de a poco (nunca "de golpe" por el restore).
5. El fps badge, en un editor quieto, muestra **idle** (no un número falso):
   el probe de resolución de 1–2 s ya no contamina el EMA.
6. `Luau heaps` > 0 durante y tras Play; al parar aparece
   `play ended: peaks over N sample(s) - resident M MB | Luau H MB | extra
   DataModels D MB`. (Antes leía 0.0 por construcción.)

## D. Bajada más rápida de gráficos (pacing del governor)

Cambios: el primer corte llega tras **12** frames sostenidos sobre-objetivo
(antes 20), y un corte tomado con el promedio sostenido > **1.4× el target**
pace con **settle 15** (antes 45) — los cortes consecutivos llegan más rápido
cuando la escena está claramente sobrepresupuesto; el settle completo se
conserva para overshoot leve. Aplica a todos los GPU/CPU, no sólo Adreno.

1. Repetir el escenario del grass hasta sentir la caída de fps.
2. Medir subjetivamente: ¿cuánto tarda el frame rate en recuperarse frente a
   antes? (Reportar "antes ~X s, ahora ~Y s" y, si se puede, `res scale pct`
   cada segundo durante el episodio.)
3. Esperado: el primer corte llega antes; varios cortes en ráfaga cuando la
   escena está muy sobrepresupuesto. Sin stutter nuevo al orbitar (los cortes
   siguen paceados por el reallocate de targets, ~4/s máximo).
4. Red flag: micro-stutter en ráfagas → el settle severo es demasiado agresivo
   para este dispositivo; reportar y consideramos volver a 15→22 o similar.

## E. Regresión de memoria (checkpoint)

1. Resident RSS tras una sesión de Play y parar: debe volver a la zona de
   ~500–750 MB (no 1.4 GB+). Ver filas `Memory` de la consola.
2. `Grass (GPU)` ~72 MB con grass activo; `Document instances` cercano a 0;
   `Unattributed` sigue dominante — esperado en driver Adreno, no hay
   contabilidad faltante todavía (ver PERF_AUDIT §16.4).

## F. La capa perceptual (§20)

El ladrillo `rustudio_render::motion` **no observa nada** — no hay fila nueva
en el Dev Log, no hay política activa. Orbite el mundo y confirme que no hay
cambio de comportamiento ni regresiones. La telemetría de movimiento y las
políticas 1–5 de §20.1 entrarán solo después de este paso, cada una con su
sección acá.

## Reportar

Al copiar el Dev Log para reportar, incluir siempre: hora apertura de la
página, GPU, driver, las filas `quality level` / `res scale pct` / `tier low` /
`q gate *`, la línea `Detail quality restored ...` si apareció, y el conteo de
frames entre el episodio y la apertura del log.
