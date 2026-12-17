# Auditoría de rendimiento y bug de ventanas flotantes

Estado:

- **§1 (bug de ventanas flotantes): ARREGLADO** en esta rama, con tests.
- **§2.E1 (medición): HECHO** — el profiler ahora mide el chrome del editor
  (scopes + contadores), y hay un kit reproducible para medir en un place
  grande. Ver §3.
- **§2.A / B / C / D / F: pendientes**, siguen siendo propuesta. Se harán en
  turnos posteriores, cada uno como PR independiente y **justificado por una
  captura** tomada con el kit de E1.

Todo lo de abajo está verificado leyendo el código de la rama (`b116bdc`, ya con
el PR #11).

---

## 1. Bug de las ventanas flotantes (la captura a mitad del arrastre)

### Síntoma
- Al mover una ventana flotante, el marco/sombra aparece **"multiplicado"**
  (varias copias fantasma detrás).
- Los elementos del **Explorer no se ven** en modo ventana (antes sí).

### Causa raíz (confirmada) — regresión del PR #9, no de los arreglos de FPS
Un panel flotante se dibuja por `Viewer { window: None }` (`src/app.rs:6470`),
así que pasa por `Viewer::ui`, que llama `panel_fx::enter(ui, tab.key())`
**cada frame** y enruta el cuerpo por `docked_panel` (`src/app.rs:4586,4613`).

Pero la lista de paneles "vivos" que recibe `panel_fx::tick` solo incluye los
paneles **anclados** (dock):

```rust
// src/app.rs:6918
let live: HashSet<&'static str> =
    self.dock.iter_all_tabs().map(|(_, tab)| tab.key()).collect();
crate::panel_fx::tick(&ctx, &live, |key| self.ed.take_panel_paint(key));
```

Una ventana flotante **no está en el dock**, por lo que su key **no está en
`live`**. Entonces `panel_fx::tick` (`src/panel_fx.rs:147`) la trata como
"cerrada" **cada frame**:

1. La quita de `entered` y le añade un **ghost que se desvanece** → una copia
   fantasma por frame. Como arrastrar pide repintado continuo, se acumulan
   varias copias en posiciones anteriores ⇒ el efecto **"multiplicado"**.
2. Al frame siguiente `enter` no la encuentra en `entered`, reinicia el ramp de
   entrada ⇒ opacidad atascada en ~10 % (`panel_fx::opacity` arranca en 0.1)
   ⇒ el Explorer parece **vacío**.

El chrome (título) sí se ve porque se dibuja fuera de `docked_panel`, a opacidad
completa; solo el cuerpo (los items) queda al 10 %.

### Qué más se ve afectado
**Todos los paneles que usan `panel_fx::enter` y `docked_panel`**: Explorer,
Properties y Output, en modo ventana flotante. La razón por la que en tu captura
Properties se ve bien es que estaba **anclado** (en `live`); si la flotaras,
tendría el mismo problema. El 3D, los tabs de documento y el editor de scripts
no usan `panel_fx::enter`, así que no se ven afectados.

### Arreglo aplicado
La lista de "vivos" se construye ahora en una función propia, testeable, que
incluye **dock + ventanas flotantes** (`src/app.rs`, `live_panel_keys`):

```rust
pub(crate) fn live_panel_keys(
    dock: &egui_dock::DockState<Tab>,
    floating: &crate::mobile_windows::MobileWindowManager,
) -> std::collections::HashSet<&'static str> {
    let mut live: std::collections::HashSet<&'static str> =
        dock.iter_all_tabs().map(|(_, tab)| tab.key()).collect();
    live.extend(floating.windows().iter().map(|w| w.tab.key()));
    live
}
```

y `finish_frame` la usa: `let live = live_panel_keys(&self.dock, &self.mobile_windows);`.

- El panel flotante se considera "presente": `tick` **no** lo marca como cerrado
  (sin ghosts), `entered` persiste (ramp completo, items visibles), y la caché del
  panel se conserva.
- Las ventanas **minimizadas** siguen en `windows()`, así que también conservan
  su entrada y su caché: minimizar al riel no es cerrar.
- La animación real de cierre (Dock Back / Close) la sigue haciendo
  `mobile_windows::paint_exiting` con su propio ghost, así que no se pierde nada.
- No toca el render ni el viewport: cero riesgo de pérdida de calidad de preview.

### Protección contra una regresión que el arreglo habría introducido
Antes del arreglo, un panel flotante estaba siempre "entrando", así que
`docked_panel` tomaba la ruta de **dibujo simple** (una tessellation). Con el
arreglo, un panel flotante ya asentado pasaría a la ruta de **captura** de la
caché: como la geometría de la ventana cambia en cada frame del arrastre, la
caché nunca acierta y se pagaría una **segunda tessellation por frame** — justo
el coste que el PR #11 eliminó para el header animado.

Por eso `mobile_windows::show` ahora publica **movimiento de UI** mientras una
ventana se arrastra, se redimensiona, tiene un spring en marcha o se está
disolviendo (`chrome_springs_moving` + `motion::mark_ui_anim`):

- el panel alojado se dibuja **una vez** por frame, sin captura (mismo coste que
  antes del arreglo);
- y de paso el viewport 3D puede reutilizar su textura de escena cacheada
  mientras solo se mueve el chrome, que es exactamente para lo que existe la
  señal (PR #11). Solo reutiliza si la firma de la escena no cambió, y nunca
  durante Play.

Cuando todo está asentado el flag es `false`, así que no pide frames extra.

### Tests del arreglo
- `src/app.rs`, `mod panel_liveness_tests` (4 tests): un panel flotante cuenta
  como abierto (Explorer, Properties y Output), uno minimizado también, uno
  anclado sigue contando, y uno **realmente cerrado** desaparece de `live` (para
  que el fundido de salida siga ocurriendo).
- `src/panel_fx.rs` (2 tests nuevos): un panel que sigue dibujando cada frame con
  su key en `live` termina su ramp a opacidad completa y **nunca** genera ghost;
  y el modo de fallo que se elimina queda documentado como contrato — una key
  ausente de `live` genera **un ghost por frame** (las copias "multiplicadas").
- `src/mobile_windows.rs` (2 tests nuevos): `chrome_springs_moving` solo reporta
  movimiento mientras algo se mueve (incluido el overshoot del spring, que cuenta
  como asentado), y un paso flotante en movimiento publica la señal de UI que
  `panel_cache` lee al frame siguiente.

CI: `panel_liveness_tests::`, `panel_fx::`,
`mobile_windows::tests::chrome_springs`,
`mobile_windows::tests::a_moving_floating_pass`
(`.github/workflows/android-apk.yml`).

---

## 2. Auditoría de rendimiento (sin pérdida de calidad)

El motor ya está bastante maduro: culling de frustum + oclusión, LOD,
instancing, batching estático/dinámico con reconstrucción limitada por tasa,
GC de Luau incremental con presupuesto por frame, calidad automática adaptativa
con histéresis, y formato HDR reducido en móvil (`scene_hdr_format`). Las
propuestas atacan lo que **queda**, sobre todo trabajo por frame en edición y
coste de CPU/GPU en escenas grandes.

### A. Trabajo por frame en edición que se puede omitir (ganancia alta, riesgo bajo)

- **A1. Bloque de pintado sin gatear (`src/viewport.rs:1619–1660`).** El early-out
  `reuse_ui_anim` de PR #11 está dentro de `draw_world` (2436), pero este bloque
  sigue corriendo cada frame aunque solo se mueva el chrome: `hover_pick`,
  `handles`, `sync_view_draws`, `grid_lines`, `frame_lighting`, y el envío
  `scene.set_frame`. Gatearlo con `!reuse_ui_anim` (recalculando
  `scene_sig = doc.journal_end + cam.pos + cam.forward`) omite todo ese trabajo
  de preparación en frames de pura animación de UI. El frame ya se omite
  visualmente, así que reutilizar la escena del frame anterior es seguro.
  *Nota:* hay que verificar que `sync_view_draws` no alimente también el
  `wire_frame` del frame saltado (ver A3).

- **A2. `frame_lighting` completo en cada frame de edición**
  (`game_view.rs:3599`): `sync_sky`, `sync_indoor`, `sync_studs`, gather de luces
  con culling de frustum y cálculo de cascadas de sombra. En una escena estática
  sin cambios esto es trabajo repetido. Cachear el resultado por
  `(journal_end, firma de cámara, perfil de calidad)` y reutilizarlo cuando no
  cambie nada. Ganancia notable en escenas con muchas luces.

- **A3. `wire_geometry` cada frame** (`viewport.rs:1810`). Los gizmos, cajas de
  selección y rejilla se reconstruyen aunque nada se mueva. Cachear por
  `(selección, journal_end, cámara, rejilla)`; en frames de chrome estático el
  `wire_frame` puede reutilizarse (el render del frame se omite de todos modos).

- **A4. `grid_lines` reconstruida cada frame** (`viewport.rs:1830`). La rejilla
  solo depende de `grid_size`. Cachear el `Vec<LineVertex>` por `grid_size` en vez
  de regenerarlo cada frame.

- **A5. `draw_view_gui` reconstruye los batches de GUI cada frame**
  (`game_view.rs:2599`, `world_batches.clear()`). Solo es necesario si hay GUI
  animada, partículas o beams vivos. Cuando la escena es estática y no hay
  efectos animados, reutilizar los batches (gate por `journal_end` + firma de
  efectos). Hay que conservar el `clear()` cuando sí hay partículas/beams para no
  acumular geometría.

### B. Coste de CPU/GPU en escenas grandes (ganancia alta, riesgo medio)

- **B1. `frame_lighting::gather` recorre las luces cada frame.** En lugares con
  miles de luces el gather + culling es O(n). Mantener un índice espacial
  (grid/celdas) de luces y consultar solo las celdas visibles por el frustum,
  actualizado por marks del journal. Reduce el coste de iluminación en proyectos
  grandes sin tocar la calidad.

- **B2. Reconstrucción estática y escaneo de partes "quiet".** Ya está limitada
  por tasa (`last_rebuild`), pero en un lugar enorme el escaneo de qué partes
  pasaron de dinámicas a estáticas puede ser costoso. Confirmar que el escaneo es
  incremental (solo partes marcadas por el journal) y no un barrido completo del
  documento cada intervalo.

- **B3. Subida de buffers de instancias.** `instance_buf` se reescribe con las
  instancias dinámicas cada frame (`render.rs:6839`); el buffer solo crece
  (next_power_of_two), bien. Verificar que las instancias **estáticas** no se
  resuban cada frame (deberían quedar en buffers estáticos y solo subirse las
  dinámicas). Si se resube todo, separar el upload estático del dinámico.

### C. UI / egui (ganancia media, riesgo bajo)

- **C1. `exit_fx::tick` clona los shapes del Foreground cada frame**
  (`src/exit_fx.rs:117`) solo para detectar cierres. En escenas con mucha UI esto
  es una asignación/clonado por frame. Optimización: rastrear presencia por layer
  (p. ej. un hash de la lista de layers con shapes) y clonar únicamente cuando un
  layer desaparece, no cada frame.

- **C2. Paneles flotantes usan `docked_panel` (capture/replay).** El arreglo de §1
  ya añade el marcado de `ui_anim` durante el arrastre/redimensión/spring, así que
  la doble tessellation durante el movimiento **ya no ocurre**. Lo que queda por
  valorar (medir antes con `ui_floating_body` vs `panel_capture`) es dibujar el
  cuerpo flotante **directamente**, sin captura, incluso en reposo: la ventana ya
  tiene su propio chrome y no necesita la caché de panel anclado. Ganancia
  esperada: una tessellation menos al asentarse y menos memoria de snapshots.

### D. Luau (ganancia media, riesgo bajo)

- **D1. `gc_full` en momentos sensibles.** `gc_full` hace un ciclo completo
  (puede ser un pico de varios ms). Confirmar que solo se llama al cambiar de
  lugar / `onTrimMemory` y nunca durante juego o arrastre. El `gc_step`
  incremental ya está bien presupuestado (`runtime.rs:7883`); no tocarlo.

- **D2. Scheduler por frame.** Verificar que `Runtime::step` no dispare eventos
  innecesarios cuando no hay scripts activos (p. ej. Heartbeat sin conexiones).
  El profiler de scripts (`script_profiler.rs`) ya permite medir; usarlo para
  confirmar antes de cambiar.

### E. Medición (hacer primero para no optimizar a ciegas)

- **E1. Usar el profiler integrado — HECHO, ver §3.** El profiler ya existía,
  pero el **chrome del editor estaba casi invisible**: `Cat::Ui` tenía unos pocos
  scopes (dock, los tres paneles grandes, ribbon) y **ningún contador**, y las
  ventanas flotantes se dibujaban **después** de que el scope `dock_panels` se
  cerrara, así que no aparecían en ningún scope. Una captura podía decir
  "16 ms de UI" sin poder decir de qué parte. E1 cierra ese hueco; no optimiza
  nada todavía.

### F. Soporte de 32 bits (futuro, no ahora)

- El formato HDR ya cae a `Rgba8Unorm` cuando no hay float RTs
  (`scene_hdr_format`), y la calidad automática reduce detalle. Para 32-bit el
  cuello será **memoria** (texturas, buffers, heap de Luau). Cuando se aborde:
  presupuestar memoria de texturas/atlases, limitar el tamaño de
  `instance_buf`/buffers estáticos, y vigilar el heap de Luau (el `gc_step` ya
  tiene umbral de 32 MB). Esto es fase posterior, como pediste.

---

## 3. E1 aplicado: qué se añadió y cómo se usa

### Instrumentación (sin cambios de comportamiento)

Scopes nuevos, todos `Cat::Ui` (tabla completa y comentada en `src/ui_profile.rs`):

| scope | archivo | qué cubre |
|---|---|---|
| `panel_capture` | `panel_cache.rs` | **fallo** de caché: dibujar + retessellar |
| `panel_anim_draw` | `panel_cache.rs` | dibujo sin captura mientras el chrome anima |
| `panel_windows` | `app.rs` | ventanas nativas emergentes (una por ventana del SO) |
| `ui_floating_windows` | `mobile_windows.rs` | todo el paso de ventanas flotantes |
| `ui_floating_body` | `mobile_windows.rs` | el dibujo de los paneles alojados |
| `ui_floating_exit` | `mobile_windows.rs` | fundidos de cierre / minimizado |
| `panel_fx_tick` | `panel_fx.rs` | el diff abierto/cerrado de cada frame |
| `panel_fx_ghosts` | `panel_fx.rs` | clonar + fundir el último paint del panel |
| `ui_exit_fx` | `exit_fx.rs` | el fundidor de capas completo |
| `ui_exit_fx_capture` | `exit_fx.rs` | fotografiar las capas Foreground |
| `ui_exit_fx_fade` | `exit_fx.rs` | fundir las superficies que salen |
| `ui_counters` | `ui_profile.rs` | el coste del propio muestreo |

`panel_replay` (acierto de caché) ya existía: ahora su **ratio** contra
`panel_capture` dice si la caché está funcionando en un place grande.

Contadores nuevos (`src/ui_profile.rs`, publicados en `finish_frame` después de
los fundidores): `dock tabs`, `floating windows`, `floating windows minimized`,
`popped-out windows`, `panel snapshots`, `panel ghosts`, `exit ghosts`,
`ui animating`. Son **estado muestreado**, no acumuladores: con el profiler
apagado `sample()` vuelve tras una sola carga atómica (~1 ns), así que no hay
coste añadido en el camino caliente.

Lecturas clave:

- `panel ghosts` que **no baja** mientras arrastras una ventana = el bug de §1.
  Debe ser 0 para una ventana que solo se mueve.
- `panel snapshots` en 3 con `panel_replay` dominando `panel_capture` = la caché
  funciona. Lo contrario con el editor quieto es una regresión.
- `ui animating` en 1 explica los fallos de caché: mientras el chrome se mueve, la
  geometría del dock cambia cada frame y los paneles se redibujan a propósito
  (PR #11).

### Kit de medición reproducible

- **`tools/perf/gen_place.py`** — genera un place grande **determinista**
  (`.rbxlx`): `--preset small|medium|large|huge` o `--parts/--blocks/--lights/
  --moving/--scripts`. Partes con formas, materiales, colores, tamaños y
  rotaciones variados (partes idénticas se instanciarían en un solo draw y
  esconderían el coste), agrupadas en Models, con luces, partes sin anclar para
  el solver, workers Luau con Heartbeat, y un **script de cámara fija** para que
  dos capturas sean comparables. `--preset large` = 60 000 partes, 400 luces,
  42 MB, en menos de un segundo.
- **`tools/perf/measure.py`** — captura, resume y compara:
  - suma el coste *self* por categoría y da el **total de UI** y su porcentaje
    del frame, con los scopes del chrome ordenados por coste y sus contadores;
  - hace **A/A primero** (dos capturas del mismo binario) para medir el ruido de
    la máquina, y **rechaza** declarar una mejora que quepa en ese ruido;
  - lee el `verdict` del CLI (`--profile-diff`), nunca inventa su propio test de
    significación;
  - avisa si la captura se tomó con `--no-ui` (el chrome nunca se dibujó, así que
    el total de UI no es el coste del editor).

Ambos tienen `--self-test`, que corre en CI sin GPU, sin display y sin place.

### Receta

```sh
python3 tools/perf/gen_place.py --preset large --out /tmp/perf-large.rbxlx
python3 tools/perf/measure.py --bin rustudio --place /tmp/perf-large.rbxlx \
    --out /tmp/e1 --mode play --seconds 10 --instr --aa
```

**Trampa importante:** `--headless` solo es legal con `--no-ui`, y `--no-ui` no
dibuja los paneles. Para medir el chrome hay que capturar **con la UI activa** y
sin `--headless`; `--profile-capture` relanza la app dentro de gamescope en Linux,
así que no hace falta display. Mejor aún un **place real**: `place_a`, `place_b`,
`place_c` son los que ya usa el gate de `tools/fidelity/fidelity.py perf`.

Detalle completo en `docs/PROFILING.md` («Measuring the editor chrome (E1)»).

### Regla de aceptación para las fases siguientes

Ninguna optimización de A/B/C/D entra sin:

1. una captura **antes** en un place grande que muestre el coste en el scope que
   se quiere atacar (no "creo que está ahí");
2. una captura **después** del mismo place, misma cámara, mismo `--window`,
   mismo modo, con `--instr`;
3. un A/A que demuestre que la máquina es lo bastante silenciosa, y un
   `verdict` del CLI que no sea `noise`;
4. **cero** scopes con `verdict: slower` sin explicación, y los contadores del
   chrome sin cambios inesperados (p. ej. `panel ghosts` > 0 en reposo);
5. los tests de UI/fidelidad y el gate de fps existentes en verde, sin pérdida de
   calidad de preview.

---

## 4. G — coste por píxel: por qué el visor maximizado baja a 50 fps

### La medición del usuario (Moto G85 5G, Adreno 619, Android)

Mismo lugar vacío (Baseplate), misma cámara, misma sesión, preset *Custom*:

| Paneles | Visor (px físicos aprox.) | Píxeles | FPS | ms/frame |
|---|---|---|---|---|
| Explorer + Properties acoplados | 415 × 459 | ~0,19 M | **120** | 8,3 |
| Paneles minimizados | 1490 × 459 | ~0,68 M | **50** | 20,0 |

(El tamaño lógico del visor se multiplica por la densidad del teléfono; lo que
importa es la **proporción**: ×3,6 píxeles → ×2,4 tiempo de frame.)

Ajuste lineal de esos dos puntos: **~3,8 ms fijos + ~10,5 ms por Mpx**. Es
decir: el coste dominante es **por píxel**, no por frame ni por instancia.

Consecuencias inmediatas:

- **A1–A5 no pueden explicar esto.** Son trabajo por frame (CPU); si el coste
  fuera por frame, minimizar paneles no cambiaría nada.
- Para 60 fps (16,67 ms) el presupuesto es ~1,23 Mpx frente a los ~1,54 Mpx del
  visor maximizado ⇒ hace falta una reducción de **~9 % lineal**, no de la
  mitad. Es un recorte leve, no un visor borroso.

### Las tres causas concretas en el código

1. **`game_view.rs`: el techo de píxeles de Android solo se aplica en Play.**
   La rama era `else if cfg!(android) && self.is_playing() && scale >= 0.999`
   (tope `MOBILE_PLAY_MAX_PX = 1_250_000`, clamp 0,55–1). El otro techo,
   `is_powervr` (600 000 px), nunca dispara en Adreno. Resultado: **en Edición,
   sobre Adreno, el visor renderiza a resolución nativa completa sin techo**.
2. **`quality.rs`: `Automatic` apunta a 34 ms (~29 fps) hasta el nivel 13.**
   Con 20 ms el perfil automático está *satisfecho* e incluso puede subir de
   nivel. Nada en el sistema defendía los 60 fps. Y el usuario estaba en
   *Custom*, donde `quality_profile()` devuelve `None` ⇒ el perfil ni corría.
3. **`postfx.rs`: el coste de los post-efectos crece con la resolución.**
   `post_fx_scale = sqrt(px / 2_073_600)` alimenta `studio_sun_rays_taps`
   (hasta 12 taps radiales) y `studio_blur_params` (hasta 7 pares de taps).
   El lugar del usuario tiene Bloom + DoF + SunRays + Atmosphere.

### G2 aplicado — gobernador adaptativo de resolución

`rustudio_render::quality::AdaptiveScale`: una máquina de estados pura, con la
misma forma que `Automatic` pero cambiando **píxeles** en vez de **detalle**.

| Parámetro | Valor | Por qué |
|---|---|---|
| Objetivo | 16,67 ms (60 fps) | el criterio del usuario |
| Banda muerta | 13,0 – 17,3 ms | dentro de ella no se toca nada |
| Paso abajo | ×0,92 lineal (−15 % px) | ~1 s de 50 fps ⇒ recupera 60 |
| Paso arriba | ×1,04 lineal (+8 % px) | subir es la dirección arriesgada |
| Evidencia abajo | 20 frames (~0,33 s) | reaccionar rápido a una caída |
| Evidencia arriba | 150 frames (~2,5 s) | devolver píxeles solo con margen sostenido |
| Asentamiento | 45 frames tras cambio/resize | `ensure_target` realoca texturas |
| Suelo | 0,5 lineal (¼ de los píxeles) | más abajo manda el perfil de detalle |

Lo que **no** hace, y está cubierto por tests:

- Nunca supera el ajuste *3D resolution* del usuario: ese es el techo, esto es
  un multiplicador por debajo.
- Solo escala el target 3D. Texto, ribbon y paneles siguen a resolución nativa.
- Solo actúa si el frame es **render-bound** (`render_avg > 0,625 × frame_avg`).
  Un frame limitado por CPU (Luau, física, un Explorer enorme) no se contesta
  con menos píxeles: sería emborronar gratis.
- Un dispositivo que ya mantiene el objetivo a resolución nativa **nunca se
  mueve de 1,0**. En escritorio el ajuste viene *off* por defecto.
- Frames de textura cacheada, de tamaño retenido durante una animación, de
  inactividad y absurdos no son muestras.
- Un cambio de tamaño del target reinicia la ventana de evidencia: los frames
  viejos describen otro trabajo.
- Un `view_render_size` explícito está exento: los selftests de iluminación y
  bloom proyectan sobre esos píxeles exactos y comparan contra Studio.
- El tamaño retenido durante una animación (`hold_size`) se aplica *después* del
  multiplicador, así que el gobernador no pelea con el arreglo del PR #11.

**Dos trampas que el gobernador tuvo que rodear** (encontradas leyendo el
código, no supuestas):

1. **En Edición el repaint es bajo demanda.** `src/app.rs` (`finish_frame`)
   duerme hasta **300 ms** entre frames cuando no hay nada pendiente. Un
   intervalo de 300 ms *no* es un visor a 3 fps: es un visor ocioso. Por eso el
   gobernador exige evidencia de render (`render_avg > 0,625 × frame_avg`) y
   nunca usa el intervalo solo. Test: `an_idle_edit_viewports_long_gaps_are_not_pressure`.
2. **En el preset *Custom* no había timing GPU.** `gpu_timing::set_automatic`
   solo se activaba con `frame.quality.is_some()`, y *Custom* devuelve `None`
   ⇒ `last_scene_ms()` era siempre `None`, justo en la configuración donde se
   tomaron las medidas del teléfono. Se añadió `gpu_timing::set_scene_wanted`
   (2 timestamps por encoder, el mínimo) y `quality_cpu_ms` ahora se mide en
   todos los presets como respaldo cuando el driver no soporta timestamps.
   La semántica de `Automatic` no se tocó.

Ajuste nuevo en **Settings → Performance → Adaptive 3D resolution**
(*Adaptive* / *Off (always native)*), env `RUSTUDIO_PERF_ADAPTIVE_RES`,
**on por defecto en Android, off en escritorio**. Traducido a los 9 idiomas.

Medición: contadores nuevos `3D adaptive scale` y `3D target pixels`
(`Cat::Render`), visibles en el reporte del perfilador junto a `render items`.
`1.0` = el visor está en el ajuste del usuario; por debajo, el gobernador está
sosteniendo el frame rate.

Tests: **13 nuevos** en `quality.rs` (24 en el módulo), más 2 en
`rustudio_settings.rs`. CI corre `cargo test -p rustudio-render --lib quality::`
en cada build, con la guarda de "filtro vacío" para que un módulo renombrado no
pase en silencio.

### Pendiente dentro de G

- **G1** — medir en el dispositivo con el kit de E1, visor chico vs grande, y
  separar carril GPU de carril CPU con `--instr`.
- **G3** — perfil de calidad móvil orientado a 60 fps con histéresis (hoy
  `TARGET_MS` sigue siendo el de Studio en Windows: 34 ms hasta el nivel 13).
- **G4** — taps y resolución de post-FX según perfil (los taps de SunRays y del
  blur crecen con `post_fx_scale` aunque el perfil sea bajo).
- **G5** — overdraw de grid/baseplate en visores grandes.

---

## 5. H / G3 / G4 — que la optimización sirva en cualquier dispositivo

La pregunta fue: *¿esto se aplica en todos los dispositivos?* La lógica del
gobernador sí (mide tiempo de frame, no tiene nada del Adreno 619), pero había
tres huecos concretos. RForge es **Android-only**, así que el default de Android
ya era el correcto: no hace falta activarlo en escritorio.

### H2 — el suelo ahora depende de la clase de dispositivo

Antes el suelo era 0,5 lineal (¼ de los píxeles) para todos. Eso puede no
alcanzar en una GPU débil, y en una potente nunca se toca.

| Clase | Suelo | De dónde sale |
|---|---|---|
| Capaz | **0,5** lineal (¼ px) | el valor de G2, sin cambios |
| Débil | **0,35** lineal (~1/8 px) | el mismo clamp que la ruta PowerVR ya usaba |

La clase la decide `GpuCaps::weak_reason()`, que ya existía: adaptador por
software, backend OpenGL ES, PowerVR, Intel pre-Skylake, o límites downlevel.
En el Moto G85 5G con Vulkan **no** es débil ⇒ sigue con 0,5. Un teléfono que
cayó a GLES por el guard de Vulkan sí lo es ⇒ puede llegar a 0,35.

**"Mínimo pero no tanto" queda garantizado por construcción**: el gobernador
baja de a 8 % y solo sigue mientras el frame siga pasado de objetivo. Un
dispositivo débil que llega a 60 fps en 0,6 nunca se acerca al suelo profundo.
El suelo extra es margen que solo se gasta cuando el shallow no alcanzó.
`RUSTUDIO_LOWEND=0` devuelve los píxeles al instante.

### G3 — `Automatic` por fin defiende 60 fps

`TARGET_MS` es la tabla de Studio en Windows: **34 ms (~29 fps) hasta el nivel
13**. Con 20 ms el perfil automático estaba *satisfecho* y hasta subía de nivel.
Nada defendía los 60 fps.

Se añadió `FrameTarget`:

| | Studio (escritorio) | Smooth60 (Android) |
|---|---|---|
| Objetivo por nivel | 34 → 19 ms | **16,67 ms en los 21** |
| Piso del upshift | 17,5 ms | **13,0 ms** |
| Umbral de bajada rápida | 60 ms | **33 ms** |

El piso del upshift importa tanto como el objetivo: con el de Studio (17,5 ms)
el controlador volvía a subir a 57 fps y deshacía el trabajo. Hay un test que
contrasta las dos políticas desde el mismo estado: con 17 ms, Studio sube y
Smooth60 se queda.

La tabla de Studio queda **bit a bit igual** en escritorio, así que los tests de
paridad siguen describiendo a Studio y no a nosotros.

### G4 — SunRays era el único schedule que ignoraba el tier

`studio_sun_rays_taps(size)` no recibía `post_fx_tier`, a diferencia de bloom y
blur. Un perfil de nivel 8 pagaba igual hasta 12 muestras radiales por píxel.
Ahora el tier lo topa: **tier 0 → 3, 1 → 6, 2 → 9, 3 → 12**. En tier 3 no cambia
nada, así que los números de paridad con Studio siguen siendo exactos.

Esto **compone** con el gobernador en vez de duplicarlo: `post_fx_scale` se
calcula sobre el target *ya renderizado*, así que un visor que el gobernador
recortió pide menos taps por su cuenta.

Lo que **no** se hizo, a propósito: en el preset *Custom* `post_fx_tier` sigue en
3. Bajarlo apagaría DoF y SunRays (están gateados a `tier >= 3`), y *Custom* es la
promesa documentada de "el control total queda en manos del usuario". En Custom
el que trabaja es el gobernador de resolución, no un apagado silencioso de
efectos.

### Empaquetado — un APK, un ABI, nombre honesto

`rforge-v<versión>-universal-release.apk` → **`rforge-v<versión>-arm64-release.apk`**.
El nombre viejo prometía todos los dispositivos y entregaba arm64 + x86_64 sin
nada de ARM de 32 bits. La mitad x86_64 solo servía a emuladores y Chromebooks
Intel, y le costaba a cada teléfono una segunda copia de la librería nativa.

- El job `universal-apk` pasa a `release-apk`, repack de una sola entrada.
- El verificador exige que `lib/arm64-v8a/` sea la **única** carpeta de ABI.
- El build de x86_64 sigue corriendo y sube `raw-apk-x64` (artifact de 1 día) para
  poder instalar en un emulador; no es parte del release.
- El updater in-app elige el primer asset `.apk`, así que el rename no lo rompe.

Archivos de Windows eliminados: `tools/windows/` (4 scripts), `assets/icons/rforge.ico`,
el bloque `winresource` de `build.rs` y su build-dependency (con `Cargo.lock`
actualizado: se fueron `winresource` y `toml 1.1.8`, que quedó huérfano). Las 29
ramas `cfg!(windows)` que quedan son cosas como `explorer` vs `xdg-open`: en
Android son código muerto en compilación, no cuestan un byte ni un ciclo, y
sacarlas es un diff grande sin ganancia de FPS. Quedan para una limpieza aparte.

---

## 6. I — la regresión de las animaciones (causa raíz y arreglo)

Después del PR #14 volvieron las caídas al animar el header (UI/Avatar/Script) y
al minimizar Explorer/Properties/Console. **La causa era mía, del PR #14**, y son
tres cosas independientes.

### Causa 1 — G3 volvió a `Automatic` gatillo fácil, y las animaciones lo alimentaban

Las frames de una animación de chrome son lentas *por la animación*, no por el
mundo. El gobernador de resolución ya las filtraba (`!ui_only_frame`);
**`Automatic` no**. Con la tabla de Studio (34 ms) una frame de 35 ms no disparaba
nada; con la de 60 fps (16,67 ms) sí, y por encima de 33 ms entraba la bajada
rápida de 5 frames.

Simulación de 6 clics por las pestañas, ráfagas de 8 frames a 35 ms:

| Política | Bajadas de detalle | Nivel final |
|---|---|---|
| Studio | 0 | 11 |
| Smooth60 (PR #14) | **4** | **1** |

Cada bajada cambia el divisor de tiles de sombra y la pirámide de bloom, o sea
**reasigna targets en medio de la animación**. Ese era el stutter, y además se
llevaba el detalle al nivel 1 sin que nadie lo pidiera.

**I1** — `Automatic::observe_gated(ms, render, representative)`: una frame que no
renderizó el mundo no es evidencia, y arma una ventana de asentamiento
(`CHROME_SETTLE = 30`) porque la primera frame en calma incluye la reasignación
one-off del target. Con esto, las dos políticas dan **0 bajadas** en el mismo
escenario.

**I4** — `MIN_STEP_GAP = 30` frames entre pasos. La bajada rápida se evaluaba
*antes* de la guarda de cooldown, así que podía disparar cada 5 frames. Ahora
200 frames a 90 ms producen 4 pasos en vez de ~40.

### Causa 2 — los timestamps de GPU estaban prendidos para siempre

`set_scene_wanted(true)` hacía que `gpu_timing::end_frame` resolviera las queries
con un **segundo `queue.submit`**, mapeara un buffer de readback y llamara
`device.poll` **en cada frame renderizada**. En el preset Custom eso antes estaba
apagado: era costo puro agregado por mí.

**I2** — `AdaptiveScale::wants_gpu()`: las queries se arman solo cuando hay una
decisión que tomar (media de frames por encima del objetivo). Medido en
simulación: **0 de 1200 frames armadas** en una sesión en calma con animaciones
periódicas; 86 de 200 cuando de verdad está por encima del objetivo.

Dos precisiones honestas:

- `gpu_timing::on()` también se prende con un preset de calidad activo
  (`set_automatic`), con el profiler o con `--bench`. El ahorro es completo en
  **Custom**, que es el preset por defecto y el único donde el gobernador de
  resolución es la única perilla; con un preset activo el controlador de detalle
  ya pedía esas timestamps y eso no cambió.
- El armado se cambia **después** de leer `last_scene_ms()`, no antes: esa
  función devuelve `None` cuando las queries están apagadas, así que desarmar
  primero dejaría la muestra de la frame anterior sin consumir y la entregaría
  vieja al rearmar.

### Causa 3 — el overlay se quedó sin la línea de GPU

`last_scene_ms()` **consume** el resultado de la query. `draw_world` lo leía
primero, así que `record_frame_auto_gpu` siempre recibía `None`.

**I3** — el viewport guarda la muestra en `Game::gpu_sample` y el overlay la usa.
Los wrappers `record_frame_auto_gpu` / `push_frame_with_gpu_timing` se eliminaron:
ya no pueden ver una muestra y dejarlos era API muerta y engañosa.

### Resolución primero, detalle después

Los dos knobs actuaban en paralelo, cada uno con su propia evidencia. Ahora hay
un orden explícito, y es la razón de ser de `Automatic::gate`:

- **El detalle solo puede bajar** cuando el gobernador de resolución no tiene
  nada más que dar (`exhausted()`): está en el suelo, apagado, o lleva
  `RES_STALL_FRAMES = 150` frames por encima del objetivo sin poder moverse.
- **El detalle solo puede subir** cuando el visor volvió a resolución nativa
  (`at_native()`). Los píxeles se devuelven antes que los efectos.

Por qué ese orden: los píxeles son continuos, baratos de cambiar y no apagan
nada; un paso de detalle reasigna targets de sombra y bloom y apaga efectos
enteros. La válvula de `stalled` cubre al driver sin timestamp queries, donde la
evidencia de render nunca llega: sin ella, ninguno de los dos knobs se movería.

### I5 — presupuesto de píxeles aprendido (la parte proactiva)

Lo que faltaba para que "más compleja la escena, menos resolución" no tuviera una
caída visible de ~2 s: el gobernador aprende **cuántos píxeles aguanta este
dispositivo a 60 fps** (`budget_px`), y lo aprende *bajo la escena que está en
pantalla*.

- **Al cambiar el viewport** (minimizar paneles, rotar el teléfono) la cantidad de
  píxeles que el dispositivo aguanta no cambió: cambió lo que el rect pide. La
  escala nueva se deriva al instante: `sqrt(budget / native)`. En la simulación,
  minimizar pasa de 1,0 a 0,5284 en **una frame**, no en dos segundos.
- **Al cambiar mucho la escena** (`cost_shifted`, deriva sostenida de 1,5× sobre
  `drawn_instances`): se **tira la evidencia vieja**, no se adivina una escala.
  Un borrador multiplicaba el presupuesto por `costo_viejo / costo_nuevo` y estaba
  mal dos veces: el bucle medido ya mete el costo nuevo en el presupuesto, así que
  la estimación corregía doble; y como el presupuesto se re-aprende en cada frame
  en calma, la referencia perseguía la deriva y el término **nunca disparaba**.
  Lo que un cambio de complejidad pide de verdad es evidencia fresca.
- El presupuesto sigue siendo sensible a la complejidad porque se aprende bajo la
  escena actual: en la simulación, una escena 4× más pesada pasa el presupuesto de
  1,54 M a 385 k píxeles, y eso es lo que un resize posterior acarrea.
- `native_px_seen` distingue un resize real de un paso propio. Sin eso, aplicar el
  presupuesto después de nuestro propio paso **lo deshacía** (el px renderizado
  cambia, el viewport no). Hay un test que exige descenso monótono.
- La histéresis de 1,5× evita que la resolución "respire" al orbitar: `drawn_instances`
  se mueve con la cámara todo el tiempo.

### Verificación

45 tests en `quality::` (12 nuevos). Sin cargo en el sandbox, así que cada
aserción se validó antes contra una simulación fiel de los dos controladores
(`target/sim_quality.py`, 64 checks): los 33 tests anteriores siguen pasando, y los
escenarios nuevos —animaciones, orden de perillas, presupuesto, histéresis,
válvula de stall, armado de queries— también.

---

## 7. G5 + A1–A4 — la rejilla para la cámara, y el trabajo que nadie lee

### G5 — qué costaba la rejilla

`grid_lines` emitía **siempre 258 líneas** (516 vértices), de −256 a +256 studs,
sin importar la cámara. Se dibujan como `LineList` con *alpha blending* y sin
escritura de profundidad, y `fs_line` les aplica un fade por distancia:
`1 − clamp((d − 80) / 260, 0, 1)`. O sea que **el shader ya apagaba las líneas
lejanas, pero el GPU igual las rasterizaba y mezclaba**: un fragmento con
alpha 0 cuesta el blend completo.

Medido con un proxy de píxeles mezclados (proyección + recorte al viewport +
integral del fade del shader a lo largo del segmento, `target/sim_grid.py`):

| Cámara | Líneas | Píxeles mezclados | Perceptible |
|---|---|---|---|
| La de la captura de rustudio (−55,6, 51, 4,2) | 258 → 258 | 194 232 → 187 855 (**−3 %**) | igual |
| La de la captura de RForge (−574, 52, 0) | 258 → **60** | 122 258 → **2 139** (**−98 %**) | igual |
| Cenital a 52 studs | 258 → 258 | 69 869 → 69 869 (0 %) | igual |
| Alejada (0, 400, 400) | 258 → **0** | 166 713 → **0** (**−100 %**) | igual |

**El ahorro depende de la cámara**, y eso es lo honesto: cerca del baseplate es
poco, lejos es casi todo el pase. Lo que no cambia nunca es lo que se ve.

Dos recortes, los dos invisibles por construcción:

1. **Trim a la esfera de fade.** La distancia a lo largo de una recta es convexa,
   así que la parte visible es un único intervalo: `|z − cz| ≤ √(R² − dx² − dy²)`.
   Cada línea sigue teniendo **dos vértices**, y su extremo cae exactamente donde
   `fs_line` llega a alpha 0. Hay un test que exige que cada extremo sea *o el
   original, o está sobre la esfera*, y otro que compara las constantes de
   `mech.rs` contra el texto de `shader.wgsl` para que no se separen nunca.
2. **LOD por espaciado en pantalla.** Las líneas menores a menos de
   `GRID_MIN_PX = 6` px se desvanecen (smoothstep entre 6 y 9 px, sin *popping*) y
   las mayores —cuatro veces más separadas— toman el relevo. La grilla nunca
   queda vacía.

**La parte adaptativa** es la que pediste: el espaciado se mide en píxeles
**renderizados**, no lógicos. Cuando el gobernador de resolución recorta el
target, el focal baja y la rejilla suelta detalle sola, en cualquier dispositivo,
sin una segunda perilla. Ejemplo medido: a 250 studs de altura, un target de
1080 px dibuja 230 líneas y uno de 480 px dibuja **58**. A eso se suma un sesgo
×1,5 para la clase de GPU débil. Un paso de rejilla de 0,1 studs, que antes
significaba 10 242 líneas mezcladas por frame, ahora queda acotado por el LOD sin
un tope que truncara la grilla.

### A1–A4 — el trabajo por frame que nadie lee

- **A1 + A2.** `frame_lighting` (gather de luces con culling, `sync_sky`,
  `sync_indoor`, `sync_studs`, lightgrid, lightocc, cascadas) y el **env probe**
  (raycasts en CPU) corrían **incluso en las frames que reutilizan la textura
  cacheada** de una animación de chrome. Ahora `cached_drag_tex` se decide
  primero y, si la frame va a reutilizar la textura, nada de eso se ejecuta: su
  resultado no lo lee nadie. Son exactamente las frames donde el presupuesto es
  más ajustado. `sync_view_draws` tiene la misma guarda, espejando la condición
  de `draw_world` (mismos flags, misma firma de escena, y una textura que existe
  de verdad); `terrain_dirty` queda pendiente en vez de consumirse.
- **A3.** `wire_geometry` **clonaba el registro entero** de
  WireframeHandleAdornments (cada línea, cada String) en cada frame. Ahora hay
  un contador de revisión en el registro —`AddLine`/`AddText` son estado de
  runtime que el journal no ve, así que sin él una caché congelaría los
  wireframes de un script— y la geometría se reutiliza mientras no cambien ni el
  documento ni el registro. La clave incluye el **id del documento**: dos lugares
  recién abiertos pueden compartir posición de journal.
- **A4.** La rejilla es una función pura de `(paso, vista)`, así que se cachea con
  la vista cuantizada (cámara a 1/32 stud, focal a 4 px). Un visor quieto —o uno
  donde solo se mueve el chrome— **no reconstruye nada**.

**Lo que descarté, y por qué:** cachear `frame_lighting` también en frames
frescas, keyed por firma. La superficie de entradas es ancha (sky, interior,
studs, terreno, ajustes, skybox cargado) y el beneficio es casi nulo: en reposo
el editor repinta cada 300 ms, y con la cámara en movimiento la firma cambia cada
frame, así que la caché nunca acertaría. Riesgo alto, ganancia baja: no.

### Verificación

- **11 tests nuevos** en `scene::grid_tests` y **2** en `game_view::wire_cache_tests`,
  más 2 pasos de CI con la guarda de "0 passed".
- Cada aserción se validó antes contra `target/sim_grid.py` (**21 checks, 0
  fallos**), que además mide los píxeles mezclados de la tabla de arriba.
- Contadores nuevos en el profiler: `Grid lines drawn`, `Grid rebuilds`,
  `Wireframe rebuilds`.
- Sin captura before/after en el teléfono todavía: la regla de 5 puntos de §3
  sigue pendiente, y estos números son del proxy, no del dispositivo.

---

## 8. I6 — la rampa: por qué RForge abre a 27 fps y sube recién después

El usuario comparó el **mismo lugar pesado** (pasto por defecto) en rustudio y en
RForge, mismo teléfono (Adreno 619), cámaras distintas:

| | rustudio | RForge |
|---|---|---|
| fps | 26.8 (inst 27.6, 1 % low 25.1) | **60.2** (inst 66.9, 1 % low 50.5) |
| Frame / CPU | 37.25 ms / 10.43 ms | **16.61 ms / 5.73 ms** |
| GPU | N/A (driver sin timestamps) | 13.65 ms |
| 3D Scale | 100 % (2146×677) | **50 % (1127×340)** |
| RAM | 441.4 MB | **341.5 MB** |

Y la observación que motivó este punto: *"RForge abre a 25–27 fps y sube a 60–70
cuando muevo o giro la cámara; rustudio se queda plano"*.

**No es el movimiento.** Es la rampa del gobernador, y tardaba ~21 s. El usuario
empezó a moverse durante esa rampa, así que lo vio subir "al moverse".

### La causa, medida

Con las dos capturas se ajusta el costo del lugar:
`gpu(px) = 4.93 + 22.76 ms/Mpx`, `frame = gpu + 3 ms` (present/compose),
CPU 5.73 ms constante. A 1.453 Mpx da 41 ms → 24.4 fps, que es el "abre a 25–27".
Para 60 fps hacen falta 386 000 px, o sea escala **0.514**.

Bajar de 1.0 a 0.514 en pasos de 8 % son **8 pasos**, y cada paso cuesta
45 (settle) + 32 (historia) + 20 (sobre objetivo) = **97 frames**. A 27 fps eso
son ~21 s. Simulado con el controlador real (`target/sim_ramp.py`):

| Paso | t | escala | fps |
|---|---|---|---|
| abrir | 0 s | 1.000 | 24.4 |
| 1 | 4.0 s | 0.920 | 27.8 |
| 2 | 7.5 s | 0.846 | 31.6 |
| … | … | … | … |
| 8 | **21.5 s** | **0.513** | **60.1** |

Los "65–70 de a veces" son la banda muerta: 13–17.33 ms deja quieto cualquier
cosa entre 58 y 77 fps, y con vsync apagado (Uncapped es el default en Android)
puede pasar de 60. Al girar hacia menos pasto, el costo baja y los fps suben.

### El arreglo

Dos mediciones a distinto número de píxeles **precian un píxel**, así que el
gobernador puede resolver la escala en vez de buscarla. Se ajustan dos modelos
afines y se toma la **respuesta menos agresiva** (ver `docs/MECHANICS.md`):

- el **span de GPU**, que un tope de presentación nunca recorta, menos el
  overhead no-GPU medido en el momento;
- el **intervalo de frame**, que absorbe un overhead que sí crece con los
  píxeles, pero que un tope puede aplanar en una pendiente falsa.

Cada uno se equivoca en el sentido opuesto, así que quedarse con el mayor número
de píxeles implica que ninguno puede recortar más de lo que el otro cree
necesario. Esa es toda la garantía de calidad.

| Escenario | Antes | Con I6 |
|---|---|---|
| Lugar pesado de pasto | 8 pasos, 58 fps a los **21.5 s**, escala 0.5132 | **2 pasos**, 58 fps a los **7.5 s**, escala **0.5140** |
| Lugar liviano que ya da 60 | no se toca | no se toca |
| CPU-bound (Luau/física) | no se toca | no se toca |
| Driver sin timestamps | igual | **idéntico** |
| GPU plano (los píxeles no son el costo) | pasos de 8 % | **idéntico**, 0 solves |
| Tope de presentación a 30 Hz | 0.5132 | 0.5140, 58 fps a los 8.3 s |
| Overhead proporcional a píxeles (hostil) | 0.5132 | **0.5273** (no recorta de más) |
| GPU débil, escena brutal | 13 pasos hasta 0.35 | **3 pasos** al mismo 0.35 |

Nada de esto es específico de un lugar ni del pasto: es el mismo controlador en
cualquier escena. Un visor que ya sostiene el objetivo nunca entra al estimador.

### Verificación

- `crates/rustudio-render/src/quality.rs`, módulo `tests::ramp`: **13 pruebas**
  que manejan *curvas de costo*, no tiempos constantes (una curva plana tiene
  pendiente cero y no ejercita el estimador).
- Cada aserción se validó antes contra `target/sim_i6.py`, que transcribe
  `observe()` completo — **45 checks, 0 fallos**.
- Las pruebas de calidad **existentes** se transcribieron también
  (`target/sim_i6_regress.py`): **63 aserciones, 0 fallos**, y `solves == 0` en
  todas, o sea el estimador es inerte donde no hay pendiente que medir.
- Paso de CI nuevo: *Adaptive resolution ramp unit tests*, con la guarda de
  "0 passed".
- Contador nuevo: `3D resolution solves`. En el lugar pesado debe leer 1–2, no 0.
- **Pendiente**: la captura before/after en el teléfono (regla de 5 puntos de
  §3). Estos números son del modelo ajustado a las capturas, no del dispositivo.

### Lo que deliberadamente no se hizo

- **No se tocó el pasto.** En el preset Custom (default de Android) el pasto
  está siempre en Full, y eso es lo que hace caro este lugar; reducirlo sería un
  cambio de fidelidad visible y específico de un contenido. El usuario pidió
  ajustes generales.
- **No se persistió el presupuesto aprendido entre sesiones.** El número
  aprendido es una propiedad de *esta escena*, no del dispositivo: reusarlo al
  abrir un lugar liviano lo abriría borroso, y la subida es lenta a propósito
  (~4 s por paso de 4 %), así que tardaría ~30 s en recuperar la nitidez. Con la
  rampa resuelta, volver a medir cuesta 7.5 s y siempre es correcto.

---

## 9. H — el HUD mentía, la nitidez regalada, y los tirones al cambiar de tab

Tres cosas de las capturas del 5 de diciembre (las dos son RForge ya con I6, en
dos estados distintos, no un A/B contra rustudio):

| | Paneles minimizados | Explorer + Properties |
|---|---|---|
| fps | 59.9 (1 % low 52.0) | **71.3** (1 % low 54.8) |
| Frame / CPU | 16.68 ms / 6.56 ms | 14.02 ms / 6.55 ms |
| GPU | 13.66 ms | **N/A (driver unsupported)** |
| 3D Scale | 50 % (1127×340), el suelo | 53 % (843×359) |
| RAM | 368.7 MB | **558.7 MB** |

### H1 — "driver unsupported" era falso

El mismo Adreno 619 reportaba 13.66 ms en una captura y "driver unsupported" en
la otra. **I2 apaga las queries de timestamps cuando el visor va sano** (cuestan
un segundo `queue.submit`, un readback y un `device.poll` por frame). A 71 fps no
hay decisión que tomar, así que no se arman, y el HUD leía "no hay muestra" como
"el driver no soporta". El comentario del módulo ya lo admitía.

Esto explica la intuición de *"es como que si se refrescara a veces… tal vez
depende la GPU"*: la línea de GPU aparece y desaparece según el gobernador arma o
desarma, y el promedio del HUD es sobre 120 frames, así que sobrevive ~2 s después
de desarmar. No era el hardware.

`gpu_timing::SceneTiming` separa los tres hechos —`Unsupported`, `NotRequested`,
`Pending`— y el HUD imprime `N/A (driver unsupported)`, `N/A (not measured)` o
`N/A (measuring)`. Nunca inventa un número.

### H2 — la nitidez que el visor no podía recuperar

La banda muerta es 13.0–17.33 ms, o sea **57.7 a 76.9 fps**. El disparo de subida
era `mean < 13.0 ms`, así que cualquier visor que aterrizara entre 60 y 77 fps
quedaba **congelado para siempre**: tenía margen real contra el objetivo de
60 fps pero no el suficiente para el disparo viejo. La captura 2 es exactamente
ese caso: 71.3 fps, 53 % de escala, **2.65 ms (16 %) del presupuesto sin usar**,
1.02 ms por encima del disparo.

Una tercera rama cubre esa ventana. Usa los mismos dos puntos medidos y los dos
ajustes afines de I6, pero apunta al 95 % del objetivo y se queda con el **menor**
número de píxeles de las dos respuestas (espejo de la regla de bajada). El punto
de mira queda **por debajo** de donde aterriza una bajada (`RES_TARGET_MS`), así
que las dos direcciones no pueden perseguirse.

Replay de la captura 2 (`target/sim_h2.py`):

| | Antes | Con H2 |
|---|---|---|
| Escala | 53.0 %, quieto para siempre | **62.0 %** |
| Píxeles | 302 637 | **413 505 (+36.6 %)** |
| Frame | 14.02 ms (71.3 fps) | 16.54 ms (**60.4 fps**) |
| Movimientos | 0 | 3 en ~10 s, después se queda quieto |

Sigue siendo general: no mira el contenido, sólo el costo medido.

### H5 — los tirones al cambiar de tab del header

**I6 no era la causa.** Se simuló la secuencia completa de un cambio de tab
(`target/sim_tabs.py`: el chase de altura marca `ui_anim`, `hold_size` fija el
target mientras viaja, la primera frame en calma hace el snap) con tres juegos de
alturas y comparando pre-I6 contra I6: **cero pasos del gobernador en los dos**, y
el único movimiento es de ≤2 % por `apply_budget` (I5). La hipótesis de que I6 lo
había amplificado quedó **refutada**.

Lo que sí aparece, igual en las dos versiones: **una reasignación del render
target por cada cambio de tab**. Cada tab tiene una altura natural distinta (el
doc de `layout_fx.rs` lo dice explícitamente), así que el rect del visor cambia, y
`ensure_target` recrea todas las texturas de escena y bind groups **si el tamaño
difiere aunque sea en un píxel**. `hold_size` evita la reasignación *durante* el
chase, pero la primera frame en calma la paga igual.

**H5** cuantiza la altura del **chrome** a una grilla de 16 points, redondeando
para arriba. Dos tabs cuyas filas difieren en pocos points piden la misma altura
de barra → el visor no se redimensiona → no hay reasignación. Cuesta como máximo
15 points de barra extra y **no remuestrea la imagen 3D**: el target se sigue
renderizando al tamaño exacto de su rect.

Es una mitigación, no una eliminación: dos tabs que caigan en grillas distintas
todavía pagan un snap. Para saber cuánto queda hay que capturar con el profiler
mientras se cambian de tabs — el scope `ribbon` y `Cat::Ui` ya están instrumentados
desde E1.

### H6 — el chase todavía pagaba la UI completa cada frame

**Diagnóstico (2026-12):** el rediseño del wizard no tocó este camino (sus
commits solo tocan `src/welcome.rs`, `src/display.rs`, `ti.rs`, i18n y el
CHANGELOG). El «lag de siempre» del cambio de tab venía de acá:

1. El chase de altura mueve el dock unos puntos cada frame; egui repinta la
   ventana entera cuando hay `request_repaint()`. El camino `ui_anim` dejaba
   descansar a la GPU (textura cacheada) pero **la UI entera se re-dibujaba y
   re-teselaba igualmente** — Explorer / Properties / Output, los paneles más
   caros de la ventana. El cache de paneles no podía responder porque la
   geometría cambia cada frame: la comparación del cache es igualdad exacta.
2. El origen del jank en el dispositivo era el punto 1, no la reconstrucción
   del render target: esa ya está debounced (`RESIZE_SETTLE_FRAMES` en CALM,
   3 frames después del chase) y solo ocurre una vez por cambio de tab entre
   grillas distintas (H5). Seguía siendo un hitch, no un lag.

**Fix:** los paneles docked cuya pintura y contenido no cambiaron rejuegan su
snapshot **trasladado por el delta del dock** en vez de redibujar. Se añadió
`Context::replay_ui_snapshot_offset` en `vendor/egui` (mismas shapes + los
recuadros de hit-test trasladados por el delta, clipeados al nuevo `max_rect`
del panel), y `panel_cache` lo usa cuando la geometría difiere solo por una
traslación vertical pura con el ancho sin cambios (el chase del ribbon y un
drag horizontal del separador del dock). El fallback sigue siendo el draw
normal si el ancho cambia, si el panel apunta al puntero, si el contenido
cambió (`panel_unchanged`), si hay texto en edición o si el panel está en
trance de entrada — exactamente las mismas condiciones que antes. El Properties
sigue redibujando durante el chase porque registra el tamaño del viewport como
parte de su clave de cache (valores como `AbsoluteSize` dependen de él); queda
como está a propósito.

Properties sigue siendo correcto: al terminar el chase la geometría se
congela, el snapshot se captura una vez con el tamaño nuevo y el frame
siguiente vuelve al `panel_replay` normal.

### H7 — el editor se quedaba pintando esperando trabajo de fondo

**Evidencia (Dev Log, Adreno 619 · Vulkan, build release, place de 2306
instancias):** 308 frames, `vp_render` ×281 (~91 % de los frames renderizan la
escena 3D completa), cero frames de animación de chrome en la ventana
(`panel_anim_draw` y `panel_replay_moved` no aparecen), `panel_replay` ×282 +
`panel_capture` ×9 (toda captura son los frames de calma tras un settle), y el
gobernador ya al fondo: `tier low`, `res scale pct 87`. Una sesión estática
debería pintar a ~3 fps (cadencia de 300 ms) más dos probes por segundo; el
log muestra pintura continua — el dispositivo no paraba de redibujar **full
rate** aunque no hubiera nada que mostrar.

Los brazos del gate de repaint de `finish_frame` eran tratados igual:
un brazo que se atasca (assets de la nube que no terminan de bajar, decodes
de imágenes que nunca llegan, `asset_gen != draws_asset_gen`, light bake
pendiente, sombras stale) pedía `request_repaint()` inmediato **cada frame,
para siempre**. En un teléfono eso es el 3D completo al ritmo del display y
es, con alta probabilidad, el componente constante de por qué *cualquier*
animación se siente pesada: la animación compite con un bucle ya saturado.

**Fix:** el gate se parte en *interactivos* (pointer down, play, edit audio
activo, anim editor, drags, screenshot/selftest, spinners visibles — full
rate, sin cambios) y *en espera* (`waiting_arm`: assets / decoding /
pending_images / asset_gen / lightgrid / stale_shadows — `request_repaint_after(150 ms)`, ~7 fps). Cada brazo imprime una línea única por app run en la
consola del Dev Log (`UI finish_frame awake: waiting on …`) para nombrar al
culpable en el próximo reporte, sin instrumentación pesada en el camino
normal.

**Nota:** el reporte que motivó H7 no incluía frames de chase (0 paneles
replaying moved), así que no podía validar H6; hay que reinstalar el APK de
`arena/b85e6e11-rustudio-reforge` y capturar con las pestañas visibles.

### Lo que no se hizo, y por qué

- **A5** (batches de GUI por frame) sigue pendiente, pero el punto del audit está
  partly viejo: la teselación ya está memoizada (`self.memo`, `self.cache`,
  `text_fit`, `surface_view.project_all`). Lo que se repite cada frame es la
  proyección y el `push` a `world_batches`. Para saltarlo hay que partir
  `Gui::draw` (~2200 líneas) en *interacción/layout* y *emisión de geometría*,
  porque hoy también llena `hits` y `vf_live`: saltarla entera rompería el input
  de las GUIs. Va en su propio PR, con pruebas, no improvisado acá.
- **Los +190 MB de RAM** al abrir los paneles están sin diagnosticar. Es una
  observación, no una causa; cae en C (UI) y hay que medirlo antes de tocar nada.

### Verificación

- `quality::tests::ramp`: **8 pruebas nuevas de H2** (más las 13 de I6), con
  curvas de costo, no tiempos constantes.
- `perf_overlay::`: 2 pruebas de H1 (las tres etiquetas son distintas, un número
  real siempre gana, un `NaN` no es un número).
- `layout_fx::`: 2 pruebas de H5 más la existente actualizada a la grilla.
- Simuladores: `target/sim_h2.py` **22/22**, `target/sim_regress.py` **68/68**
  (las aserciones de calidad preexistentes siguen valiendo), y 14/14 de las
  aserciones nuevas exactas de H2.
- Paso de CI nuevo: *Perf HUD & chrome height unit tests*, con la guarda de
  "0 passed" en los dos filtros.
- Contador nuevo: `3D resolution up-solves`. En el estado de la captura 2 debe
  leer ≥1; si lee 0, H2 no está disparando.

---

## 10. C — los +190 MB no eran los paneles: eran texturas especulativas del atlas

### La medición que faltaba

Las capturas post-I6 del mapa de grass (Adreno 619, Vulkan):

| | sin paneles | Explorer + Properties abiertos |
|---|---|---|
| FPS / 1 % low | 59.9 / 52.0 | 71.3 / 54.8 |
| Frame / CPU | 16.68 / 6.56 ms | 14.02 / 6.55 ms |
| 3D Scale | 50 % (1127×340) | 53 % (843×359) |
| **RAM** | **368.7 MB** | **558.7 MB (+190)** |

La hipótesis inicial eran los paneles (snapshots retenidos, caché de Properties,
`exit_fx` clonando shapes). La aritmética del atlas la descartó:

- `FontsImpl::new` arranca en `max_texture_side.at_most(16384)` × la altura para
  8 M téxeles ⇒ **8192×1024 o 16384×512 = 8 M téxeles = 32 MB en CPU + 32 MB en
  GPU desde el primer frame**, en cualquier teléfono.
- `gui_input::cache_check` llamaba a `prewarm_once` para el tamaño actual **y**
  para el doble, sin condición. El pool de egui-wgpu retiene las tres claves:

  | clave | tamaño | bytes |
  |---|---|---|
  | `mip_copy` actual | 8192×1024 + mips | 42.7 MB |
  | `font_atlas` doble | 8192×2048 | 64.0 MB |
  | `mip_copy` doble | 8192×2048 + mips | 85.3 MB |
  | **total** | | **192.0 MB** |

  Idéntico a 16384 de ancho. **192 MB ≈ los +190 observados.** Un lugar que
  nunca duplica el atlas (lo normal en un teléfono) los retenía igual, siempre.

### C3 — prewarm adaptativo (aplicado; corregido y ampliado en §21)

`mech::ATLAS_PREWARM_FILL = 0.55`. En esta primera versión, el prewarm del
**siguiente** doble se pedía a ≥ 55 % de `fill_ratio`, con `h < w` y bajo
`MAX_PREWARM_TEXELS`, y el `mip_copy` actual se preparaba siempre. **Corrección
posterior (§21):** `fill_ratio` usa la capacidad máxima y no alcanzaba ese gate;
ahora se mide el fill de filas reservadas y el mip copy actual también es por
demanda. `drop_except` se dispara en la transición (`Gui.prewarm_next`), así que
el pool especulativo se **suelta**, no sólo se deja de crear.

- Lugar que no duplica: **−149.3 MB** de pool, toda la sesión.
- Lugar que sí llena el atlas: el prewarm debe ocurrir **antes** del desborde
  (garantizado recién tras la corrección de unidades de §21) ⇒ no introduce el
  tirón que el prewarm existía para evitar.
- `prewarm::key_bytes/pool_bytes/pool_len` exponen el coste; el HUD/profiler y el
  Dev Log lo muestran. La transición se registra en el Dev Log (área Memory).

Verificado con `tools/sim_c3.py` (15/15): ambos anchos, atlas vacío, atlas al
80 %, después de un doble real, y pasado el tope de téxeles.

### C1 — `exit_fx` clonaba el paint cada frame (aplicado)

`exit_fx::tick` clonaba los shapes de cada capa Foreground **todos los frames**
para poder mostrarla cuando desapareciera. Ahora `Seen` guarda una huella por
capa: si el paint no cambió, se **reutiliza el `Vec` anterior** (moviéndolo, no
clonándolo). La huella cubre rect de recorte, geometría, colores, `blur_width`,
`angle`, `brush`, y la identidad `Arc` de galleys y meshes. Devuelve `None` para
`Shape::Callback`, `ColorMode::UV` y brushes con textura ⇒ esas capas siguen
clonando (no se puede probar igualdad).

La captura **quita entrada por entrada** lo que sigue visible (`seen.remove`),
en vez de vaciar `seen` de golpe: lo que queda es exactamente lo que desapareció,
que es lo que alimenta el fade. Vaciarlo primero dejaba el diff sin nada que
comparar y **mataba todas las animaciones de salida en silencio** — por eso el
diff es una función pura (`closed_shapes`) con tests que fijan ese contrato.
9 tests nuevos en `exit_fx::tests`: 4 de la huella y 5 del contrato
captura/diff (capa que sigue, capa que se va, drenaje parcial, capa `handled`,
y que el `Vec` se mueva y no se clone).

### Dev Log — la medición, en el teléfono (opcional, pedido)

`Settings → Dev Log` (`src/dev_log_panel.rs`, `rustudio_core::dev_log`):

- **Console**: anillo acotado (4000 entradas / 512 KiB), niveles y áreas
  (`Ui`, `Render`, `Memory`, `Luau`, `Network`, `Assets`, `Input`, `App`),
  búsqueda, pausa, limpiar. **Tocar una línea la copia**; «Copy visible».
- **Memory**: RSS y el desglose por sección — atlas CPU/GPU, **pool de prewarm**,
  targets 3D (bytes exactos por textura, `render::target_bytes`), snapshots de
  paneles (`panel_cache::snapshot_bytes`), Output log, buffer del Dev Log — con
  una fila explícita **Unattributed** para el resto del proceso. Nunca se
  presenta una estimación como medida.
- **Timings**: `bench::totals()` acumulado por sección, ordenado.
- **Device**: GPU/driver/backend, `max_texture_dimension_2d`, atlas, plataforma.
- **Copy full report** y **Share report** (Android, `android::share::share_bytes`).

El feed corre cada 250 ms siempre (no sólo con el profiler), así que el historial
ya está cuando algo falla. Las mismas filas de memoria van al `.rsprof`
(`profiler_counters`), para diagnosticar sin abrir el panel.

### C2 — pendiente de medir

`ui_floating_body` (dibujo directo, `mobile_windows.rs:1566`) vs `panel_capture`
+ `panel_replay` (snapshot, `panel_cache.rs:192`/`:166`) para paneles flotantes:
hay que medir antes de cambiar. **La medición ya está en el teléfono**: las tres
secciones existen en `bench`, así que `Settings → Dev Log → Timings` las muestra
en ms acumulados, ordenadas, con «Copy timings»; y `Memory → Panel snapshots`
(`panel_cache::snapshot_bytes`) da los bytes retenidos, que es el otro dato que
faltaba. La pestaña Timings nombra el par a comparar. Con esas dos cifras se
decide si vale la pena dibujar el cuerpo flotante directamente.

## 11. El instrumento estaba roto en Android — y C2 resultó ya estar hecho

### Lo que confirmó el teléfono (Adreno 619, Vulkan, release)

| | predicho | medido |
|---|---|---|
| `max_texture_dimension_2d` | 8192 | **8192** |
| Font atlas | 8192×1024 | **8192×1024** |
| **Atlas prewarm pool** | 42.7 MB (antes 192.0) | **42.7 MB** |
| Panel snapshots | ~0 B | **0.0 MB** |
| 3D render targets | — | 8.3 MB |

**C3 confirmado: −149.3 MB.** Y el usuario confirmó que los tirones al cambiar de
tab desaparecieron (H5).

### C2 cerrado: ya estaba hecho

```rust
// src/app.rs
Tab::Explorer if self.window.is_none() => self.ed.docked_panel(ui, *tab, Editor::explorer_ui),
Tab::Explorer                            => self.ed.explorer_ui(ui),
```

`window.is_some()` = ventana flotante ⇒ **dibujo directo**, sin snapshot. El
capture/replay es sólo para paneles **acoplados**, y `mobile_floating_windows`
está on por defecto en Android. `Panel snapshots 0.0 MB` lo confirma en el
dispositivo: el cache ni siquiera está en el camino. La hipótesis de C2 estaba
mal planteada; no hay nada que cambiar.

### Fallo 1 — Android no es `target_os = "linux"`

`platform::resident_bytes()` y `platform::low_memory()` estaban bajo
`#[cfg(target_os = "linux")]`. En Android `target_os` es **`"android"`**, así que
caían al ramal `None` / `false`. El propio crate lo sabe en `load_average`
(`all(unix, not(target_os = "android"))`). Consecuencias, todas silenciosas:

- Dev Log: **RSS 0.0 MB**, y *Unattributed* 0 por arrastre.
- `Stats.GetTotalMemoryUsageMb()` → **0 a los scripts Luau**.
- El contador de RSS del profiler → el `.rsprof` salía con RSS 0.
- `replicate_streaming.rs` → **la guardia por memoria baja nunca se activaba**.

Arreglo: `any(target_os = "linux", target_os = "android")` en ambos ramales, el
resto de las plataformas excluido en el fallback, page size con respaldo 4096 si
`sysconf` responde 0 (Bionic), y el parseo extraído a `parse_statm_rss` con tests.
Más `platform::set_low_memory_hint` / `low_memory_hint`: Android manda su propia
señal (`onTrimMemory` / `onLowMemory`, y `MemoryInfo.low`), que es autoritativa
porque `lmkd` mata bastante antes de que `MemAvailable` parezca escaso. Se
engancha en `android/memory.rs`, y se refresca una vez por segundo para que la
presión **también pueda bajar** (`onTrimMemory` sólo informa subidas).

### Fallo 2 — Timings vacío

`bench::scope` sólo acumula dentro de una ventana `--bench` o con
`RUSTUDIO_BENCH_TOTALS=1`. En una corrida normal del teléfono no se registraba
nada. Ahora `bench::set_sections_forced` lo pide el Dev Log **mientras su página
está abierta**, y se apaga solo al cerrarla (el feed de 250 ms corre siempre).
Cerrado cuesta una carga atómica relajada y ninguna lectura de reloj: el que no
está midiendo no paga nada. `totals_with_calls` añade el conteo, y la pestaña
muestra **ms/call** junto al total — «lento una vez» y «barato, cada frame» son
problemas distintos.

### Fallo 3 — Console vacío

Nada escribía al ring salvo los eventos del atlas, y el atlas no creció ni cambió
de estado. Ahora hay ganchos en los puntos por los que ya pasa todo:

| qué | dónde |
|---|---|
| Abrir place / proyecto (nombre + instancias) | `src/app.rs` |
| Cambiar de tab de place | `src/app.rs` |
| Abrir / cerrar panel (docked y flotante) | `src/app.rs`, el único choke point |
| Play / Stop | `rustudio-player/src/play.rs` |
| **Todo warning y error del Output** | `Game::push_log` + `append_play_output` |
| `onTrimMemory` / memoria baja / pasos de RSS | `src/android/memory.rs` |
| Crecimiento del atlas y prewarm on/off | `gui_input.rs` (§10) |

Info queda fuera: el Output recibe trazas por frame y sepultaría el resto.

**Repeticiones se pliegan.** Un script que falla cada frame llenaba el anillo en
un segundo y borraba justamente los eventos que lo explican. Ahora una línea
igual consecutiva incrementa `repeats` y se muestra `(x500)`, sin desalojar nada.

### Fallo 4 — dos filas sin medir, ahora medidas

- **Meshes**: `MeshPool::bytes()` suma los slabs de vértices e índices más las
  subidas pendientes. Los slabs se asignan enteros (8 + 4 MB en Android), así que
  es lo que el driver entregó, no lo que los meshes de dentro usan.
- **Luau heaps**: `Game::lua_heap_bytes()` (server + client). La nota dice que es
  0 mientras no se está jugando, en vez de dejarlo parecer un fallo.

## Orden recomendado

1. ~~**Bug de ventanas flotantes** (§1)~~ — **hecho**, mergeado en el PR #12.
2. ~~**E1 (medición)**~~ — **hecho**, mergeado en el PR #12 (§3).
3. ~~**G2 (resolución adaptativa)**~~ — **hecho**, mergeado en el PR #13 (§4).
4. ~~**H2 + G3 + G4**~~ — **hecho**, mergeado en el PR #14 (§5): suelo por
   dispositivo, perfil a 60 fps, SunRays por tier. Más el APK único de arm64.
5. ~~**I1–I5**~~ — **hecho** en esta rama (§6): la regresión de las animaciones,
   resolución primero / detalle después, y el presupuesto de píxeles aprendido.
6. ~~**G5 + A1–A4**~~ — **hecho** en esta rama (§7): la rejilla se construye para
   la cámara, y el trabajo por frame que nadie lee ya no se hace.
7. ~~**I6 (la rampa)**~~ — **hecho** en esta rama (§8): la escala se resuelve con
   dos mediciones en vez de buscarse en ocho pasos de 8 %.
8. ~~**H1 + H2 + H5**~~ — **hecho** en esta rama (§9): el HUD deja de mentir, el
   visor recupera la nitidez que regalaba entre 60 y 77 fps, y la grilla del
   chrome quita la reasignación por cambio de tab.
9. **A5** — batches de GUI por frame. Requiere partir `Gui::draw` en interacción
   y emisión de geometría (ver §9).
10. **C1 + C3 + Dev Log** — **hecho**, mergeado en el PR #19 (§10): los +190 MB eran
    texturas especulativas del atlas, no los paneles; el prewarm ahora es
    adaptativo (−149 MB en un lugar que no duplica el atlas), `exit_fx` deja de
    clonar el paint cada frame, y `Settings → Dev Log` muestra consola, memoria,
    tiempos y dispositivo con botones de copiar, en el teléfono.
10b. **C2 + el instrumento** — **hecho** en esta rama (§11): C2 resultó ya estar
    implementado (los paneles flotantes dibujan directo), y el reporte del
    teléfono destapó que Android no es `target_os = "linux"` (RSS 0, guardia de
    streaming muerta), que Timings no acumulaba fuera de `--bench`, y que la
    Console no tenía ganchos. Los cuatro arreglados.
11. **B1–B3** — escenas grandes (alta ganancia, requiere más cuidado).
12. **D1–D2** — Luau (verificación).
13. **F** — 32-bit: `docs/ANDROID-32BIT.md` §0 dice qué dispositivos quedan
    afuera (Android Go de 32 bits y hardware pre-2016) y por qué va después.

G va primero porque la medición del usuario muestra que el cuello de botella es
por píxel: A–D atacan trabajo por frame y por instancia, que no explican la
caída de 120 a 50 fps al minimizar los paneles.

Cada paso se entrega como PR independiente con sus tests y verificación de CI,
sin pérdida de calidad de preview, como siempre.

---

## 12. Las caídas al cambiar de pestaña (esta rama)

El reporte del teléfono después de #20 (Flat Place, Adreno 619, 413.5 MB RSS)
trajo cuatro cosas distintas. Esta rama las trata por separado, un commit por
tema.

### 12.1 La caída al animar la cabecera

**No faltaba el hold: llegaba un frame tarde.** `game_view.rs` ya sostenía
`last_render_target` mientras la cabecera animaba, pero leía sólo el slot
`rforge_ui_anim_current` — el frame *anterior*. Los paneles de la cinta dibujan
antes del viewport, así que en el primer frame del chase `next` ya está marcado
y `current` todavía no: ese frame renderizaba a un tamaño intermedio y
`ensure_target` rehacía **todas** las texturas de escena y sus bind groups
(~12.7 MB en el teléfono). Ahora se leen los dos slots (`ui_anim_now`), y el
hold empieza en el primer frame que se mueve.

**Y el hold sólo cubría lo que el viewport sabía que animaba.** Un resize por
teclado, rotación o arrastre de ventana seguía reconstruyendo por frame. La
decisión pasó al renderer (`settled_size`):

- mientras el cromo anima, sostiene el tamaño sin importar cuánto dure;
- si no, espera `RESIZE_SETTLE_FRAMES` (3) frames tranquilos **al mismo tamaño**
  antes de reconstruir una vez;
- un cambio de área mayor a `RESIZE_MAX_AREA_RATIO` (2×) o un cambio de MSAA
  reconstruye en el acto: una rotación nunca se estira.

La animación se conserva; la imagen se estira sub-píxel ~0.27 s y calza exacta
al asentar. `ensure_target` ahora mide y cuenta cada reconstrucción
(`r_target_rebuild`, `count: target rebuilds`), así que el próximo reporte dice
cuántas hubo en vez de dejarlo a inferencia. `last_render_target` informa lo que
se dibujó, no lo que se pidió.

Nota de lectura del reporte: **`dock_panels` (3.633 ms) contiene `viewport`
(3.416 ms)** — no es un costo independiente. Sumar ambos duplicaba el viewport.

### 12.2 Dos mentiras del Dev Log

- **`count: quality level` no son milisegundos.** Es `bench::add(nombre, valor,
  1)`: una lectura por frame. Mostrar la suma como «4452.0 ms» inventaba un costo
  de cuatro segundos. Los contadores van en su propio bloque, con su lectura
  media (`quality level  1.00 avg  x4452`), y `bench::format_total` arma la fila
  para la pantalla, el botón *Copy timings* y el reporte completo — los tres
  tienen que decir lo mismo.
- **`onTrimMemory level 20` es `UI_HIDDEN`, no presión de memoria.** El 20 se
  manda cuando la UI deja de verse (app al fondo, teclado, panel de
  notificaciones) y el 40 es `BACKGROUND`; ninguno dice nada sobre memoria
  libre. El teléfono los registró a 188 MB y 411 MB con 2825 MB disponibles y un
  umbral de 216 MB. Sin embargo ambos enganchaban `LOW_MEMORY`, que arma el
  back-off de streaming. Peor: `log_trim` llamaba `take_low_memory()` en nivel
  ≥ 20 y **tiraba la respuesta**, tragándose un aviso real que llegara junto al
  `UI_HIDDEN`; y la relectura de `MemoryInfo.low` sólo corría cuando el RSS
  cruzaba un escalón de 256 MB, así que el flag quedaba armado minutos después
  de pasada la presión. Ahora sólo engancha nivel ≥ 60 (o `MemoryInfo.low` en
  vivo), el aviso queda para `tick`, y la lectura viva se toma en **cada** vuelta
  del cadencia de un segundo que ya existía. Los avisos de ciclo de vida se
  registran como eventos, no como warnings, y se nombran.

### 12.3 Los 294.1 MB sin atribuir

El contador de píxeles sueltos sólo ve los píxeles decodificados **antes** de
subirlos; una vez subida la textura y liberada su copia en RAM, contaba cero.
El pool más grande de un lugar texturado era invisible. Cinco pools que no se
contaban en absoluto:

| Fila nueva | Qué cuenta |
| --- | --- |
| `Part textures (GPU)` | texturas subidas con sus mips, mapas de SurfaceAppearance y máscaras emisivas |
| `Material arrays (GPU)` | los arrays de albedo, surface y emission de Studio, cada capa y mip |
| `Material packs (CPU)` | previews de color y constantes retenidas en RAM |
| `Terrain & grass (GPU)` | buffers de vértices de terreno y pasto, incluido el pool reciclado |
| `Instances (GPU)` | buffers de instancias por frame y estáticas |

Los arrays de material reusan `texture_bytes` en vez de repetir la aritmética,
y ese helper tenía `Rg8Unorm` a 4 B/px: el array de emission es de 2, así que se
sobrestimaba en la mitad otra vez. Arreglado, con test.

### 12.4 Trabajo por frame que no hacía nada

- **`gpu_timing_end_frame` (0.436 ms/frame)** resolvía queries, hacía
  `device.poll` y recorría el anillo de read-back incluso cuando el frame no
  escribió ningún timestamp. Y **cada frame que reusa la textura cacheada no
  escribe ninguno**: durante la animación de la cabecera esto era overhead puro
  justo en los frames que ya venían apretados. Ahora se rastrea si se escribió un
  timestamp y cuántos read-backs están pendientes; con ambos vacíos vuelve antes
  del mutex. `last`/`encoder_start` ya están en `None` en ese estado, así que
  saltearlo es equivalente, no aproximado.
- **`plugin_tick` (0.435 ms/frame)** tomaba un lock de escritura sobre el global
  de estado del editor que leen los hilos de plugins, cada tick, para guardar
  valores que sólo cambian cuando el usuario toca la barra. Ahora sólo cuando
  difieren.

Ninguno de los dos pierde calidad: se saltea trabajo cuyo resultado nadie lee.

---

## 13. Lo que los tres reportes siguientes destaparon (esta rama)

Después de #21 el usuario confirmó que el lag al cambiar de pestaña desapareció,
y los logs lo prueban: **`target rebuilds` = 1** en los tres tests (Baseplate,
Flat Place al entrar, Flat Place tras Play), con `r_target_rebuild` de 0.791 ms
para esa única reconstrucción. Además `plugin_tick` pasó de 0.435 a **0.007
ms/call** y `frame` de 7.842 a **5.858** (−25 %).

Quedaron tres cosas.

### 13.1 `Unattributed 0.0` era una mentira nueva

En el Flat Place las filas sumaban **531.0 MB** contra un RSS de **290.7 MB**, y
`saturating_sub` lo clampaba a 0 en vez de admitir que la resta estaba mal.
**La memoria de GPU no es RSS del proceso**: un buffer Vulkan que retiene el
driver no tiene por qué estar residente acá. #21 metió filas de GPU en un libro
que resta contra RSS.

Ahora cada pool está etiquetado `Cpu` o `Gpu`. Sólo los `Cpu` cuentan contra el
RSS; la memoria de dispositivo tiene su propio total, en pantalla, en *Copy
memory breakdown* y en el reporte completo. El resto ahora es honesto — y más
grande, que es el punto: los 132.2 MB del Baseplate estaban inflados por filas de
GPU, y del lado CPU (documento, instancias, VM) casi no hay instrumentación.

### 13.2 Los 357 MB de terreno y pasto

La evicción por distancia ya existía y sí sacaba los chunks lejanos del mapa —
pero mandaba sus buffers a un pool de reciclado con tope de **32 entradas y
ningún tope de bytes**. Los buffers de terreno son chicos y los de pasto son
enormes, y comparten ese pool: 32 buffers de pasto reciclados quedaban
asignados, en ningún mapa, sin que nada los dibujara.

El presupuesto ahora es **un octavo del working set vivo** de terreno + pasto,
con piso de 1 MB (un lugar chico sigue reciclando al editar con el pincel) y
techo de 32 MB (uno enorme no puede volver a convertir el pool en fuga). La
evicción es de mayor a menor: los buffers grandes de pasto se van antes que los
chicos de terreno que una edición quiere de vuelta. Un buffer más grande que
todo el presupuesto se descarta en vez de acumularse.

Con los números del reporte (32 × 8 MB contra un working set de ~100 MB) eso
conserva **8 MB en vez de 256 MB**.

La fila única se partió en `Terrain (GPU)`, `Grass (GPU)` y `Recycled buffers
(GPU)`, así el próximo reporte dice cuál de los tres era.

### 13.3 La calidad clavada en el mínimo con 3× de margen

`quality level 1.00` y `tier low` en los 2549 frames medidos, con frames de
5.8 ms contra un objetivo de 16.667. El arranque es nivel 5: bajó a 1 y nunca
volvió a subir.

**Los dos governors del mismo archivo respondían lo contrario a la misma
pregunta.** `AdaptiveScale` mantiene `gpu_times` y `cpu_times` separados y cae a
0.0 — *no* limitado por GPU. `Automatic` hacía
`render_times.push(render_ms.unwrap_or(ms))`, así que sin muestra de GPU
`render_bound` era **incondicionalmente verdadero**.

Y `wants_gpu()` desarma las queries de timestamp justamente cuando el frame es
rápido, que es el estado normal de un teléfono sano. Entonces en el teléfono
**todos** los frames parecían limitados por GPU, cualquier pico transitorio de
CPU por encima del objetivo bajaba el nivel de detalle sin ninguna evidencia de
GPU, y cada bajada multiplicaba la espera para volver a subir (`backoff` llega a
10 ⇒ 1500 frames). Así es como un dispositivo que renderiza a 5.8 ms contra un
presupuesto de 16.7 ms quedó clavado en nivel 1.

`Automatic` usa ahora la misma regla de tres niveles que su hermano: span real
de GPU, costo CPU medido de la escena, y si no, **nada**. `render_times` conserva
el fallback al intervalo de frame para la pregunta de *subir*, donde es una cota
superior segura. La espera de recuperación queda acotada en 600 frames.

Cada puerta que puede frenar un paso se nombra ahora en el Dev Log (`q gate
history`, `cooldown`, `variance`, `not native`, `up delay`, `step gap`,
`threshold`, `chrome`, `settle`, más `q steps up` / `q steps down`), así el
próximo reporte se lee como un diagnóstico y no como una inferencia.

### 13.4 Qué mirar en el próximo reporte

1. **`quality level`** debería subir por encima de 1, y `q steps up` contar las
   subidas. Si sigue en 1, el contador `q gate …` dice exactamente qué lo frena.
2. **`Recycled buffers (GPU)`** debería quedar en unos pocos MB, no en cientos.
3. **`Unattributed`** va a ser **más grande** que antes, y es lo correcto: ahora
   mide sólo el lado CPU. Ese es el siguiente frente (documento, instancias, VM).

## 14. Por qué el viewport nunca volvía a nativo (esta rama)

Los tres reportes con el governor ya instrumentado dijeron lo mismo:

| | Baseplate | Flat grass | Flat tras Play |
|---|---|---|---|
| frame ms | 7.652 | 7.150 | 7.345 |
| quality level / tier | 1.00 / low | 1.00 / low | 1.00 / low |
| `q gate not native` | ×544 (**100 %**) | ×907 / 1049 | ×1095 / 1458 |

Con un presupuesto de 16.7 ms y un frame de 7.15 ms, el teléfono va sobrado y
aun así renderiza a la mitad de resolución. La puerta que lo frena es `not
native`: el gobernador *quiere* subir en cada frame y no llega.

### 14.1 La causa: cuanto más margen, más lenta la vuelta

`AdaptiveScale::observe` tiene dos bandas de subida. La estrecha
(`RES_UNDER_MS..RES_UP_AIM_MS`) usa `estimate_up`: dos puntos medidos a distinto
número de píxeles, una recta de costo, y un salto directo al tamaño que cabe. La
banda de **mucho margen** (`mean < RES_UNDER_MS`) — justo donde vive el teléfono —
usaba el paso ciego del 4 % cada `RES_SETTLE + RES_UNDER_FRAMES` = **195 frames**.

De 45 % a 100 % son 18 pasos: **~4100 frames, ~29 s** de frames representativos
*ininterrumpidos*. Y la ventana se reinicia con cualquier animación de la
interfaz, así que en una sesión real de un minuto nunca se completa. El solve
medido existía; estaba conectado sólo a la banda que menos lo necesitaba.

### 14.2 El arreglo

1. La banda de mucho margen usa **el mismo solve**. Con `gpu_times` poblado y dos
   puntos separados en píxeles, salta al tamaño que cabe (tope 1.25× por solve).
2. Sin medida, la espera deja de ser una constante: `under_wait(mean) =
   clamp(round(150 · mean / RES_UNDER_MS), 20, 150)`. A 7.15 ms son **82 frames**;
   cerca del techo siguen siendo 150, así que no aparece oscilación donde el
   margen es poco.
3. Contador nuevo `count: res scale pct`: el próximo reporte dice directamente en
   qué porcentaje está el viewport, sin inferirlo de `not native`.

Replay con costo afín en píxeles (1 ms fijo + 4 ms por nativo, 5.15 ms de
overhead, nativo 1 540 000 px — el modelo donde el solve es medible):

| política | frames hasta nativo | solves |
|---|---|---|
| antes (4 % cada 150) | 4086 | 0 |
| sólo espera proporcional | 3102 | 0 |
| **solve + espera** | **665** | 3 |

Llega al 100 % con 10.15 ms de frame, dentro del presupuesto. **6.1× más rápido**,
y no toca el suelo, ni el criterio de bajada, ni la calidad de la vista previa:
sólo deja de tardar 29 s en devolver los píxeles que ya sobraban.

### 14.3 El lado CPU: 267 MB sin dueño

`Unattributed` marcaba 267.5 MB en un Baseplate vacío, 325.1 MB en el Flat Place y
464.4 MB después de Play. El libro de CPU no tenía ninguna fila para el
documento, así que las instancias del propio mapa no se veían por ningún lado.

`Document::memory_bytes()` recorre el árbol una vez y separa: registros de
instancia, propiedades, *limbo*, undo/redo y journal. Cuatro filas nuevas en el
libro, más `Play DataModels`.

Dos trampas de contabilidad que el primer intento cayó y los tests ahora fijan:

* **`PropMap::iter()` devuelve también los valores compartidos de la clase.**
  Contarlos por instancia devuelve el ~1 GB que `share_properties` ahorra en un
  lugar de 180 000 instancias. Se cuenta lo que cada mapa tiene *propio*
  (`own_bytes` + `own_values`) y cada plantilla compartida **una vez**, por
  identidad de `Arc`. Las claves son `Ustr` interning: su texto es de una tabla
  global, no de la instancia.
* **El contenedor del limbo es una instancia sintética**, no contenido borrado:
  un documento del que nadie borró nada reporta 0, no un fantasma.

`play_doc_bytes()` reporta los dos DataModels extra que Play mantiene vivos (el
original guardado y el lado que el editor no muestra). Es la razón estructural
del pico 855 → 1366 MB, y ahora se ve en una fila en vez de deducirla.

El recorrido **sólo se paga con la página del Dev Log abierta**: un lugar de
100k instancias no se recorre cada 250 ms sin que nadie lo pida. Las filas quedan
en "no medido" hasta entonces, igual que los timings.

### 14.4 Qué mirar en el próximo reporte

1. **`count: res scale pct`** debería llegar a 100 y quedarse ahí; `q gate not
   native` debería caer a una fracción pequeña de los frames.
2. **`Document (instances)` + `(properties)`** deberían explicar una parte grande
   de los 267 MB. Lo que quede en `Unattributed` es el siguiente frente real.
3. **`Play DataModels`** durante Play: si son ~200 MB, el pico de 1366 MB tiene
   dueño y B1–B3 puede atacarlo con una copia bajo demanda.

## 15. El crash al llegar al nivel máximo (esta rama)

Dos cierres idénticos en el moto g85, a los ~10-15 s de moverse por el Baseplate:

```
Location: crates/rustudio-render/src/quality.rs:465:14
Message: index out of bounds: the len is 21 but the index is 21
```

### 15.1 Un off-by-one en el camino de éxito

`Automatic` tiene 21 niveles y las tablas (`TARGET_MS`, `TARGET_MS_60`,
`DRAW_DISTANCE`, `SPRITE_QUALITY`, `step_hill`) tienen **una fila por nivel**:
índices 0..20. El código hace `row = level - 1`, así que en el nivel 21 `row` es
20 y el umbral de subida leía `targets[row + 1]` = `targets[21]`.

El guardia `self.level < MAX_LEVEL` **ya existía** — estaba dentro del `if`, y el
índice se evaluaba antes, al calcular `up_threshold` en la línea anterior. Es
decir: el gobernador moría exactamente cuando el dispositivo llegaba al **tope de
calidad**.

Ningún test ni ningún reporte lo vio porque nada llegaba al tope: el gobernador
estaba clavado en nivel 1 por la rampa del margen profundo (§14). Arreglar la
recuperación dejó que un teléfono sano subiera de verdad hasta 21, y el camino de
éxito resultó tener un pánico esperando. **El bug no lo introdujo el arreglo: lo
destapó.**

### 15.2 El arreglo, y la clase de bug eliminada

1. `up_threshold` sólo se calcula si `level < MAX_LEVEL`. En el techo vale 0.0 —
   el centinela que falla seguro: un umbral inalcanzable niega la subida en vez
   de subirla con una cota inventada. Los dos lectores ya estaban detrás del
   guardia, y el orden de los contadores `q gate …` no cambia.
2. `MAX_LEVEL` y el tamaño de las tablas eran **constantes independientes**. Ahora
   `const LEVELS: usize = 21` dimensiona todas las tablas y `MAX_LEVEL` se deriva
   de él, así que agregar un nivel a una tabla sin las otras ya no compila como
   antes: falla el test de invariantes.

Seis tests nuevos: observar 600 frames en el techo; un barrido de **los 21
niveles**; el ascenso completo de 5 a 21 y 1000 frames más ahí (el replay lo pone
en el nivel 21 en el frame **2350**, y el código viejo indexaba `targets[21]` 501
veces después); el techo con la política de 60 fps, que tiene su propia tabla; la
igualdad de longitudes; y la lectura de cada fila de `Profile` (distancia,
presupuesto de partículas, MSAA, divisor de sombras, LOD, pasto, detalle) más los
bordes del clamp.

### 15.3 Lo que hay que mirar ahora

Los niveles 14–21 son territorio nuevo en este teléfono: ahí se encienden SSAO
(nivel 20+), nubes (>10), sol y profundidad de campo, y Android pasa a 2x MSAA
(19+) con sombras a resolución completa. Ya tienen topes propios para móvil en
`Profile::samples` y `shadow_tile_divisor`; no se tocaron. Si aparece otro cierre,
el reporte dirá si es una de esas rutas y no el gobernador.

## 16. El gobernador subía y nadie lo escuchaba (esta rama)

El reporte siguiente a §15 no tuvo crashes, y mostró la recuperación funcionando:
`res scale pct` **94.52 %** (antes ~45 %), `q gate not native` **×35** (antes ×907),
`q at max level` **×527**, frame **6.60 ms**. Pero también una contradicción:

```
q at max level      x527      <- el gobernador está en el nivel 21
quality level    1.00 avg     <- el renderer dibuja el nivel 1
tier low           x1602      <- el tier más bajo, siempre
```

### 16.1 Un ajuste que nadie tocó le ganaba al visible

`RenderSettings.EditQualityLevel` tiene como default de fábrica **"Level 01"**
(fidelidad a Studio; hay un test que lo fija). `apply_all` lo empujaba en cada
carga, y `quality_profile()` consulta ese override **antes** que el preset
"Graphics quality". Resultado: el viewport clavado en el nivel 1 para siempre, y
el gobernador subiendo a 21 para nada.

Ahora sólo una elección explícita overridea el preset (`edit_quality_is_explicit`:
`user_edit || valor != default`).

### 16.2 Y el preset default dejaba al gobernador inerte

`choice_default_for("quality")` era `"custom"` en **todas** las plataformas. En
Custom no hay perfil, así que el gobernador adaptativo no manejaba nada — justo
en la clase de dispositivo para la que se escribió. Ahora es `"automatic"` en
Android y GPU débil; una desktop capaz sigue en `"custom"` con control manual
completo, sin cambios.

### 16.3 Subir de a un nivel desperdiciaba el margen

Con el gobernador finalmente al mando, 16 pasos × 150 frames eran **~40 s** para
llegar al tope (replay: frame 2350). Ahora, cuando sobra **la mitad** del
presupuesto del nivel siguiente, se toma el nivel más alto que la medición
supera por ese mismo margen:

| caso | antes | ahora |
|---|---|---|
| 6.6 ms contra un piso de 17.5 ms | nivel 21 en el frame **2350** | nivel 21 en el frame **100** |
| 17.2 ms (apenas bajo el piso) | un nivel por paso | un nivel por paso (sin cambios) |

Un dispositivo marginal no califica para el salto, así que nada se pasa de largo
y tiene que retroceder. El salto va clampado al rango del perfil.

### 16.4 De qué está hecho el RSS

Las filas del documento **refutaron** la hipótesis de §14: con 71 instancias el
documento son **0.1 MB**, no los 448.2 MB de `Unattributed`. Eso es progreso: un
sospechoso grande queda descartado.

El sospechoso que queda es la propia contabilidad. El libro trata la memoria de
GPU como "no residente en este proceso", que es cierto para una placa discreta y
**puede ser falso en un SoC de memoria unificada**, donde las asignaciones del
driver se mapean en el proceso. `/proc/self/status` lo responde sin adivinar:

* `RssAnon` — el heap: estructuras Rust, Lua, píxeles decodificados.
* `RssFile` — archivos mapeados: el binario, fuentes, assets mapeados.
* `RssShmem` — memoria compartida, donde suelen caer los dma-buf del driver.

Un `shmem`/`file` grande al lado del total de GPU dice que la memoria de dispositivo
sí era residente; un `anon` grande dice que los 448 MB son realmente del lado CPU.
Se **reporta y nunca se resta**: describe el mismo RSS que el libro ya lee, así que
contarlo como pool duplicaría cada byte. Se lee sólo con la página del Dev Log
abierta.

### 16.5 Evaluación: calidad perceptual por zonas (propuesta)

La idea —bajar resolución o texturas donde el ojo no lo nota (movimiento rápido,
periferia, objetos lejanos o fuera de pantalla)— es real y se usa en juegos
modernos. En este motor hay que separarla en tres partes, porque no todas son
alcanzables hoy:

1. **Ya existe.** El LOD por tamaño en pantalla (`LOD_MIN_PX`,
   `Profile::lod_radius_pixels`), el culling de oclusión (`r_occlusion`) y la
   expulsión de pasto por distancia. No hay que reimplementarlos.
2. **Alcanzable y nuevo.** Resolución adaptativa **durante el movimiento rápido**
   de cámara, restaurada al quietarse; y residencia de texturas decidida por
   huella en pantalla y velocidad. No necesita leer píxeles: se proyecta el
   bounding del objeto a pantalla y se calcula su tamaño y su velocidad con el
   delta de cámara. Matemática de CPU, sin readback GPU→CPU (un readback por frame
   es exactamente lo que este motor evita).
3. **No alcanzable hoy.** La tasa de sombreado por zonas (VRS / fragment density
   maps) es lo que daría "resolución distinta por región de la pantalla" en una
   sola pasada. **wgpu no la expone**: sigue siendo un feature request abierto
   (gfx-rs/wgpu#10898). Sin eso, "por zonas" sólo puede hacerse por objeto, no por
   región del framebuffer. Y no es una victoria garantizada: hay reportes de VRS
   que no bajaron el costo de GPU en absoluto.

**Estimación honesta, con los números de este reporte.** En el Baseplate el
`vp_render` es 1.639 ms de un frame de 6.603 ms: la escena 3D es ~25 % del frame,
el resto es interfaz. Recortar píxeles a la mitad ahorraría del orden de **0.8 ms
(~12 %)** — y el teléfono ya va sobrado ahí, así que sería complejidad por casi
nada. Donde rinde es en una escena **limitada por píxeles**: si los fragmentos son
~70 % del span de GPU y la GPU ~80 % del frame, bajar a 85 % lineal (72 % de
píxeles) ahorra ~16 % de frame — un frame de 30 ms pasa a ~25 ms (33 → 40 fps),
**sólo mientras la cámara se mueve**. En memoria, el ahorro está acotado por las
filas de texturas (Material arrays 53.3 + Part textures 4.0 + Meshes 12.0 ≈ 70 MB);
**no toca los 261 MB de Terrain**, que es geometría y vóxeles, no texturas.

Conclusión: es un sistema nuevo y vale la pena, pero **después de B1–B3**. B1–B3 es
lo que hace que una escena grande no se arrastre, y además provee las escenas
limitadas por píxeles donde esta capa se puede medir. La pieza que sí se solapa
—selección de textura/LOD por tamaño en pantalla— entra con B1–B3.

## 17. El pico de Play era invisible (esta rama)

Siguiente captura del dispositivo, con los §16.4 y §16.1 funcionando:

* **El split de RSS funciona y da su veredicto.** `heap (anon) 319.5 MB |
  mapped files 167.8 MB | shared / dma-buf 1.4 MB`. La memoria de GPU (490 MB,
  Terrain 261 incluido) **no** está mapeada dentro del proceso por la vía de
  memoria compartida: la hipótesis de memoria unificada queda acotada — las
  filas de GPU siguen fuera del RSS. Lo que pesa es el heap anon (~286 MB sin
  contar las filas contabilizadas) más ~167 MB de archivos mapeados.
* **El pico de Play reproduce exacto**: 281 → 602 (+321 MB antes de Play) →
  933 → **1345 (+412 MB en 1.2 s)**, y al parar vuelve a 512. Misma magnitud que
  la vez anterior (+508 MB en 2.1 s). El sospechoso principal sigue siendo el
  arranque de Play con sus ~50 700 módulos CoreScript: anon, en ráfaga, y que
  colapsa al parar.
* Las filas que lo habrían confirmado — `Play DataModels` y `Luau heaps` — leían
  **0.0**: ambas sólo se alimentaban con la página del Dev Log abierta, y la
  página vive dentro de Settings, que es inalcanzable durante Play. Ceros
  rancios, no mediciones.

### 17.1 Muestreo en background durante Play

El Dev Log no puede abrirse durante Play, así que la telemetría deja de depender
de él:

* `Luau heaps` se alimenta siempre (es una consulta al allocator).
* `Play DataModels` y el split de RSS se alimentan a **1 Hz sólo durante
  Play** (el walk de los documentos extra sólo se paga ahí).
* Si la memoria salta ≥128 MB (o el heap de Luau ≥64 MB) aparece una línea
  compacta en la consola: `play: N MB resident (+K) | Luau L MB (+M) | extra
  DataModels D MB`.
* Al salir de Play se emite **una** línea de resumen con los picos de la sesión
  (`play ended: peaks ...`), que queda copiable en el reporte aunque la página
  nunca se haya abierto. Si lmkd mata el proceso en mitad de Play, las líneas
  de salto siguen en logcat/consola antes del final.

Limpieza deliberada: los picos en sí son de diagnóstico y **nunca** se usan para
decisiones adaptativas; no controlan nada, sólo miden.

## 18. Sólo las luces que la cámara puede ver (B1)

El escaneo de luces era O(todas las luces) por frame: cada luz hacía el test de
esfera contra el frustum aunque estuviera en otra habitación. El mantenimiento
ya era incremental (el contador `lt_records_rebuilt` muestra 0 en casi todos los
frames), pero el **test de visibilidad** no era incremental.

Ahora `LightCache` mantiene una **reja espacial** (`LightGrid`): celdas de
tamaño `extent/16` sobre el volumen de luces, construida al final de cualquier
gather cuyos records cambiaron (el mismo criterio por el que `records` se
reconstruye). Cada celda conserva el centro y un radio que cubre las esferas de
sus luces miembros (semidiagonal + radio máximo del miembro), así que una celda
que los planos del frustum no ven no contiene ninguna luz visible — culler
conservador por construcción (convexidad del frustum).

Lo que **no** cambia: el test de esfera por luz dentro de las celdas
visibles, el orden de salida, el sort por distancia y el tope `MAX_LIGHTS`.
Frames sin marcas pagan O(#celdas no vacías) como mucho; frames con marcas
escancan todo una vez y rehacen la reja al final. La reja nunca decide nada
que no sea visibilidad: brillo, sombras y orden se evalúan igual.

Tests: `lighting::tests::the_grid_skips_far_cells_without_changing_what_is_gathered`
(resultados idénticos full-scan vs grid), `a_moved_light_enters_and_leaves_the_visible_set`
(las marcas de posición envenenan la reja y la reconstrucción la devuelve),
`every_visible_light_survives_the_cell_cull` (barrido determinista: ningún par
visible queda fuera por culpa de una celda).

## 19. El pico de carga era invisible para la VM del editor (esta rama)

§17 dejó dos incógnitas: las filas de Luau leían **0.0** y el salto de
+384 MB ocurre **antes de Play** (96.8 s → 100.2 s, 271 → 655 MB), durante la
carga del place — cuando la VM de Play todavía no existe. Lo único que podía
poseer esa ráfaga era la VM del editor (plugin host / CoreGui), y ninguna fila
la medía.

### 19.1 Fila `Luau heaps (editor)`

* La fila nueva alimenta la VM del editor vía `edit_lua().used_memory()`, a la
  misma cadencia de 250 ms que el resto de filas (una consulta al allocator,
  siempre activa y barata como `Luau heaps`).
* Va junto a las demás filas de memoria del panel; aparece sola en el reporte.
* La fila de Play (`Luau heaps`) no cambia; sigue siendo la suma de las VMs de
  Play. La nueva fila es la del editor.

### 19.2 Probe frames: evidencia controlada en un viewport en reposo

La captura también mostró `res 50.00` congelado: el gobernador de resolución
nunca salía del suelo de 0.5. La causa era estructural: con el editor en
reposo la app duerme hasta 300 ms entre frames (`request_repaint_after(300ms)`)
y esos gaps entraban como frames "over target" —o, sin spans de GPU, se
descartaban— así que la ventana del gobernador nunca contenía un solo frame
que describiera la escena. Un frame de 300 ms mide "duerme", no "la escena
cuesta 300 ms".

Cambios:

* **Frame probe**: cuando `finish_frame` decide que el editor está en reposo,
  se arma una sonda (1 s si el gobernador aún tiene píxeles por recuperar —
  adaptive resolution on y factor < 1.0 — y 2 s en régimen permanente) y se
  pide repaint inmediato. El frame resultante **renderiza el mundo de verdad**:
  nunca texturas cacheadas ni tamaño retenido. La sonda **arma las queries de
  GPU** para su frame aunque `wants_gpu()` esté en falso (una escena barata en
  régimen permanente nunca lo dispara; sin span no hay medición honesta).
* En el muestreo siguiente, el intervalo wall-clock del probe se descarta y en
  su lugar se alimenta a `observe()` el **coste propio del frame** (el span de
  GPU; el coste CPU de la escena sólo si el driver no produjo span — la misma
  segunda evidencia que el gobernador usa con las queries desarmadas). Las
  bandas, el presupuesto de píxeles, el settle y el HISTORY aplican sin
  tocarse; la sonda es sólo una medición honesta hecha a mano.
* Los **gaps idle con span de GPU** se recastéan a ese span antes de cualquier
  veredicto. La consecuencia práctica: en reposo, un viewport cuya escena
  cuesta 4–8 ms alimenta la banda de headroom en vez de la de over-target, y
  el gobernador puede volver a nativo solo. **Sin span de GPU, un gap nunca es
  evidencia** — contrato intacto para drivers sin timestamp queries. Un gap
  cuyo span excede 500 ms se rechaza con el chequeo de rango habitual.
* Coste: ~un render de ~8 ms por segundo de reposo mientras haya una
  recuperación pendiente; 1 cada 2 s en régimen. Play no cambia (pinta a su
  propia cadencia); escenas activas (input, animaciones) tampoco: el probe
  sólo nace en la rama idle de `finish_frame`. El preview no pierde nada —
  cada probe es un frame completo con la calidad idéntica.
* Recuperación honesta: `RES_SETTLE`, el HISTORY (32) y `RES_UNDER_FRAMES`
  son contadores de frames, así que a 1 Hz la vuelta de 0.5 a 1.0 es lenta
  (decenas de minutos en el peor caso en un dispositivo de 60 Hz). Es una
  escalada lenta pero nunca fabrica evidencia ni acelera los pasos: 4 % por
  paso, los mismos límites de siempre, y cualquier interacción del usuario
  genera frames reales que aceleran el proceso.
* El probe también sirve en la dirección contraria: si la escena se carga
  mientras el editor está en reposo, el span > objetivo se comporta como
  evidencia de presión (con el mismo gate de `RES_OVER_FRAMES`).

Tests: `quality::tests::an_idle_gap_with_a_cheap_scene_is_not_evidence`
(300 ms de intervalo con span de 8 ms ya no puede empujar al gobernador a
"stalled"; fallaba antes de este cambio). El contrato previo de
`an_idle_edit_viewports_long_gaps_are_not_pressure` se conserva intacto.

### 19.3 Still-scene rule: el mundo quieto nunca devuelve calidad

La regla del recast dejaba un camino abierto: los frames a **cadencia
plena** cuyo mundo es idéntico al del frame anterior — mismo `journal_end()`,
mismo `cam.pos`, mismo `cam.forward()` — son re-mediciones del mismo cuadro,
no evidencia nueva. En un mapa estático, cualquier cosa que mantenga el
repaint vivo (el sway de pasto a 60 fps, un timer de chrome, el Dev Log a
200 ms, las nubes animadas) alimentaba a los gobernadores con frames de
~8 ms que claro que sostenían 60 fps: headroom profundo, bajo y bajo otra
vez, y el multi-step de `Automatic` (render_average × 2 ≥ umbral en cada
fila) subía del piso a nivel 18+ en segundos — encendiendo nubes (>10), el
env probe y MSAA de golpe, y tirando los fps cuando la escena pasaba el
acantilado. Después el gobernador cortaba, y al rato volvía a subir:
"me quedo quieto, la calidad sube y los fps se caen de golpe".

Cambios:

* `draw_world` calcula la firma del mundo **antes** de alimentar a los
  gobernadores y la compara con la del frame anterior
  (`Game::quality_scene_sig`). Un mundo bit-idéntico se alimenta por las
  rutas **still-scene**: `Automatic::observe_gated_static` y
  `AdaptiveScale::observe_static`. Misma semántica que el probe — pueden
  tirar la calidad *para abajo*, nunca devolverla — pero a diferencia del
  probe **sí dejan pasar el budget carry de un resize**
  (`apply_budget` al cambiar `native_px`): rotar el teléfono sobre un mapa
  quieto re-deriva la escala de la budget medida en vez de quedarse
  atrapada bajo nativo hasta que la cámara se mueva.
* Los frames reales con mundo cambiado (cámara, edición, Play) no cambian
  de ruta: suben y bajan como siempre. El contrato del multi-step y el
  `CHROME_SETTLE` no se tocan.
* El Dev Log puede nombrar al culpable: los still-scene que no mueven el
  nivel se cuentan en `q gate still scene`.

Tests: `a_still_scene_never_hands_pixels_back`,
`a_still_scene_may_still_be_pulled_down`,
`a_resize_of_a_still_scene_still_carries_the_pixel_budget`,
`a_still_scene_never_hands_detail_back`.

### 19.4 Cliff cap: la subida nunca salta una clase de feature

El cap aún dejaba un camino: con Smooth60 el `TARGET_MS_60` es plano,
`render_average * 2 >= thr` se cumple en cada fila, y la multi-subida
calculaba siempre `target = MAX_LEVEL`. Cualquier ráfaga de frames con
mundo cambiado (añadir un objeto, editar una propiedad) — con el mundo
anterior baratísimo — saltaba de nivel 5 a nivel 21 en una sola decisión,
encendiendo *a la vez* nubes (>10), el env probe (detail 2.0, un cubemap
de raycasts por frame), post-FX tier 3 con DOF y sun rays, MSAA 2x y SSAO
— y el Adreno 619 cayó del acantilado (75 ms de GPU por frame) justo tras
abrir el menú `+` del Explorer.

Cambios:

* `Profile::feature_signature` resume el set de *clases de feature* del
  nivel (sombras, bloom, dos pasos de detail, tiers de post-FX, nubes,
  MSAA, SSAO); el radio LOD, la distancia y el presupuesto de partículas
  cambian de forma continua y no son acantilados.
* `next_feature_cliff(level)` devuelve el menor nivel por encima de
  `level` donde esa firma cambia. La subida (multi-step incluido) puede
  **aterrizar en** el acantilado — la feature nueva se enciende y se
  mide en su propia ventana de HISTORY + `up_delay` — pero nunca **saltar
  por encima** de él. La recuperación sigue siendo de un nivel por
  decisión, así que un acantilado que el teléfono no puede pagar baja
  solo y se queda abajo (backoff creciente).
* Los plateaus sin cambios de feature siguen siendo saltables de golpe:
  el multi-step sigue vivo *dentro* de cada plateau.

Tests: `a_device_with_surplus_climbs_by_plateaus_never_over_a_cliff`
(sustituye a `a_device_with_surplus_takes_several_levels_at_once`),
`next_feature_cliff_walks_the_feature_boundaries`.

## 20. La capa perceptual (en progreso)

Con B1–B3 ya en main, toca la siguiente capa del roadmap: que los objetos que
la vista percibe **se muevan** no pierdan calidad cuando el resto del frame
baja, y que bajar donde el ojo no lo nota cuente como subir donde sí. §16.5 lo
llamó "por zonas (propuesta)"; ahora está en marcha y esto es el estado real.

**Lo que ya existe (no se toca):** LOD por huella en pantalla (`LOD_MIN_PX`,
`Profile::lod_radius_pixels`), culling de oclusión, expulsión de pasto por
distancia, el rebuild estático incremental (B2) y el escaneo de partes quietas.

**Lo que no existe todavía:** velocity buffers, motion vectors por objeto, VRS
/ fragment density maps (wgpu #10898 sigue abierto; en Apple no hay VRS), y
cualquier política que **decida** según movimiento. Nada de eso se inventó:
este ladrillo no cambia ni un píxel de comportamiento.

### 20.1 Primer ladrillo (esta rama): `rustudio_render::motion`

`CameraMotion` (unidades mundo/s de traslación y rad/s de giro, a partir de
poses sucesivas de la cámara — sólo matemática de CPU sobre transforms que el
render ya tiene: sin readback, sin buffers nuevos, sin sincronización):

- El primer frame no tiene base (cero); un dt ≤ 0 o entradas no-finitas dan
  cero, nunca NaN.
- Un salto > 50 m/frame o un giro > 90°/frame es un teleport/snap: se rebasea
  la base y se reporta cero, para que Play/respawn no cuenten como "movimiento".
- `MotionSample::smear_px(fov_y, viewport_h)` — cuántos píxeles barre el frame
  completo por segundo por giro de cámara (la traslación depende de la
  profundidad y es menor al importar): una órbita de 2 rad/s con fov 90° en
  1080 px desplaza todo el frame ~1080 px/s **a cualquier profundidad**. Es el
  número para detectar "el usuario está barriendo el mundo y cualquier pop es
  invisible".

Tests: `motion::tests` — línea recta (u/s), giro de 90° en 0.5 s (rad/s),
estática (cero), dt = 0 (cero, no NaN), poses NaN (cero), teleport (cero y
rebase), `smear_px` contra un caso conocido y entradas degeneradas.

Sin wiring todavía a propósito: el primer cableado debe poder verificarse en
device, y las políticas que siguen (en orden) son:

1. **Telemetría observe-only** — contador en el Dev Log con la velocidad
   angular de cámara (rad/s o smear px/s). Sin decisiones. Sirve para saber
   cuánto del tiempo de uso real hay cámara en movimiento — condición de que
   el resto valga algo.
2. **Escalado de settle por movimiento** — cuando el smear supera un umbral
   sostenido, la secuencia de cortes de resolución se comporta como el caso
   I7 severo (el error bajo movimiento se nota menos); restore inmediato al
   quietarse. Es el mismo `RES_SETTLE_SEVERE` de §los cortes de esta rama,
   activado por señal de cámara en vez de sólo por promedio.
3. **Sin expulsión / sin re-agregar durante movimiento** — no soltar pasto ni
   props pequeños cerca de la trayectoria mientras la cámara vuela, y no
   reponer detalle hasta que el movimiento cese (el pop ocurre igual de
   visible con movimiento).
4. **Residencia de texturas por huella × velocidad** — presupuestar las
   ~70 MB de texturas de partes por huella en pantalla y velocidad aparente;
   las texturas frías lejanas/dadas por estáticas se expulsan primero. Sólo si
   1–3 demuestran valor en device.
5. **VRS por región** — no: wgpu #10898 abierto y en Apple no existe; por
   objeto sí es camino (LOD por velocidad aparente), por región no.

Reglas para todos: CPU-only, cero readbacks, los picos de movimiento nunca
*suben* calidad (sólo permiten bajar/quedarse), y nada se decide sin
telemetría previa en el teléfono. Los números de las políticas (umbral de
earm, duración del restore) se fijan con el Dev Log de §20.1 en mano, no a
ojo.

### 20.2 Verificación

El Dev Log y el reporte actual son la base: ver `docs/DEVICE_VERIFICATION.md`
(sección "La capa perceptual"). Nada de este ladrillo se observa en device —
córralo, orbite, y confirmá que no hay regresión.

---

## 7. La regresión volvió — esta vez eran las marcas que faltaban

Después de la ronda del §6, el dip regresó “al cambiar de tabs (Avatar–UI) o al
animar abrir/cerrar Explorer/Properties”. La causa ya no estaba en los
gobernadores ni en los governors de tile/bloom: estaba en el **contrato de
`ui_anim`**.

El viewport reutiliza la textura de escena cacheada cuando el frame está
animando chrome (`ui_anim_now`) **y** la escena no cambió (firma
`(journal, cámara)` igual). Ese contrato existe desde el §6, pero solo lo
cumplían los caminos que llamaban a `motion::mark_ui_anim` a mano: el chase de
altura del ribbon, la entrada/salida de paneles (`panel_fx`), las listas
(`list_fx`), el swap de contenido del ribbon y el `use` explícito de
`bool_eased`… y ahí estaba el hueco:

**Todas las animaciones construidas sobre `motion::{hover, press, flip,
presence, spring_presence, spring_value}` no marcaban nada.** Cada una de esas
funciones es un `animate_bool_with_time_and_easing` de egui que pide repaint
mientras viaja — o sea, cada frame de un hover, un press, el pill activo de
cualquier botón y el "pop" del tab se repaintaba… y como `ui_anim_now` era
falso, el viewport **re-renderizaba el mundo entero en cada uno de esos
frames**. Un switch de tab dispara a la vez el pill deslizante, el pop del
tab, la fade del row y un puñado de hovers: decenas de frames seguidos con el
full 3D + lighting gather + GPU upload, que es exactamente el "cayó a 11 fps
al cambiar de pestaña".

**Arreglo (esta rama):** `bool_eased` marca `mark_ui_anim` siempre que la
evaluación quede fuera del polo de reposo (`eased != 1.0` con target on,
`eased != 0.0` con target off — los tres easings usados son exactamente 0/1
solo en reposo). `motion::value` (el pill del ribbon vía
`animate_value_with_time`) hace lo propio cuando `v != target`. Cubre además,
gratis, cualquier animación futura construida sobre esos dos primitivos.

Los toggles de panel ya marcaban (app.rs `panel_requests`, el frame del click)
y las entradas/salidas de `panel_fx` también, así que el camino de
Explorer/Properties queda cubierto por el mismo contrato; la cobertura
0→1 del hover/press era lo que faltaba.

Nada nuevo se repinta: egui ya pedía el repaint durante el viaje; la marca
solo le dice al viewport "no es evidencia, reusa tu caché". En Play nunca se
reusa (is_playing inhibe el camino), y un frame con escena cambiada corta
por la firma `ui_anim_sig`.

Pendiente de device: medir el 1% low con el preset del usuario (si sigue
cayendo, el overlay lo dirá — hay que mirar `Frame` vs `CPU` en la caída: CPU
alto = chrome; CPU bajo y frame alto = GPU/driver o governor).

---

## 21. Adreno 619: cadencia sin freno, Settings opaco y el segundo ajuste del atlas

### Diagnóstico del reporte de 119,97 s

El reporte Android aarch64 / Adreno 619 Vulkan (2314 instancias) tomó una
ventana de ~31,3 s con Dev Log abierto: `frame x1501`, `viewport x1502`,
`vp_render x1340` y `vp_scene_reuse x162`. El coste por llamada incluía
`dock_panels 4,094 ms`, `viewport 3,728 ms`, `vp_render 2,673 ms` y
`studio_settings 1,119 ms`. RSS llegó a **385,6 MB** (`heap anon 210,3`,
`mapped files 173,6`, `shared/dma 1,4`), con 119,5 MB atribuidos a GPU. Un RSS
alto aislado no demuestra una fuga; hace falta la serie temporal y ciclos
Play→Stop.

La auditoría descartó como loops idle permanentes la cámara (`advance_view`),
el fade del joystick y el Heartbeat de plugins sin listeners. `plugin_ui_sync`
además está gobernado por revisiones y no reconstruye el DOM en cada tick.
`crates/rustudio-render/src/render_thread.rs` no está declarado en
`rustudio-render/src/lib.rs`: su llamada a un inexistente
`prewarm::set_before_paint` pertenece a un archivo huérfano, no al binario que
compila CI.

Quedaron tres mecanismos directos:

1. **Android no ejecutaba `NativeLoop`.** Escritorio entra por
   `native_loop::run`; `src/android/mod.rs` llamaba a `eframe::run_native`.
   Por tanto el pacing por deadlines de `Editor frame limit` no existía en la
   Activity. A la vez, el default móvil era `fps = Unlimited` y
   `present = novsync` (`AutoNoVsync`: Immediate→Mailbox→Fifo). En una GPU
   móvil esto permite trabajo sostenido por encima del refresh y explica de
   forma plausible «empieza bien y luego baja» por throttling; la temperatura
   y la frecuencia sostenida aún deben medirse en el teléfono.
2. **Un timer `request_repaint_after(16 ms)` no garantiza 16 ms de espera.**
   `egui::ContextImpl::request_repaint_after` hace
   `delay.saturating_sub(predicted_dt)`. A ~60 Hz queda en cero y el siguiente
   pass cuenta como inmediato. El timer de grass usaba
   `terrain_grass_built`, que incluye chunks intentados aunque su geometría
   esté vacía; por eso `Grass (GPU) = 0` no impedía la cadena. Además,
   Settings deja de marcar `ui_anim` tras 1,15 s aunque su página sea opaca,
   y los probes seguían pidiendo renders que nadie veía.
3. **El atlas reservaba el peor caso antes de conocer la demanda.** Tras C3 ya
   no se precalentaba el siguiente doble hasta 55 % de fill, pero el inicio
   seguía siendo 8192×1024 (**32 MiB CPU + 32 MiB GPU**) y se precalentaba la
   copia mip actual (**42,7 MiB GPU**) incluso sin world GUI. El viejo
   comentario sobre relayout estaba desactualizado: los galleys guardan UV en
   texels, `Tessellator` normaliza con la altura actual, `gui_input` reescala
   meshes retenidos y `egui-wgpu` copia las filas GPU existentes. Además, el
   gate de C3 leía `fill_ratio` sobre la **capacidad máxima** (`width` filas):
   mientras `height < width`, esa razón no puede llegar a 55 % (como máximo se
   aproxima a 50 % antes de duplicar), así que no anticipaba el crecimiento.

### Cambios aplicados

- **Scheduler compartido y default móvil seguro.** Android ahora entra por
  `native_loop::run`, con `AndroidApp` en el builder, forwarding de
  `save`/suspend y sin ticks hidden mientras la Activity está en background.
  El default Android es **60 FPS**; desktop sigue Unlimited. Unlimited y
  90/120/… siguen disponibles como elección explícita. El scheduler mueve el
  `UserEvent::RequestRepaint.when` al grid; no duerme el hilo de input y no
  retrasa el primer frame. ADPF recibe el período efectivo (el más lento entre
  cap y panel) y retargeta la sesión si cambia.
- **Oclusión independiente de motion.** Una Settings completamente opaca
  publica `rforge_viewport_occluded`. En Edit, con una textura previa válida,
  se reutiliza esa textura, se inhiben probes y timestamps, se rompe la
  ventana de muestreo y no se alimenta el governor con tiempo oculto. El fade
  translúcido de entrada/salida y Play no se ocultan. No se reutiliza
  `ui_anim`, así que desactivar motion no desactiva la oclusión.
- **Grass condicionado a geometría real.** El repaint de sway consulta
  `Renderer::has_terrain_grass_geometry` (los chunks vacíos no están en el mapa
  GPU) y se suprime bajo oclusión. El pacing real pertenece al scheduler, no a
  la falsa precisión de «16 ms» de egui.
- **Atlas de 128 filas y prewarm por demanda.** 8192×128 = 1M texels =
  **4 MiB** por copia RGBA (16384×128 = 8 MiB en desktop). Crece verticalmente
  en potencias de dos; C3 conserva su umbral de 55 %, ahora medido con
  `font_atlas_allocated_fill_ratio` (filas usadas / filas reservadas). El
  siguiente atlas de fuentes se prepara para editor+juego, pero la copia mip
  actual/siguiente solo se prepara si la proyección produjo un batch visible
  con `TextureId::default()`: incluye caches reutilizados y excluye roots fuera
  de vista, `AlwaysOnTop` y batches de imágenes nativas.
- **Ciclo de vida del pool.** Cada trabajo tiene `(Key, serial)`. `drop_except`
  invalida generaciones `ready` y `making`; una terminación tardía se descarta
  en el drop thread y no bloquea una generación nueva. Las claves excluidas
  salen también de `served`, de modo que `prewarm_once` funciona tras un reset;
  `world_gui` llama `forget_served` si expulsa una copia del atlas por TTL o
  presupuesto. Los trabajos cancelados siguen contando en `pool_bytes` hasta que su worker
  termina, porque su asignación GPU todavía existe durante ese intervalo.
- **Telemetría que no mezcla unidades.** El Dev Log agrega 10 s de causas
  mediante `with_repaint_causes()` (archivo:línea/motivo, requests, passes
  inmediatos), leyendo el slice bajo el read lock sin clonar un `Vec` por pass
  y sin tocar el callback único de eframe. Los `count:` son gauges con media;
  `event:` imprime ocurrencias totales. `vp_scene_render` y `vp_scene_reuse`
  registran 1/0, y el nivel del governor publica el rango real `0..=21`, no
  `min(3)`.

### Aritmética esperada (no confundir con RSS medido)

`python3 tools/sim_c3.py` pasa **19/19**. En un atlas de 8192 de ancho:

| Estado | Atlas CPU | Atlas GPU + pool frío |
|---|---:|---:|
| Anterior (8M, C3, mip actual incondicional) | 32,0 MiB | 74,7 MiB |
| Nuevo, sin world GUI visible (128 filas) | **4,0 MiB** | **4,0 MiB** |
| Nuevo, con world GUI visible y atlas frío | **4,0 MiB** | **9,3 MiB** |

Son −28,0 MiB de la copia CPU y −70,7 MiB de atlas+pool GPU sin world GUI, o
−65,3 MiB GPU si existe demanda de mip copy. Si los glyphs realmente ocupan
más de 128 filas, el atlas crecerá al tamaño necesario: el ahorro definitivo se
lee en `Device → Font atlas` y `Memory → Atlas prewarm pool`, no se presume.

### A/B físico pendiente

1. **Pacing/temperatura, mismo APK y mismo lugar/cámara:** alternar períodos de
   10 min con `Editor frame limit = 60` y `Unlimited`, partiendo de equipo
   frío y repitiendo con orden invertido para separar deriva térmica. El cambio
   no exige reiniciar. Registrar FPS/1 % low, `frame`, `vp_render`,
   `loop_sleep_deadline`, temperatura (`dumpsys thermalservice` / batería) y,
   si el dispositivo lo expone, frecuencia/throttling Adreno. No comparar con
   FPS de llvmpipe.
2. **Oclusión:** con Settings ya opaco y sin cambiar el documento, comprobar
   que `vp_scene_reuse` se acerca a 1,00, `vp_scene_render` a 0,00 y no crecen
   `vp_render`/env probes. Al cerrar, el primer frame visible nuevo debe
   re-renderizar si cambió la firma. La nueva tabla de repaint causes decide el
   siguiente emisor dominante a partir de datos.
3. **Memoria y lifecycle:** medir atlas/pool al abrir un lugar sin world GUI y
   al mostrar uno; forzar crecimiento de atlas y comprobar texto/glyphs; hacer
   ≥20 ciclos Play→Stop y comparar series tras estabilizar, no un único RSS.
   Verificar también suspender/reanudar Activity, cambio 60↔Unlimited y
   rotación/teclado.

---

## 22. Cadencia activa real y pico de CoreScripts en Android

### Qué medía —y qué no medía— el reporte físico posterior

La captura con **26,8 FPS** (instantáneo 11,7, 1 % low 11,5, frame 37,32 ms,
CPU 7,54 ms, GPU 11,40 ms) no era una medida pura de animación. `finish_frame`
aceptaba todo `dt < 250 ms`, incluidos ticks de plugins a 100 ms y probes;
además el primer frame tras dormir traía la espera en su `dt`. El stutter
visible seguía siendo un síntoma válido, pero ese número no podía atribuirlo a
Header/tabs/ventanas ni al viewport 3D.

Tampoco la cifra `Unattributed 452,6 MB` era toda heap anónima del allocator:
de los 514,9 MB de RSS del reporte, **179,1 MB eran `RssFile`**, 334,4 MB
`RssAnon` y 1,4 MB shared/dma-buf. Con ~62,3 MB de filas CPU conocidas, la
parte anónima aún no atribuida era aproximadamente **272 MB**. La secuencia
166 → 250 → 550 MB cruzó carga/CoreScripts y un Play detenido a los 5,48 s;
un salto durante startup y un RSS alto tras Stop no prueban por sí solos una
fuga continua.

### Defectos concretos corregidos

1. **Un boundary de profiler duplicado al unificar `NativeLoop`.** Android
   empezó a marcar `NATIVE_FRAMES`, pero `app.rs` conservaba el viejo
   `cfg(android) native_frames = false`. Con captura activa llamaba dos veces
   por display frame a `profiler::frame(Render)`, cuyo contrato exige una.
   Ahora ambos loops nativos dejan el boundary al scheduler; offscreen lo sigue
   marcando en `app.rs`. Con el profiler inactivo el viejo error salía temprano
   por un atomic, así que no se presenta como causa única de los 26,8 FPS.
2. **Recuperación de fase que acortaba el frame siguiente.** La grilla de
   mailbox de desktop conserva fase tras un wakeup moderadamente tardío. En
   Android (`AutoNoVsync`, sin fase de compositor que recuperar), un inicio a
   20 ms con período 16,67 ms dejaba el siguiente a ~13,33 ms: alternancia
   largo/corto aun con media cercana a 60. Android ahora reancla desde todo
   inicio tardío; desktop conserva su política. Caps explícitos y Unlimited no
   cambian. `android_pace_period` y `android_pace_reanchor` quedan en Timings.
3. **Busy-spin sub-milisegundo del looper.** `android-activity 0.6.1` convierte
   el timeout con `as_millis() as i32`. Tras despertar antes del `WaitUntil`,
   winit emitía `WaitCancelled` y el resto `<1 ms` se volvía polls con timeout
   cero. El backend Android de winit duerme ahora sólo ese resto positivo y
   hace el poll final no bloqueante. No se redondean 60/90/120 Hz a milisegundos
   enteros (lo que recortaría 120 Hz a ~111 FPS y 90 Hz a ~83 FPS).
4. **Dos árboles de CoreScripts en un Play frío sin beneficio de cache.**
   Android ya borraba `PATCH_CACHE` tras instalar y en Stop, pero llamaba a
   `install_cached`: decodificaba ~49.000 módulos y clonaba todo el árbol antes
   de soltar el original (estimado en el propio código en 80–120 MB). Android
   ahora hace `read` + `install`, que transfiere los subárboles conservando los
   `Ref` que indexan bytecode; desktop conserva `install_cached` y su hit
   caliente. El ahorro de pico debe medirse, no darse por descontado.
5. **Stop asíncrono invisible para `PLAY_TELEM`.** Un Stop durante
   `PendingPlayStart` dejaba `play = None` y no producía muestras ni resumen.
   El probe atómico de heaps nace con el worker y es el mismo en
   `PendingPlayStart` y `ThreadedPlay` (antes se reemplazaba por cero al hacer
   el handoff). El sampler cubre desde el clic y etiqueta `play starting:`.
6. **Purga antes de soltar todos los owners.** `stop_play` llamaba a
   `mallopt(M_PURGE)` mientras el `Game` y el `GameHost` del worker todavía
   existían e ignoraba el retorno. Al salir el worker ahora hace
   `game.stop_play`, destruye host/Game/cola y ejecuta en background
   `trim_deep`: `M_PURGE_ALL` (-104) en API 34+, con fallback comprobado a
   `M_PURGE` (-101). La purga normal de UI/carga conserva el camino barato.
   `play worker released` informa RSS/anon en Stop → drop → purge, opción,
   retorno, API y duración. `mallopt` despacha bajo el lock del allocator; no se
   afirma que sea thread-unsafe.
7. **Cadencia activa honesta y una fila nativa más.** El HUD sólo registra
   Play/startup, input o motion marcado. Al terminar una ráfaga escribe `HUD
   active cadence` con n, media, p50, p99 y peor frame; en reposo muestra
   `idle`, no cifras viejas como actuales. `Bytecode cache` expone su contador
   O(1) de payloads (cap 32 MiB en Android), fuera de `lua.used_memory()`, sin
   borrar el cache caliente en cada Stop.

### Protocolo de aceptación física (pendiente en dispositivo)

Comparar contra **`2ef0b6a`** con el mismo lugar y cámara:

1. Abrir/cerrar Header y cambiar tabs del ribbon ≥20 veces; arrastrar y abrir
   ventanas móviles. Recoger varias líneas `HUD active cadence`: la cadencia
   efectiva debe corresponder al cap, sin la vieja contaminación de 100 ms y
   sin la alternancia sistemática largo/corto tras overrun. Revisar
   `android_pace_period`/`android_pace_reanchor`, no sólo el FPS instantáneo.
2. Hacer un Play frío y detenerlo a ~5 s (durante startup), luego otro ya
   iniciado. Esperar `play worker released` antes de leer RSS. Comprobar
   muestras/resumen de `PLAY_TELEM`, `mallopt(...) = 1` y cuánto baja en
   **drop** frente a **purge**. En API 28–33 debe aparecer `-101`; en API 34+,
   `-104` o el fallback explícito.
3. Repetir ≥20 ciclos Play→Stop y comparar mesetas tras estabilizar, `RssAnon`,
   `RssFile`, Luau editor/Play y `Bytecode cache`. Si el RSS no baja con
   `mallopt = 1`, seguir owners/caches vivos; no atribuirlo automáticamente a
   Scudo ni sumar memoria GPU a RSS.

## 23. Bypass de input en el cap de 60 FPS y atribución de stalls reales

### Lo que mostró el teléfono después de §22

La build `8e75722` funcionó en memoria (Stop→drop→purge bajó RSS de 593,7 a
567,9 MB y anon de 415,3 a 389,5 MB), pero **no eliminó el lag físico**. En el
mismo Adreno 619 / API 36, con Intelligent y cap de 60 FPS:

- `android_pace_period=16,667 ms ×554`, pero hubo ventanas con p50 de
  **14,4–14,9 ms**, una de **9,25 ms** y frames aislados de **8,27–11,73 ms**.
- Aparecieron stalls de **148–361 ms** antes/después de Play pese a
  `frame=3,492 ms` y `native_redraw=8,210 ms` de media.
- `native_redraw − frame ≈ 4,72 ms` localizaba tiempo fuera de `app.frame`, pero
  no distinguía tessellation, uploads, acquire, submit o present.
- La ventana de Timings tenía Dev Log abierto (`vp_scene_reuse=1 ×554`,
  `vp_scene_render=0`, `gpu timing idle skips=554`): medía chrome y textura de
  viewport reutilizada, **no el coste 3D de Play**.
- Repaint Attribution contó `tooltip.rs:262 ×57.321` en 9 s. El guard de egui
  evitaba enviar cada deadline redundante al proxy, pero cada widget seguía
  haciendo write-lock y push de causa; era ruido/trabajo redundante, no prueba
  de la causa de los stalls de 300 ms.

### Causa de cadencia confirmada en código

`NativeLoop::user_event` sujetaba `UserEvent::RequestRepaint` al floor del cap,
pero eframe convierte un evento de ventana con `event_response.repaint` en
`EventResult::RepaintNext(window_id)`. `run.rs` guarda `Instant::now()` en
`windows_next_repaint_times`; `check_redraw_requests` lo extrae y llama
`window.request_redraw()`. El `RedrawRequested` resultante entraba directo por
`NativeLoop::window_event`, actualizaba `pace_next = now + period` y permitía
que input de alta frecuencia adelantara y reanclara cada frame.

`check_redraw_requests` elimina el deadline vencido del mailbox al pedir el
redraw (`retain(... false)`). Por tanto Android puede coalescer ese redraw sin
dejar un timer vencido dentro de eframe:

1. El evento de input se entrega a eframe inmediatamente; no se descarta ni se
   duplica. Sólo se retiene el `RedrawRequested` anterior a `pace_next`.
2. Varios redraws tempranos comparten **el deadline ya existente**; ninguno lo
   empuja hacia adelante. Se contabilizan como `event: pace input coalesced`.
3. `about_to_wait` restaura `ControlFlow::WaitUntil(pace_next)` después de
   eframe. Si al vencer no llegó otro redraw, inyecta exactamente uno
   (`event: pace input injected`), conservando el redraw final aunque el dedo
   se haya detenido. Resize/exposure usan el mismo camino sin perderse.
4. El primer frame y **Unlimited** no tienen floor y siguen inmediatos. Desktop
   conserva su ruta inmediata de input/resize. La política Android de §22 se
   mantiene: tras un overrun real espera un periodo completo, porque recuperar
   fase sin compositor volvería a alternar 20 ms / 13,33 ms.

### Tooltip: timer sólo para el widget que lo necesita

`Tooltip::should_show_tooltip` comprobaba `time_since_last_scroll` antes de los
fast-outs de hover. Durante un fling, todos los widgets con tooltip del panel
pedían el mismo repaint. Ahora un widget cerrado y no hovered sale antes de
programar timers; un tooltip interactivo ya abierto conserva sus comprobaciones
(puntero sobre el área o yendo hacia ella), y el widget hovered conserva su
timer. El fling mantiene su propio repaint en `touch_input.rs`.

### Intelligent: knobs guardados ≠ perfil efectivo

La cabecera antigua mezclaba `detail=high ssao=on bloom=on shadows=full` con
`governor level=5`. `GameView::quality_profile()` sí selecciona el `Profile` del
governor para `quality=automatic`; en Android, nivel 5 implica detalle 0, MSAA
1, SSAO off, bloom off y divisor 4 de shadow tiles. No se bajó ciegas una tabla
que ya estaba en nivel bajo. El reporte ahora dice `saved knobs:` y
`effective governor level=` para no volver a confundirlos. Los demás presets
fijos y sus knobs explícitos no cambian.

### Desglose de stalls sin ocultar el viewport 3D

`egui-wgpu` publica `PaintTimings` mediante un callback y un guard con `Drop`,
de modo que también se informa un early-return tras acquire fallido. En Timings
aparecen `egui_paint_prepare`, `egui_surface_acquire`, `egui_encode`,
`egui_queue_submit`, `egui_present`, `egui_paint_total` y `eframe_other`.

En Android los picos ≥50 ms quedan en el log aunque Dev Log esté cerrado (con
presupuestos de una línea de detalle y una de breakdown cada 250 ms), así se
puede jugar con el viewport libre y copiar el reporte después:

- `frame breakdown (work|cadence|work+cadence)`: `cadence` es inicio→inicio;
  `redraw` es trabajo del redraw aceptado; `gap` es fin anterior→inicio actual
  (espera de evento/scheduler, no CPU); `ui` incluye editor y trabajo 3D de la
  pass; `encode/submit/present` son el painter egui/wgpu; `eframe_other` cubre
  input/logic de eframe, tessellation, platform output y viewports.
- `cadence` sólo conecta dos frames que esperaban salida continua (Play o Dev
  Log abierto), para no llamar stall al sueño idle anterior a Play/Dev Log.
  `work` también captura el primer Play y el Stop aislado.
- `section spike: nombre=... thread=...` identifica un scope ≥50 ms, incluidos
  workers; `frame stage spike: fase=...` cubre huecos entre boundaries del
  watchdog incluso fuera de Play.

### Validación y aceptación física pendiente

Hay tests unitarios para el floor de redraw directo, Unlimited/primer frame,
rate-limit y el caso de 64 tooltips durante scroll (0 requests sin hover, 1 en
el widget hovered); CI los ejecuta con guards contra filtros de cero tests.
Esto valida el contrato, **no demuestra por sí solo que el lag físico desapareció**.

Con el APK arm64 de esta iteración y el mismo lugar/cámara:

1. Mantener **Intelligent + 60 FPS**, Dev Log **cerrado**. Hacer scroll/fling en
   Settings, luego Play con WASD/cámara durante 30 s y Stop. Abrir Dev Log al
   final y usar **Copy full report**.
2. Comparar `HUD active cadence`: bajo carga dentro de presupuesto el p50 debe
   acercarse a 16,67 ms y desaparecer las ventanas sostenidas de 9–15 ms. Los
   contadores `pace input coalesced/injected` se ven al abrir Timings.
3. Revisar las líneas `frame breakdown`, `section spike` y `frame stage spike`
   alrededor de los picos. Sólo después de ver qué campo concentra los
   148–361 ms se debe cambiar acquire/present, una fase de UI o un worker.
4. Hacer una pasada corta con **Unlimited** y otra con un preset fijo para
   comprobar que Unlimited sigue sin cap y que los otros perfiles no cambian de
   calidad. La pantalla `Logged in` queda fuera de esta iteración, como se pidió.

---

## 24. Telemetría de movimiento de cámara y sombras de luces por slot (esta rama)

Dos piezas independientes, ambas sin tocar gobernadores ni presets: los
controladores de calidad (`Automatic`, `AdaptiveScale`) y la división
presets↔avanzados quedan bit a bit como estaban.

### 24.1 Telemetría de la cámara (§20.1, paso 1 — observe-only)

El primer ladrillo de la capa perceptual estaba escrito (`rustudio_render::motion`)
sin cablear: `CameraMotion` no se alimentaba de ninguna parte. Ahora
`draw_world` lo observa una vez por frame con la pose de la cámara y el
`dt` del input, y publica cuatro gauges (`count:`, media como el resto):

| gauge | qué dice |
|---|---|
| `count: cam orbit rad/s` | velocidad angular de la cámara (rad/s) |
| `count: cam drift studs/s` | traslación por segundo |
| `count: cam smear px/s` | barrido del frame completo (`MotionSample::smear_px`, con el fov y la altura en píxeles del viewport) |
| `count: cam moving` | share de frames con movimiento real (0/1 con media) |

Es **observe-only**: nada decide nada con estos números. Son exactamente lo
que §20.1 pedía antes de escribir las políticas 2–3 (escalado de settle por
movimiento, no expulsar pasto durante el barrido): los umbrales se fijan con
estos gauges en el teléfono, no a ojo. Los teleports/respawns rebasean
(`CameraMotion` ya los trataba) y un frame sin `dt` da cero, no NaN.

Coste: cuatro `bench::add` que vuelven tras una carga atómica cuando el Dev
Log no está midiendo. Tests: `game_view::motion_telemetry_tests` (4) — quieto
da cero, orbitar da rad/s y smear, caminar da drift, un salto de 200 studs no
es movimiento. Paso de CI nuevo con guarda de "0 passed".

### 24.2 Sombras de luces locales: el atlas se redibuja por slot

**El costo.** El atlas EVSM de sombras de luces locales (2048², hasta 42
luces × 6 caras) se redibujaba **entero** — clear de todo el atlas + todas
las caras de todas las luces + los `Vec` de batches por cara — cada vez que
*cualquiera* cambiaba: una luz que se mueve parpadea con un script, se
arrastra, o cambia su color. En una escena con varias luces sombreadas, una
animación de luces pagaba el atlas completo por frame.

**El arreglo.** La clave única se parte en dos (la decisión es lógica pura,
`plan_lshadow`):

- `full_key` — **casters** (género del escena estático + dinámicos): sigue
  siendo todo-o-nada: una parte movida puede caer en cualquier cara.
- `slot_keys[42]` — qué luz (sus campos: posición, rango, color, dirección,
  superficie) ocupa cada slot. Un slot solo se redibuja cuando **su** luz
  cambió: las otras celdas siguen conteniendo exactamente lo que su clave
  describe.

Las celdas de un slot que se redibuja solo se limpian antes con
`queue.write_texture` (seis celdas de 128², <1 MB) — el clear que antes
hacía el `LoadOp::Clear` del atlas completo para todo el mundo. Un slot
vaciado **conserva sus celdas y su clave**: nada más las toca hasta un
redraw completo, así que la misma luz volviendo con los mismos parámetros no
paga nada (y si el redraw completo las barrió, su clave quedó en 0 y al
volver sí se redibuja — hay test para los dos caminos).

Equivalencia de salida: un redraw completo es idéntico al de antes; un
redraw por slot repinta exactamente las celdas cuyo contenido cambió, con el
mismo clear que esas celdas recibían antes. Lo que la GPU dibuja en frames
donde solo cambió una luz baja de ~252 caras + clear de 2048² a 6 caras +
<1 MB de escritura.

**Qué NO cambia:** el pase, los pipelines, los uniforms, el formato, la
semántica de Studio, los presets, y los frames con casters cambiando (una
parte arrastrándose) redibujan todo como siempre — ahí no hay nada que
recortar sin retrasar la sombra. En Play con personajes moviéndose
(`dyn_caster_gen`) pasa lo mismo: full redraw, como antes.

**Gauges:** `count: lshadow full redraws` y `count: lshadow slot redraws`
(media = caras-slots por redraw). En una sesión donde solo parpadean luces
debería dominar `slot redraws` con valores chicos (1–6) y `full redraws`
cerca de 0; si `full` sube a cada frame, algo está cambiando casters y es
ese — no la luz — el que paga el atlas.

Tests: `lshadow_plan_tests` (9) — primer frame full, frame intacto nada,
una luz moviéndose redibuja solo su slot, slot vaciado conserva clave y
celdas, la misma luz volviendo no redibuja, otra luz en el slot reutilizado
sí, cambio de caster full + resets, valores de clear caben en half float, y
la clave sigue los campos que mueven la cara. Paso de CI nuevo con guarda.

### 24.3 Cómo probarlo (A/B en el teléfono o el harness)

1. `RUSTUDIO_PERF_LOG=1` (o Dev Log → Timings abierto) y jugar con una
   escena con luces sombreadas: mover/animar una luz y leer
   `lshadow slot redraws` vs `lshadow full redraws` en los contadores.
2. Orbitar la cámara y leer `cam orbit rad/s` / `cam smear px/s` — si la
   media de la sesión está en ~0, casi no hubo movimiento real (y las
   políticas de §20.1 no tendrían con qué trabajar); si hay ráfagas
   altas, ahí están los datos para fijar los umbrales.
3. Harness desktop (`[harness]` o dispatch): el baseline del editor y los
   tests de fidelidad no tocan este camino (Baseplate no tiene luces con
   sombra local), así que sirve como regresión de que nada del editor se
   movió; el A/B de rendimiento real es el teléfono, con los gauges de
   arriba antes/después.
