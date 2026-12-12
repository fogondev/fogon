# Fogón — Diseño de la software factory de agentes

Dec 4, 2026 · @Andrew Ortiz

## Visión y diferencial

Fogón es una software factory de agentes: un desarrollador instala la app de escritorio (o la CLI), conecta sus providers, abre un proyecto (uno o varios repos) y conversa con un agente que codea de forma autónoma y entrega PRs listos para revisar.

**Tesis a validar:** un solo agente principal por sesión, con memoria de proyecto que aprende con evidencia, un harness liviano calibrado al modelo y una verificación final contra criterios de terminado claros entrega PRs que se pueden mergear con poca intervención humana, y mejora con el uso.

**Lo que ya es commodity (no es el diferencial):** workspaces con agentes de varios proveedores, tableros de issues y chat con agentes. el orquestador externo que usó el piloto, OpenBot y Rakazo ya lo resuelven.

**El diferencial:**

- **Memoria de proyecto que aprende con evidencia y aprobación humana (Brasa):** todas las sesiones de un proyecto comparten lo aprendido; lo que se promueve a regla del proyecto tiene que estar respaldado por un resultado verificable de la tarea (criterios de terminado, `fogon check`, CI, merge), y el humano puede ver, aprobar, olvidar y fijar.
- **Harness calibrado por modelo:** liviano (`lean`) para los modelos de frontera, que necesitan objetivo, razones y criterios de terminado y no un proceso fijo; guiado (`guided`) para los modelos chicos (Qwen local, por ejemplo), que sí se benefician de más estructura. Se elige por perfil de agente, no está fijo en el producto.
- **Corridas desatendidas honestas:** el agente ve los límites reales de tiempo y tokens que le quedan, tiene una herramienta para reportar problemas (credencial rota, archivo faltante, tool que falla en silencio) y su trabajo se verifica al final contra criterios de terminado claros, no con rituales en cada paso.
- **Multi-proveedor detrás de puertos:** el orquestador, la memoria, el runtime y los providers entran por interfaces propias y son reemplazables; Fogón no depende de un solo proveedor ni de un solo modelo.

**El proyecto es la unidad:** abrir un chat en Fogón significa elegir un proyecto, y ese chat usa la memoria de ese proyecto. Cada sesión corre un solo agente principal. Lo que antes eran roles separados (seguridad, arquitectura, infraestructura, frontend, backend, QA) son skills que el agente carga cuando la tarea lo justifica y que la interfaz muestra como "perspectivas".

### Por qué cambiamos

El diseño inicial (D1 a D97) era una brigada de roles separados con memoria por rol, un workflow de compuertas obligatorias y traspasos estructurados entre agentes. Lo cambiamos por dos razones.

**El artículo.** [Unhobbling agent harnesses](https://claude.dev/blog/unhobbling-agent-harnesses/) (Lance Martin, 8 de diciembre de 2026) sostiene que la estructura del harness que parchaba las limitaciones de los modelos anteriores hoy frena a los actuales. Entre los antipatrones que describe: rituales de verificación; un revisor en cada paso (+89 % de costo sin ganar precisión); delegación obligatoria a especialistas (+55 %); sub-agentes con roles fijos que copian un organigrama, cuando un solo agente con skills suele rendir más que un equipo de especialistas; un proceso fijo en lugar de objetivo, razones y criterios de terminado; herramientas demasiado angostas; palabras de refuerzo como MUST o CRITICAL; y señales de recursos ocultas ("Claude no puede planificar alrededor de un límite que no ve"). Recomienda verificar el trabajo terminado contra criterios claros, explicar cuándo conviene delegar y dejar que el agente divida por contexto, mostrar los límites reales de tiempo y tokens y darles a las corridas desatendidas una herramienta para reportar problemas. Conserva los límites de seguridad y los chequeos determinísticos.

**Nuestra propia evidencia.**

- D92: un solo Claude Code en un loop construyó la app de escritorio más rápido que la brigada, y el 37 % de los commits de una semana de la brigada eran specs y reviews (D91).
- Los experimentos E-001 y E-005 (D87, D90) existieron solo para mantener válidos los encabezados YAML de los traspasos entre agentes.
- Los wakeups del Chief of Staff (D73) y el agente mecánico `ci-gate` (D76) existieron solo para que el organigrama siguiera moviéndose.
- Los huecos de proceso de FOGO-14 fueron todos traspasos: quién retoma, quién marca listo, quién puede escribir qué.

Lo que se queda es lo que sigue sumando: los puertos (orquestador, memoria, runtime), SQLite para el estado, el soporte multi-proveedor y las barreras de seguridad. La decisión es D98; su detalle, D99 a D105. La historia de la brigada vive en la tabla de decisiones y en git, no en este documento.

## Visión de producto: app de escritorio

El producto final es una app de escritorio fácil de instalar, con CLI y, más adelante, app móvil; todos son clientes de un daemon local (`fogond`) que hace el trabajo.

**Experiencia esperada:**

1. El usuario instala la app la primera vez y un onboarding lo guía: conectar providers (sus CLIs ya logueados), agregar repos locales y elegir el perfil de agente de cada proyecto.
2. Si el proyecto ya usaba Fogón, alcanza con agregar el repo hogar: trae el proyecto (repos, rama base, criterios de terminado por defecto, perfil de agente) y los contratos. Solo falta conectar sus propios providers.
3. Desde ahí, el usuario opera desde la app o la CLI: abre chats de un proyecto, pide trabajo, sigue la actividad y revisa PRs.

**Arquitectura:**

```
            ┌──────────── fogond (daemon local) ────────────┐
 Desktop ──►│ API local · estado SQLite · sesiones de chat   │
 CLI     ──►│ runtimes · adapters de providers · git        │──► Claude Code / Codex / Gemini
 Mobile  ──►│ memoria (MCP) · orquestador                   │    (CLIs del usuario, logueados)
 (futuro)   └───────────────────────────────────────────────┘
```

- `fogond` corre en la máquina del usuario o en modo headless en un servidor (por ejemplo, la Mac mini).
- La app de escritorio es la interfaz principal; la CLI `fogon` es un cliente liviano del mismo daemon; el móvil se conecta al daemon del usuario.
- `docker compose` deja de ser la instalación principal y queda como modo servidor del daemon.

**Orquestador:** `fogond` lleva el orquestador propio (D116 a D135): en modo local corre en el proceso con su base SQLite; en modo remoto el mismo servidor se despliega aparte (`fogon orchestrator serve`) y `fogond` y la CLI hablan con él por HTTP. El orquestador externo anterior sale del producto (D116).

**Pantallas de la app (MVP):** la app es la interfaz entre el humano y el agente de cada proyecto.

| Pantalla | Qué hace | Prioridad |
| --- | --- | --- |
| Chat | Una sesión de un proyecto con su agente principal: pedidos, preguntas, decisiones; el turn meter con tokens y tiempo contra los límites reales; las perspectivas (skills cargadas) iluminadas | MVP |
| Bandeja de decisiones | Las preguntas que el agente le hace al humano (D39 y otras), con contexto, opciones, recomendación y respuesta en un clic | MVP |
| The Pass | PRs listos para revisar: resumen del agente, tamaño, checks, resultado de `fogon check`, capturas, link para mergear en GitHub | MVP |
| Actividad | Por proyecto: sesiones, corridas, PRs y problemas reportados con `report_problem` | MVP |
| Proyectos | Proyectos, repos y perfil de agente (provider, modelo, runtime, esfuerzo, harness); el plan de `fogon sync` visual y aplicarlo con confirmación | MVP |
| Onboarding | `fogon init` y `fogon login` con formularios; el token se guarda en el llavero del sistema | MVP |
| Terminal en vivo | Ver a un agente trabajar en tiempo real (xterm.js) | Después del MVP |

La app no edita código ni mergea: el merge sigue siendo del humano, en GitHub.

**Configuración en dos niveles:**

| Nivel | Qué guarda | Dónde | Versionado |
| --- | --- | --- | --- |
| Máquina | Providers, runtimes, credenciales, skills instaladas, URL y token del orquestador | App y `~/.fogon/` | No; es personal |
| Proyecto | Repos, rama base, criterios de terminado por defecto, perfil de agente, skills del proyecto, contratos, ADRs | `.fogon/` en el repo hogar | Sí, en git |

**Skills:** se instalan como paquetes, oficiales o de la comunidad; el agente las carga cuando la tarea lo justifica.

**Tecnologías:** núcleo en Rust y app de escritorio en Tauri 2 con interfaz React.

| Pieza | Tecnología |
| --- | --- |
| `fogond` (daemon) | Rust: tokio, portable-pty para los CLIs, SQLite (rusqlite con FTS5 y sqlite-vec), git |
| Servidor MCP de memoria | Rust con rmcp (SDK oficial de MCP para Rust) |
| CLI `fogon` | Rust (clap): un solo binario, instalable con `brew` |
| App de escritorio | Tauri 2 + React: terminales con xterm.js, visor de diffs y markdown |
| Móvil (futuro) | Tauri 2 (iOS y Android) o Expo |

Daemon, CLI y app comparten el mismo núcleo en Rust. La interfaz habla con `fogond` solo por su API, así el mismo React puede servirse como web más adelante (D47). Tauri usa el navegador del sistema en lugar de incluir Chromium: instaladores de pocos MB y bajo consumo de memoria en macOS y Linux; en Windows usa WebView2, con consumo similar a Chromium.

**Runtime por defecto: host.** Fogón ejecuta el CLI del provider en la máquina del usuario, dentro de un git worktree por tarea y con la sesión que el usuario ya tiene iniciada; la protección viene del worktree y de los permisos del provider (D17). El puerto `RuntimeProvider` queda preparado para sumar runtimes remotos (Mac mini por SSH, E2B, Daytona) y Docker más adelante.

## Decisiones tomadas

Las primeras decisiones salen de la sesión de diseño inicial del 4 de diciembre de 2026; las demás indican su fecha o su origen. D98 a D112 son del harness v2 (2026-12-11) y D116 a D131, del orquestador propio (2026-12-11). Una marca "Reemplazada por" o "Enmendada por" al inicio de una celda dice qué decisión posterior cambió esa fila; ninguna fila se borra.

| # | Decisión | Motivo |
| --- | --- | --- |
| D1 | Validar el concepto desarrollando lo mínimo: el orquestador externo anterior como orquestador y la suscripción de Claude Code como motor | Probar la tesis antes de invertir en interfaz propia |
| D2 | Interfaz propia solo cuando el flujo funcione; mientras tanto, la del orquestador externo anterior o un chat simple | La interfaz no es el diferencial |
| D3 | Monorepo que se levanta con `docker compose` (reemplazada en parte por D26: compose queda como modo servidor) | Onboarding de un comando para quien lo clone |
| D4 | **Reemplazada por D116:** el orquestador externo anterior NO venía dentro del repo: Fogón se conectaba a un orquestador externo ya levantado (URL + token) | Evita el tema de licencia, versiones independientes, compose más chico |
| D5 | **Reemplazada por D116:** El orquestador externo anterior se usa detrás de un puerto `Orchestrator` con un adapter propio | Que el orquestador externo anterior sea reemplazable (otro orquestador o uno propio) |
| D6 | **Enmendada por D98:** se configuran agentes de proyecto, perfiles de agente, runtimes y proyectos; ya no hay roles ni workflow propio. Toda la configuración (agentes, runtimes, roles, workflow, proyectos) se hace desde Fogón, nunca a mano en el orquestador externo anterior | El usuario no depende del orquestador externo anterior directamente |
| D7 | Módulo `AgentRuntime`: cada agente referencia un runtime; si no existe, se crea y su ID queda fijo para ese agente (default: host, ver D29) | Hoy un runtime, mañana varios con distintos requerimientos |
| D8 | Estado propio en SQLite, detrás de una capa que permita pasar a una base remota | Simple para el MVP, migrable a cloud |
| D9 | Memoria detrás de un puerto `MemoryPort` y un único servidor MCP propio | Backend de memoria intercambiable sin tocar a los agentes |
| D10 | Memoria del MVP: markdown en git con índice (texto completo + vectores; ver D54: primero solo texto) y flujo de propuesta/aprobación; Graphiti como backend futuro para memoria de proyecto y episodios | Revisable, sin costo extra de LLM, con camino a algo más avanzado |
| D11 | Stack: TypeScript con pnpm workspaces (reemplazada por D30) | La CLI, el gateway y la futura interfaz comparten schema y cliente |
| D12 | Nombre: Fogón. Dominio `fogon.dev`, organización `fogondev` en GitHub, CLI y paquetes como `fogon` (sin tilde) | Un lugar donde se cocina y alrededor del cual se reúne el equipo; la llama es una mascota natural; open source pensado como una cocina de software |
| D13 | **Reemplazada por D100.** La memoria aprendida vive en el rol y la comparten todos sus agentes, con registro de qué agente aportó cada entrada | El conocimiento se acumula más rápido y no se repiten errores entre instancias |
| D14 | **Reemplazada por D101.** Subagentes nativos del provider, definidos en el pack del rol y traducidos al formato de cada provider | Rápidos, sin costo extra de orquestación; el tablero queda limpio |
| D15 | **Reemplazada por D98** (el agente principal le habla al humano). Solo el Chief of Staff le pregunta al humano; el resto le pregunta al Chief of Staff | Un solo punto de contacto y menos ruido |
| D16 | **Reemplazada por D98** (no hay traspasos entre agentes). Mensajes estructurados: encabezado YAML validado (`handoff`, `question`, `verdict`, `note`) más texto libre | Permite validar transiciones, medir y mostrar bien en la futura app |
| D17 | **Enmendada por D102:** los permisos ya no son por rol sino del proyecto y del perfil de agente; la configuración real del provider se sigue generando. Los permisos del rol se aplican con la configuración real de cada provider, generada por Fogón | Las instrucciones solas fallan justo cuando más importa |
| D18 | **Reemplazada por D104** (el perfil de agente reemplaza la personalidad y las perillas). Personalidad del agente: texto libre más tres perillas (`autonomy`, `verbosity`, `strictness`) | Controlable desde la futura app y medible |
| D19 | **Reemplazada por D102** (no hay compuertas que rechacen). Límite de rechazos por compuerta, configurable (3 por defecto); al superarlo la tarea se escala al Chief of Staff | Evita bucles infinitos que consumen la suscripción sin avanzar |
| D20 | **Reemplazada por D101** (el agente divide por contexto, no por rol). Trabajo en paralelo con tarea padre y subtareas por rol o repo; la padre pasa a integración cuando todas terminan | Estado claro de cada parte; encaja con sub-issues y con proyectos de varios repos |
| D21 | `.fogon/` vive en un repo hogar por proyecto (`home: true`); en un monorepo es el mismo repo | Una sola fuente de verdad; sirve igual para uno o varios repos |
| D22 | Entregas que tocan varios repos: misma rama en todos, un PR por repo vinculados entre sí, avisados como una sola entrega | Evita mergear una parte sin la otra |
| D23 | Vocabulario de cocina en interfaz, documentación y CLI; el código usa términos técnicos; en la CLI ambos funcionan como alias | Personalidad de marca sin complicar a quien contribuye |
| D24 | Producto en inglés; Fogón es el único sello en español; documentación en español más adelante | Llegar a la audiencia global de un proyecto open source |
| D25 | Prueba en dos etapas: fogon.dev en las semanas 1 y 2, y desde la semana 3 el mismo equipo construye Fogón | Calibrar el proceso sin riesgo y después usarlo en el proyecto que más importa, con contenido para el devlog |
| D26 | Producto final: app de escritorio + CLI (+ móvil más adelante), todos clientes de un daemon local `fogond`; `docker compose` queda como modo servidor | Instalación fácil, como los productos profesionales; el daemon también corre headless en un servidor |
| D27 | **Reemplazada por D116:** El orquestador externo anterior para el piloto y el MVP con los primeros usuarios (URL y token en el onboarding); después, orquestador propio inspirado en el orquestador externo anterior dentro de `fogond` | Validar sin construir un orquestador; el producto final no exige instalar nada aparte |
| D28 | Configuración en dos niveles: máquina (`~/.fogon/`, personal) y proyecto (`.fogon/` en el repo hogar, versionado) | Agregar el repo hogar trae todo el proyecto; las credenciales nunca van a git |
| D29 | Runtime por defecto: host (máquina del usuario, git worktree por tarea, sesión del CLI ya iniciada); `RuntimeProvider` preparado para sumar remoto (SSH, E2B, Daytona) y Docker | Cero configuración en la app de escritorio; elimina el riesgo del login dentro de contenedores |
| D30 | Stack: núcleo en Rust (`fogond`, CLI, MCP de memoria con rmcp) y app de escritorio en Tauri 2 con interfaz React | Binarios chicos y eficientes; la interfaz avanza rápido con el ecosistema web; un solo núcleo para daemon, CLI y app |
| D31 | **Reemplazada por D105.** Las compuertas usan los workflows nativos del orquestador externo anterior (estados custom + handoff con agente, instrucciones, estado siguiente y de vuelta), no la metadata `fogon_stage`; el contador de rechazos (D19) sigue en metadata. Desde D76 y D77, la compuerta `integration` de los proyectos `ci` es un hook y no un rol con LLM (el contador sigue en metadata), y no hay compuerta `qa` | Validado en la Fase 0: aprueba y rechaza solo, con menos instrucciones frágiles en los roles |
| D32 | **Reemplazada por D82** y por D115 (se borra el modo de usuario macOS aparte) (Docker Sandboxes, el daemon corre con el usuario del host). Los agentes corrían como un usuario macOS dedicado (`fogon`, sin admin) con su propio daemon del orquestador externo anterior, logueado con una cuenta del orquestador externo anterior que solo es miembro del workspace del proyecto; cada rol tiene su `CLAUDE_CONFIG_DIR` y la sesión de Claude llega por `CLAUDE_CODE_OAUTH_TOKEN` (`claude setup-token`) | Validado en la Fase 0: el daemon fuerza `bypassPermissions`, los tokens del orquestador externo anterior dan acceso a toda la cuenta y los agentes heredaban la config de Claude del usuario del host |
| D33 | **Reemplazada por D105.** Las claves de estado del workflow usan guion bajo (`spec_ready`, `design_review`, `in_dev`, `integration`, `security_review`, `ready_for_human`) | El orquestador externo anterior exige ese formato y las claves no se pueden cambiar una vez creadas |
| D34 | **Reemplazada por D99** (no hay `ROLE.md`; los archivos protegidos pasan a ser del proyecto, D102). `permissions` del `ROLE.md` admite `deny_write` además de `write` | Un rol que escribe casi todo el repo (Developer) necesita excluir carpetas; el hook guardián lee ambas listas |
| D35 | **Enmendada por D102:** el PR se sigue abriendo como borrador, pero lo marca listo el mismo agente cuando `fogon check` pasa. El Developer abre el PR como borrador al pasar a `integration`; el Chief of Staff lo marca listo en `ready_for_human` | El CI corre desde el primer push y las compuertas revisan el PR real |
| D36 | **Reemplazada por D105** (una pregunta es un mensaje del chat, sin estados ni metadata de Fogón). Una `question` se hace pasando la tarea a `blocked`, guardando el estado de origen en la metadata `fogon_resume_status` y asignándola al Chief of Staff; el límite de rechazos (D19) se cuenta en la metadata `fogon_rejects_<estado>` | Usa solo mecanismos validados en la Fase 0 (asignar dispara, metadata legible y escribible) |
| D37 | (Cuenta reemplazada por D40.) En el piloto los agentes usan GitHub con un token *fine-grained* de la cuenta de Andrew, limitado a la organización `fogondev`; la protección de `master` exige PR pero no aprobación, porque GitHub no deja aprobar un PR propio. Docker de los agentes: una VM de Colima del usuario `fogon`, nunca el socket de Docker de Andrew | Elegido por Andrew sobre una cuenta bot aparte; compartir el socket de Docker anularía el aislamiento de D32 |
| D38 | (Reemplazada por D40 para `fogondev/fogon`.) Durante el piloto, `fogondev/fogon.dev` y `fogondev/project-memory` son privados y sin protección de rama (el plan Free no la permite en repos privados); el push directo o forzado a `master` lo frena solo el hook guardián | Elegido por Andrew: costo cero en el piloto; revisar al pasar a la Fase 2 o al hacer público el sitio |
| D39 | **Enmendada por D99:** el ADR lo escribe el agente con la skill de arquitectura y le pregunta directo al humano; la regla (decide el humano) no cambia. Las decisiones difíciles de revertir (stack, framework o runtime nuevo, base de datos, servicio externo, dependencias de producción) las elige el humano: el Architect escribe el ADR como `proposed` con 2 o 3 opciones, pros, contras y una recomendación, pregunta por D36, el Chief of Staff presenta las opciones sin decidir y el Architect acepta el ADR con la elección del humano | En FOGO-14 el Architect eligió Astro sin consultar; elegir tecnologías en un producto nuevo es una decisión de producto (D15) |
| D40 | `fogondev/fogon` es público y tiene dos rulesets en `master` y `develop`: `protect-history` (sin borrado ni force push, sin excepciones) y `human-merges` (PR con 1 aprobación; solo los admins de la org pueden saltearlo) y `required-checks` (los jobs de `ci` y `security` en verde, D44; mismo bypass). Los agentes usan la cuenta bot `fogondev-agent` y su token *fine-grained*, y commitean con su identidad. **Enmienda (D97):** `required-checks` ya no exige `test`, que salió del CI; `coverage` corre esos tests | Elegido por Andrew al arrancar la Fase 2: la brigada va a tocar el repo que define su propio guard, así que la protección no puede depender solo del hook; con una cuenta bot GitHub distingue al agente del humano. Requiere que el bot no sea admin |
| D41 | D26 se mantiene, pero en el MVP la CLI ejecuta los casos de uso de `fogon-core` en proceso, sin pasar por `fogond`; el daemon los expone después (la sincronización ya la expone, D95) | Elegido por Andrew: evita construir la API local antes de tener un caso de uso; los casos de uso viven en el core, así que no se reescriben |
| D42 | Puertos y adapters con la frontera en el crate: `fogon-core` (dominio y casos de uso por contexto, con los puertos como traits) y un crate por tecnología para cada adapter (el del orquestador externo anterior, `fogon-sqlite`, ...); las reglas se verifican en el CI. Reemplaza el árbol de crates del diseño inicial | Elegido por Andrew: el compilador hace cumplir la dirección de las dependencias y cambiar de orquestador o provider es sumar un crate |
| D43 | Licencia `MIT OR Apache-2.0` | Elegido por Andrew: estándar del ecosistema Rust; Apache cubre patentes y MIT es la más compatible |
| D44 | **Enmendada por D115:** se borra el mutation testing semanal. Gates de calidad en cada PR: rustfmt, clippy con warnings como errores, nextest y doctests, coverage de al menos 80% de líneas, cargo-deny, cargo-machete, typos, reglas de arquitectura y docs; mutation testing semanal y Dependabot. **Enmienda (D97):** los gates de Rust corren en cada PR que toca algo que Rust usa (un PR que solo cambia la documentación que nada lee o la app web de escritorio y sus paquetes los saltea); nextest corre dentro de `coverage`, sin job `test` aparte | Elegido por Andrew: control automático de calidad y de cadena de suministro, igual en local (`make check`) y en el CI |
| D45 | **Enmendada por D98:** lo hace el agente principal de la sesión. La CoS le habla al humano en su idioma preferido y explica cada decisión en lenguaje llano: qué está pasando, qué se decide y por qué importa, cada opción con sus consecuencias, su recomendación con el porqué y qué pasa después; responde las preguntas del humano antes de pedirle que decida. El encabezado YAML de D16 y todo lo que va entre agentes sigue en inglés. La preferencia vive en `.fogon/scope.md` hasta que exista `factory.yaml` | Pedido por Andrew: el humano puede no ser técnico ni conocer las tecnologías del proyecto; la CoS es su única interfaz con la brigada (D15) |
| D46 | **Reemplazada por D92 y D98:** no hay brigada; Fogón lo construye Claude Code en loop y, desde harness v2, un agente por proyecto. Hasta el MVP, la definición de la fábrica (roles, workflow, guard, scripts de instalación) la cambian Andrew y su asistente; la brigada solo construye funcionalidades de Fogón. Desde el MVP, una versión publicada y fija de Fogón corre la brigada que construye la siguiente versión en el repo (bootstrapping, como un compilador que se compila con su versión anterior); la fábrica nunca modifica la versión con la que está corriendo, y actualizarla es un paso del humano | Elegido por Andrew: si la fábrica edita las reglas con las que corre, un error la puede dejar sin poder repararse; con una versión fija siempre hay una que funciona |
| D47 | La interfaz React le habla a `fogond` solo por su API (HTTP/WebSocket), no por comandos propios de Tauri; las APIs de Tauri quedan para lo que es de escritorio (notificaciones, bandeja, ventanas, diálogos de archivos). La API exige un token secreto que `fogond` genera en un archivo legible solo por el usuario, escucha solo en `127.0.0.1` salvo en modo servidor, y rechaza pedidos cuyo `Origin` o `Host` no sea el esperado. Exact (expo/exact) queda como candidato para la fase 5, cuando tenga 1.0 | El mismo React sirve después como web desde `fogond` (modo servidor de D26) y facilita el móvil, sin reescribir; la API por red hace falta igual para el móvil y el modo servidor; el token y el chequeo de `Origin` evitan que otro proceso o una página web abierta en el navegador controle `fogond`; Exact hoy es pre-1.0 sin releases ni estabilidad |
| D48 | **Enmendada por D115:** los evals se borran del MVP (queda lo demás). **Enmendada por D102:** los emuladores y el PR que muestra lo que cambió se mantienen; los evals pasan a ser por tarea, no por `ROLE.md`. La verificación es clave para el desarrollo autónomo: cada integración externa (el orquestador externo anterior, providers como Claude Code, GitHub) tiene un emulador con estado para tests de punta a punta; cada PR muestra lo que cambió (salida real de la CLI contra el emulador, o capturas cuando hay UI, que produce un agente y publica un job confiable); la brigada se mide (tiempos por gate, rechazos, tamaño de PR, tokens y costo, espera del humano) y se evalúa con evals por efectos más una rúbrica versionada para el texto, antes de cambiar un `ROLE.md` | Los agentes pueden probar todo sin tocar sistemas reales ni gastar tokens, el humano ve el resultado en el PR y no por fe, y los cambios a la fábrica se miden en lugar de suponerse (inspirado en rakazo) |
| D49 | Atribución activada por defecto: los commits de los agentes llevan `Co-authored-by: fogondev-agent <365102578+fogondev-agent@users.noreply.github.com>` junto al co-autor de Claude, y los PRs un pie "Built with Fogón" con link a fogon.dev junto al de Claude Code (el ajuste de Claude Code reemplaza su texto por defecto, así que Fogón incluye los dos); se apaga con una opción en `factory.yaml` | Da visibilidad al proyecto en cada repo que usa Fogón; desactivable para no forzarlo, como es norma en open source |
| D50 | **Enmendada por D98:** las métricas locales van por proyecto, corrida, provider y modelo; ya no hay rol ni gate. Métricas de uso en dos capas. Local, para el usuario: tokens por provider, modelo, rol, issue y gate en el estado de Fogón (en el MVP se leen del `usage` que el orquestador externo anterior guarda en cada run), costo estimado con una tabla de precios editable (o solo tokens con suscripción), visibles con `fogon stats` y en la app. Open data, para el proyecto y después del MVP: un resumen anónimo (versión, SO, providers, modelos, tokens y agregados de la brigada; nunca código, prompts, diffs, repos ni identidades; un id aleatorio por instalación) a un colector propio, publicado en fogon.dev/data como CSV/JSON con grupos de menos de 10 máquinas ocultos; `fogon init` pregunta una vez con "sí" por defecto, y se apaga con `fogon telemetry disable`, `FOGON_TELEMETRY=0`, `DO_NOT_TRACK=1` o en CI | El usuario ve cuánto le cuesta su brigada y la fase 3 tiene datos; el proyecto aprende cómo se usa, como gentle-ai, sin tocar nada privado y pidiendo permiso en lugar de activarlo en silencio |
| D51 | Modelo de negocio, para después del MVP: el núcleo local queda gratis, completo y con licencia `MIT OR Apache-2.0` (D43 no cambia); lo pago son las funciones de equipo (auditoría de los gates, memoria compartida, SSO, packs de políticas, métricas de varios developers) y un Fogón Cloud donde el usuario trae sus propias API keys, nunca su suscripción. Se vende el proceso (roles con autoridad, gates humanos, memoria, PR revisado), no correr agentes en paralelo, que ya es commodity. Antes de cobrar, soportar un segundo provider (Codex u OpenCode) para no depender de un solo proveedor | Precedentes que funcionan con licencia permisiva (OpenHands, Cline, rakazo); las empresas pagan por gobierno y control; los términos de Claude Code no permiten enrutar suscripciones ajenas; Anthropic ya ofrece equipos de agentes nativos |
| D52 | **Reemplazada por D104** (perfiles de agente y de harness en lugar de brigadas). Brigadas configurables, para después del MVP y en este orden: (1) brigadas armadas para elegir en `fogon init` y en el onboarding (por ejemplo *solo*: Developer más un revisor; *estándar*: los 5 roles; *segura*: CISO más estricto y gates extra); (2) personalizarlas en `factory.yaml` (sumar o quitar roles y gates, elegir provider y modelo por rol), aplicadas con `fogon sync`; (3) packs de la comunidad. Un validador (`fogon brigade check`, también antes de `sync --apply`) rechaza brigadas incoherentes (un gate sin rol que lo atienda, un rol que nadie despierta) y avisa cuando se saca un control ("esta brigada no tiene revisión de seguridad"). Una brigada se publica como certificada solo si pasa los evals (D48), y las métricas (D50) muestran cuánto cuesta cada una | Los roles tienen contratos entre sí (spec, veredictos, gates), así que armar una brigada a mano sin validar rompe el flujo en silencio; empezar por brigadas armadas da opciones fáciles sin ese riesgo, y las de empresa encajan en lo pago de D51 |
| D53 | **Reemplazada por D99** (QA es una skill) **y por D115** (el runner de QA se borra). Sexto rol en la brigada: QA. Después de que DevOps integra, prueba lo entregado como lo haría un QA humano: verifica cada criterio de aceptación contra el comportamiento real, en el entorno donde va a correr (no solo el del CI: por ejemplo macOS y el usuario de los agentes), contra los emuladores de D48; hace pruebas exploratorias, de bordes y de regresión; reproduce los bugs reportados; y deja un reporte con pasos reproducibles y la evidencia (salida real, capturas). Tiene su propio gate en el workflow y puede rechazar, igual que DevOps y el CISO. No escribe código de producción. **Enmienda (D77):** QA ya no es compuerta; es QA automation, un especialista que escribe y mantiene tests automatizados que corre el CI | En FOGO-35 la revisión aprobó un guard que se colgaba en macOS (CI corre en Linux) y lo encontró el humano probándolo a mano; los tests del Developer verifican lo que él pensó, no lo que el usuario va a vivir |
| D54 | Memoria del MVP (cambia D10): servidor MCP con `rmcp` (stdio); búsqueda solo por texto con SQLite FTS5 y los vectores más adelante; repo git local en la máquina de los agentes, donde cada propuesta es un commit local y el humano decide con `fogon memory approve/reject`; cada rol recibe un `mcp.json` generado por Fogón, que se carga en el campo `mcp_config` del agente en el orquestador externo anterior y que el agente no puede cambiar porque el guard rechaza una orden del orquestador anterior (FOGO-79; la vía la decidió el humano el 2026-12-06). ADR 0007 a 0010 | Los vectores sumaban 176 paquetes, 11 licencias rechazadas y un modelo descargado de internet; FTS5 usa el `sqlx` ya aprobado, y el flujo local no depende de GitHub |
| D55 | **Reemplazada por D115:** los evals se borran del MVP. Las corridas reales de evals (D48, ADR 0011) corren en un contenedor Docker con una imagen versionada en el repo, en lugar de un usuario del sistema dedicado: el contenedor solo ve el directorio del caso, sin homes ni logins del orquestador externo anterior, GitHub, git o SSH; el token de Claude se configura una vez con `fogon eval setup`, queda en el llavero del sistema y se pasa al contenedor como variable solo durante la corrida. El chequeo de logins de la cuenta se mantiene adentro como segunda barrera | Más aislado que un usuario del sistema, reproducible en cualquier máquina y en CI, sin pasos con `sudo` para quien contribuye, y reutiliza el llavero de FOGO-47; va en la línea del runtime Docker de la fase 4 |
| D56 | Hasta abrir Fogón a usuarios desconocidos se distribuye sin notarización de Apple: la CLI por releases de GitHub y un tap de Homebrew propio (`fogondev/tap`), y la app como `.dmg` con firma *ad hoc*, explicando el paso "Abrir igualmente" de Privacidad y seguridad. Antes de abrir al público se paga la cuenta de Apple Developer y se firma y notariza. El orden de la fase 2 queda: QA, API de `fogond`, app de escritorio, distribución y, al final, la documentación de onboarding | Probar con conocidos sin pagar 99 USD por año; la CLI instalada con `brew` o `curl` no recibe la marca de cuarentena, así que no la frena Gatekeeper; la documentación se escribe sobre la instalación real |
| D57 | **Enmendada por D98:** el chat es con el agente principal del proyecto, no con un Chief of Staff que orquesta una brigada. La app de escritorio gira alrededor de un chat con el Chief of Staff desde la primera versión: el usuario guía todo el desarrollo conversando con él (pedidos, preguntas, decisiones, estado), y el CoS orquesta a la brigada. Las demás vistas (Service, The line, Activity, el pase) son para mirar y decidir, no el camino principal | Elegido por Andrew: sin ese chat el usuario tendría que abrir el orquestador externo anterior para guiar el trabajo y la app deja de ser usable |
| D58 | API local de `fogond` (ADR 0015): `axum`; los eventos en vivo (estado de la cocina, mensajes y respuestas del chat) van por SSE leído con `fetch`, con `Last-Event-ID` para reanudar; lo que el usuario manda (mensajes al CoS, acciones) va por POST; WebSocket se agrega cuando haya terminales interactivas (xterm.js). Escucha solo en `127.0.0.1` con token por arranque en un archivo del usuario y listas de `Host`/`Origin`. Se acepta la excepción BSD-3-Clause para `matchit` | Elegido por Andrew pidiendo lo más seguro y escalable: casi todo el tráfico va del daemon a la app, y es el mismo patrón que usan las APIs de LLM para transmitir respuestas; SSE trae reconexión y reanudación, que en WebSocket habría que construir a mano junto con una segunda vía de autenticación; `axum` agrega WebSocket con una feature, sin cambiar el resto |
| D59 | **Enmendada por D98:** la parte de la brigada queda sin efecto (no hay brigada que ver); las tarjetas de aprobación y el login siguen. Alcance de la primera versión de la app: las aprobaciones son tarjetas después del rechazo del guard (el CoS lo muestra, "Permitir siempre" agrega la regla a la estación y rige desde la corrida siguiente, sin pausar al agente); la brigada se ve pero no se edita; el login ofrece la sesión de `gh` y "Continue with GitHub" (OAuth con device flow, sin secreto dentro de la app) | Elegido por Andrew: lo útil primero sin abrir un canal en vivo hacia los agentes; editar la brigada y las pausas en vivo quedan para después, con su ADR y revisión del CISO |
| D60 | **Enmendada por D105:** una sesión de chat del orquestador externo anterior por cada chat de Fogón (no una por proyecto), sin wakeups de Chief of Staff. El chat de la app con el Chief of Staff usa por detrás el chat nativo del orquestador externo anterior (una sesión por proyecto; el CoS retoma su sesión en cada turno y deja wakeups de chat para avisar cuando algo pasa). Las notas que el CoS escribe para el humano mientras trabaja en un issue (`to: [human]`) aparecen en el mismo hilo de la app, y responder una tarjeta de esas comenta en ese issue. El "desk" (un issue con comentarios, ADR 0015 opción 7A) queda como respaldo detrás del mismo puerto | Medido en FOGO-108 con los mismos 5 mensajes: unos 55 % menos de costo por mensaje (62 % menos lecturas de caché, 48 % menos salida) y respuestas más rápidas; no llena el tablero de issues; el puerto `ChatPort` permite volver al desk o pasar al orquestador propio sin cambiar la app |
| D61 | En v1, `fogond` se entera de los mensajes nuevos del chat del orquestador externo anterior por sondeo (cada 2 s mientras el CoS está en un turno o hasta 60 s después de un mensaje del humano; si no, en el ciclo normal). Sin cliente WebSocket por ahora (ADR 0015, Decisión 10, opción A) | Las respuestas del CoS llegan completas por turno (4 a 18 s), así que un WebSocket solo ahorraría hasta 2 s; evita una dependencia de producción nueva y código de protocolo; se puede sumar detrás del mismo puerto más adelante |
| D62 | La memoria es **Brasa**, un módulo propio en Rust dentro de Fogón (`crates/brasa/`: `brasa-core`, `brasa-sqlite`, `brasa-mcp`, `brasa-cli`) que no depende de ningún crate `fogon-*`, para poder extraerlo como proyecto aparte; Fogón se conecta con el adaptador `fogon-brasa` detrás de `MemoryPort`. Guarda todo en una base SQLite (`memory.db`: entradas vivas con FTS5, archivo que los agentes no leen, registro de eventos, cuarentena) con backups automáticos; sin markdown ni repo git, y git opcional vía `export` de lo vivo y limpio. Reemplaza D10 y D54 en el almacenamiento. ADR-001 (en el historial de git) | Que el usuario no tenga que crear ni mantener un repo de memoria; datos estructurados (vigencia, origen, reemplazos) y consultas eficientes; listo para ser producto propio |
| D63 | **Enmendada por D100:** el largo plazo son las reglas del proyecto, no del rol, y la evidencia es la de la tarea (criterios de terminado, `fogon check`, CI, merge) y no la de los veredictos de gates. Tres memorias: corto plazo (notas de la tarea, se archivan al cerrarla), mediano plazo (lecciones respaldadas por un resultado verificable de la tarea, vencen a los 45 días sin uso) y largo plazo (reglas del rol, solo por promoción determinística: 3 tareas distintas o 2 veredictos de gates, sin contradicciones ni origen contaminado; con tope y consolidación). La aprobación humana se reemplaza por evidencia del flujo, contaminación por origen, validación de contenido, límites y reversión por evals, tras dos semanas en modo sombra con al menos 90 % de coincidencia; el humano puede ver, olvidar y fijar. Reemplaza la aprobación humana de D13 y D54. ADR-001 | Las 26 propuestas pendientes muestran que la aprobación manual es un cuello de botella; los gates, el CI, QA y los merges son jueces objetivos que el agente no controla |
| D64 | **Enmendada por D100:** el presupuesto de tokens sale del perfil de agente y no del rol. Cada corrida recibe un paquete de contexto armado por Brasa: memoria de largo plazo completa, notas de la tarea, resumen del issue, hilo resumido, índice de decisiones vigentes y la parte de la spec que toca, con presupuesto de tokens por rol (4k a 12k), origen en cada dato y marcado como dato, no instrucción; lo que no entra queda como puntero. Reemplaza la lectura solo a demanda de D54. ADR-001 | Medido el 2026-12-07: solo el 10 % de las corridas leía la memoria y el Architect gastó 50 M tokens releyendo documentos en FOGO-85 |
| D65 | **Cumplida e histórica:** la pausa se levantó el 2026-12-07; la brigada que menciona ya no existe (D98). Brasa va primero: se pausa todo el trabajo que no sea Brasa (incluidos FOGO-85 con su PR de diseño #66 aprobado por el CISO, FOGO-83, FOGO-89 y la app de escritorio) hasta que Brasa funcione y la brigada lo use; recién ahí sigue el roadmap. Cambia el orden de D56 | La brigada construye Fogón, así que una brigada con memoria y contexto construye todo lo demás más rápido y barato; y la tesis central no se puede medir mientras la memoria casi no se lee |
| D66 | El `Host` de Brasa en Fogón (`fogon-brasa`, compuesto en `fogon-mcp`) saca la tarea y la credencial de las variables que el orquestador externo anterior le pasa a cada corrida (una variable del orquestador anterior da el issue, una variable del orquestador anterior es el token temporal `mat_` de la tarea, con los mismos permisos que ya tiene el agente; son "integration contract" en la documentación del orquestador externo anterior). Con el warm pool de Claude Code, el token y la tarea llegan en el archivo una variable del orquestador anterior, que el daemon reescribe en cada turno, así que se leen en cada llamada. El agente nunca declara la tarea ni el taint. El taint se calcula por issue (comentario o adjunto de alguien que no es miembro ni agente, o PR desde un fork). Si faltan las variables o el orquestador externo anterior no responde, la corrida se trata como contaminada. El orquestador externo anterior escribe ese archivo en un archivo temporal `task-env.json` de su pool de sesiones con modo 0600. La base de Brasa vive en `~/.fogon/brasa/memory.db`. El guard niega los dos, y `BRASA_DB`, a las llamadas a herramientas de todos los roles (test `guard_brasa`), pero no al código que un rol ejecuta (`make test`, el build de un PR), que corre con el mismo usuario: C1 y P5 quedaron cerrados con el aislamiento de D68 y D69 (G1 del CISO). Se confirma en la primera corrida real del paso 2. R1 del CISO (2026-12-07): si se activa el warm pool, ese archivo queda bajo el `TMPDIR` del usuario `fogon`, donde el sandbox del rol puede escribir, y el código de un rol podría cambiar una variable del orquestador anterior. Hoy el pool no se usa (durante una corrida no existe ningún directorio de ese pool) y la corrida se lee de las variables del proceso de Claude Code. Antes de activarlo hay que negar ese directorio en el sandbox generado | Elegido por Andrew: `fogond` está en pausa (D65), y usar la credencial de la corrida no suma permisos al proceso hijo del agente, a diferencia del token de Fogón; Brasa sigue sin conocer el orquestador externo anterior (solo define el trait `Host`) |
| D67 | **Enmendada por D100:** sin roles, la regla se aplica al perfil de agente de la sesión (si puede leer texto de afuera, un adjunto de otro agente contamina). Un adjunto de otro agente no contamina la corrida (taint), salvo que el rol de ese agente pueda leer texto de afuera (hoy, `network: true`). Los roles con `docker` (Developer, DevOps) no cuentan, aunque sus contenedores llegan a cualquier host (H2): contarlos dejaría con taint todas sus corridas, Brasa no aprendería de los dos roles que más trabajan y el shadow mode no mediría nada. Mientras dure el shadow mode una persona sigue aprobando las promociones (D63), y H2 se cierra con el firewall de FOGO-121 antes de `Mode::Autonomous`; si ese firewall no llega a tiempo, pasan a contar (CISO L2 en #80). Siguen contaminando los comentarios y adjuntos de quien no es miembro ni agente, y los PRs desde forks (D66). Reemplaza "un adjunto de otro agente" en la Defensa 1 del ADR-001 | Elegido por Andrew (P6 del CISO en #71): con la regla estricta, la evidencia de QA contaminaría casi toda corrida posterior y los roles de gate no aprenderían. Ningún rol tiene red, así que el texto de afuera entra por forks y comentarios de GitHub (P2, antes de `Mode::Autonomous`); el shadow mode de D63 es la red mientras tanto |
| D68 | **Enmendada por D98:** donde dice "rol" se lee "agente de proyecto"; el sandbox del sistema operativo se aplica igual a cada agente de proyecto. **Dentro de la microVM de D82 no aplica.** Todo rol corre su Bash dentro del sandbox del sistema operativo de Claude Code (`sandbox` en el `settings.json` que genera `fogon-claude-code`), sin salida (`allowUnsandboxedCommands: false`), sin arrancar si no está disponible y sin excepciones: su CLI también corre adentro y usa el token y la URL que le pasa el orquestador externo anterior por entorno. Escribe solo en el workdir, su `TMPDIR` y los cachés de descarga (`~/.cargo/registry`, `~/.cargo/git`, `~/.npm`); no lee `~/.fogon/brasa`, el directorio de configuración del orquestador anterior ni `~/.ssh`; la red es una lista cerrada (GitHub, crates.io, npm y el host del orquestador, que `fogon permissions install` toma de la fábrica). El socket de sccache es para todos; el de Docker, solo para los roles que corren `docker`. El servidor de sccache, que ejecuta `rustc` y las proc macros, corre en su propio `sandbox-exec` que niega toda escritura salvo su caché, su socket, los workspaces y su `TMPDIR`; no lee `~/.fogon` (salvo caché y socket), el directorio de configuración del orquestador anterior, `~/.ssh`, `~/.config/gh`, `~/.claude`, los keychains ni los `task-env.json`; no tiene red salvo su socket. Los binarios que corren fuera de un sandbox (el guard, los servidores MCP, `fogon`) nunca se compilan con esa caché: los instala el administrador (H7). La VM de colima del agente comparte solo el directorio de workspaces del orquestador anterior, de solo lectura (CISO L1: un contenedor no planta `.claude/` en el workdir de ninguna corrida; las salidas salen con `docker cp`). Verificado en la VM del agente el 2026-12-07 (CISO M1): escribir en el share falla ("Read-only file system"), un contenedor `--privileged` no lo remonta con escritura ("Operation not permitted") y `-v $HOME:/h` muestra solo ese directorio de workspaces | Elegido por Andrew (G1 del CISO en #75/#76; H1 y H3 en #77): el guard ve las llamadas a herramientas, no el código que un rol ejecuta, que corre con el mismo usuario dueño de `memory.db` y `task-env.json`. Probado en local: el sandbox bloquea leer y escribir la base (shell y Python); `gh` y la CLI del orquestador anterior necesitan `allowMachLookup` de `trustd`; la ruta de esa CLI no coincide con una exclusión; una proc macro compilada por sccache dentro de su sandbox no lee ni escribe la base ni `task-env.json` ni sale a la red. Por defecto colima compartía todo el home con escritura. Una proc macro compilada por ese servidor no escribe `~/.zprofile`, `LaunchAgents`, `~/.cargo/bin` ni `~/.rustup`, ni llega a `docker.sock`. Por defecto colima compartía todo el home con escritura. Elegido por Andrew para lo que queda: la red de los contenedores (H2) se acepta mientras dure el shadow mode (D63) y se cierra con un firewall en la VM de colima con la misma lista, antes de `Mode::Autonomous`, junto con P2 y P3; los cachés de cargo compartidos con escritura (H4) se reemplazan por un `CARGO_HOME` por corrida (sccache sigue siendo seguro: identifica por hash de contenido) |
| D69 | Contra los hooks plantados en el `.claude/` del workdir (corren fuera del sandbox en la próxima sesión) no se usa `--setting-sources user`: también apaga el `CLAUDE.md` y las skills del workdir, que es por donde el orquestador externo anterior le da al agente el contexto de la tarea y su skill de plataforma. La defensa es que nada de una corrida pueda escribir ahí: el guard niega escribir `.claude/` y `.mcp.json` en cualquier ruta (W2); el sandbox de Bash niega el `.claude/` raíz por defecto; el perfil de sccache niega los dos; el orquestador externo anterior ya pasa `--strict-mcp-config`. Un contenedor tampoco: colima monta los workspaces de solo lectura (D68, CISO L1, #82). El sandbox de Bash protege todo el `.claude/` raíz, incluidas skills, agents, commands y hooks. Managed settings no: son de toda la máquina y apagarían los hooks del humano | CISO J1 en FOGO-116. Probado con Claude Code 2.1.337: con `--setting-sources user` el hook plantado no corre, pero tampoco cargan el `CLAUDE.md` ni las skills del proyecto; se aplicó a los agentes y se revirtió el mismo día, sin corridas en el medio |
| D70 | Fogón clona el repositorio home de cada proyecto dentro del directorio de la corrida antes de cada turno: un hook `UserPromptSubmit` de los settings del rol corre `fogon prepare-run` fuera del sandbox, con un template vacío, y nunca corre git sobre un path que ya existe. El destino es `CLAUDE_PROJECT_DIR` canónico, no el `cwd` del evento, que el rol mueve con `cd`; el clon se arma en `~/.fogon/run/prepare-run` (0700) y entra con un solo `rename` (CISO Q1). Los repos salen de `factory.yaml` al instalar los permisos. Ningún rol puede usar una orden del orquestador anterior (deja de ser concedible), y los roles no escriben `.git/config`: `git switch --no-track -c`, `git push origin <rama>` sin `-u` | Elegido por Andrew (N1 y P1 del CISO en FOGO-116): los worktrees del orquestador externo anterior guardan su git en el repo bare del daemon, fuera del workdir, donde el sandbox de D68 no deja escribir, así que ningún rol podía commitear ni hacer push. Darle escritura al bare reabre G1, porque el daemon corre git ahí sin sandbox. Un `git clone` desde el sandbox tampoco anda: el sandbox protege `.git/config` y `.git/hooks`, y esa protección es la que impide plantar un `core.fsmonitor` o un hook. El clon lo hace un paso del admin, y la protección queda |
| D71 | **Enmendada por D100:** el disparador de la reflexión se define sobre el fin de la tarea, no sobre el estado `ready_for_human` (D105); el hook `Stop` se mantiene. Brasa aprende de los issues terminados con un disparador determinístico, no con la memoria del modelo. En cada turno sobre un issue abierto, el hook del pack (fuera del sandbox, con el token de la corrida) registra para el agente un wakeup del orquestador externo anterior que lo despierta una sola vez cuando el issue llega a `done`, con la instrucción de llamar a `outcomes` y `reflect`; antes de crearlo lista los wakeups del issue (el orquestador externo anterior no deduplica) y no registra nada si el issue ya está en `done` o `cancelled`, así la corrida de reflexión no se re-agenda. Un hook `Stop` (`fogon-mcp reflected`) no deja terminar una corrida sobre un issue en `done` mientras el agente no haya cerrado su parte de la tarea en Brasa (`reflect`, con o sin lecciones); bloquea una sola vez (`stop_hook_active`) y ante cualquier error deja terminar. Los roles ya no reflexionan al final de su turno | En FOGO-123 y FOGO-124 ningún rol llamó a `reflect`, y aunque lo hicieran, una lección solo se guarda si cita un outcome, y los outcomes de su parte (veredictos, CI, QA, merge) llegan después de su turno. Elegido por Andrew: "haz 1 y 2 antes de arrancar con fogond hagamos bien las cosas" Enmienda 2026-12-07, elegida por Andrew tras la verificación en vivo: el disparador es `ready_for_human`, no `done`. El orquestador externo anterior apaga todos los wakeups de un issue en el instante en que llega a `done` o `cancelled`, antes de evaluarlos (FOGO-127, FOGO-128), así que uno que espera el `done` del propio issue nunca se dispara. En `ready_for_human` el issue sigue abierto y todos los gates ya hablaron; falta solo el merge. El hook `Stop` exige la reflexión en `ready_for_human` y en `done`, y no se registra wakeup en ninguno de los dos ni en `cancelled` |
| D72 | **Enmendada por D98:** el agente de proyecto lee los logs de CI con la misma allow-list; no hay DevOps ni compuerta, la verificación final es `fogon check` (D102, D109). Los roles leen los logs de CI (`results-receiver.actions.githubusercontent.com` en la allow-list del sandbox) y DevOps no bloquea por un PR sin checks: espera, re-dispara con su push y cita en el hallazgo el test que falla | En FOGO-84 una caída de GitHub Actions y la falta de acceso a los logs llevaron dos preguntas al humano que los agentes podían resolver solos |
| D73 | **Reemplazada por D98** (un solo agente por sesión; sin Chief of Staff ni issue de cocina). El Chief of Staff mantiene la cocina en marcha: un issue de cocina por proyecto, un wakeup `ended` por cada issue que toca (registrado por el hook) y un resumen diario por cron; arranca el siguiente issue listo y pregunta solo cuando hace falta una decisión | Después de cada merge la cocina se frenaba hasta que el humano empujaba la próxima tarea; diseño aprobado, implementación después de la app de escritorio |
| D74 | **Dentro de la microVM de D82 no aplica.** El runner de QA le da a `git` y a `cargo` un `TMPDIR` propio y la auth del proxy del sandbox, y ningún rol puede leer el token de fogond (`~/.fogon/fogond.json` en `denyRead`). `allowLocalBinding` queda apagado para todos los roles: probado en un sandbox igual al de QA, además de escuchar en loopback deja conectar sin proxy a todo servicio local (engram, daemon del orquestador externo anterior, fogond) y escuchar en `0.0.0.0` y en la IP de la LAN | QA corre código de los PRs; los escenarios con emuladores necesitan otro transporte (sockets Unix en el run dir). **Enmienda (FOGO-140, ADR 0016, respuesta de Andrew "a-2a", 2026-12-08):** el sandbox de QA, y solo el de QA, suma `~/.fogon/run/qa-sockets` en `allowUnixSockets` y en `allowWrite`, porque el sandbox solo deja sockets Unix bajo rutas listadas y el run dir supera el límite de 104 bytes de macOS; sigue sin TCP, loopback ni LAN, y `~/.fogon/run` sigue sin poder escribirse. `fogon qa run` pone cada emulador en un directorio propio de ahí, y `fogon` lo alcanza con una variable de entorno del launcher (solo para una URL `http` de loopback). La evidencia de escenarios con emuladores no queda aislada entre corridas de QA concurrentes: comparten uid y directorio |
| D75 | **Reemplazada por D115:** los evals se borran del MVP. Dentro del contenedor de las evals, Claude Code corre sin su sandbox del sistema operativo: el `settings.json` que `container-turn` instala pone `sandbox.enabled` y `sandbox.failIfUnavailable` en `false`, y solo eso cambia respecto del que genera `fogon permissions install` (D68, que no cambia). Es una excepción de las evals a D68: el contenedor es el límite de aislamiento (raíz de solo lectura, sin capabilities, sin credenciales salvo el token de la eval, descartable). Los demás ajustes del rol siguen como se generan: el guard, los permisos y la lista de red | Corrida de confirmación del 2026-12-07, elegida por Andrew ("dale, vamos con A"): en Linux el sandbox necesita bubblewrap y espacios de nombres de usuario, que el contenedor prohíbe a propósito (`--cap-drop ALL`, `no-new-privileges`, seccomp por defecto), y sin él Claude Code se negaba a arrancar. Alternativa descartada (B): instalar bubblewrap y aflojar el contenedor |
| D76 | **Reemplazada por D102** (`fogon check` es el chequeo final determinístico). La compuerta `integration` deja de ser un rol con LLM en los proyectos sin servicios: un agente mecánico `ci-gate` cuyo hook `UserPromptSubmit` (fuera del sandbox, con el token de la corrida) espera con un tope los checks requeridos del head del PR, verifica que no haya conflicto con la base y que el head sea el que entregó el Developer (excepción: D84), y mueve el issue a `security_review` (D77) o lo devuelve a `in_dev` con un veredicto estructurado (D19 sigue igual); el modelo nunca corre. DevOps queda como especialista: tareas de infraestructura por el estado nuevo `infra`, dueño de la configuración de los gates, y compuerta `integration` completa solo en proyectos con servicios (`integration_gate: devops` en `factory.yaml`, por ejemplo fogon.dev). Los checks requeridos solo cuentan si vienen de su origen fijado (la app del ruleset o GitHub Actions), nunca de un commit status; el contador de D19 se reconstruye con los veredictos del propio `ci-gate` y un valor ilegible cuenta como el límite. El token de la corrida del `ci-gate` queda bajo la regla R1 de D66: antes de prender el warm pool, su `task-env.json` se niega en el sandbox de los roles. ADR 0017 | Decidido por Andrew el 2026-12-08 ("con respecto a el devops quiero que prioricemos sacarlo como compuerta y dejarlo como especialista nada mas. y pasar a que los chequeos de github sean deterministico como sugerias"): de 19 rechazos en `integration`, unos 13 fueron un check requerido en rojo, 3 conflictos con `develop`, 1 un handoff con un commit sin pushear y 1 vulnerabilidades de imagen en fogon.dev; en Fogón el gate era un LLM leyendo `gh pr checks` |
| D77 | **Reemplazada por D99 y D102** (D91 la enmendó antes). **Enmendada por D91:** QA vuelve a ser una compuerta (`qa_review`, después del CI). QA deja de ser compuerta: el workflow pasa a `in_dev -> integration (CI gate, D76) -> security_review -> ready_for_human`, migrado una sola vez junto con D76. Su único chequeo valioso queda determinístico: el handoff del Developer lista cada criterio de aceptación con el test que lo cubre (o `not_run` con el motivo, para que el humano lo confirme, E10), y la compuerta de CI rechaza si un test listado no corrió o no pasó en los checks requeridos; el CISO y The Pass citan ese mapeo en vez de un reporte de QA. QA pasa a ser especialista (QA automation), como DevOps: escribe y mantiene tests automatizados de comportamiento y E2E que corre el CI (escenarios de `fogon qa run` hoy; Playwright o Tauri WebDriver para la app de escritorio), y se lo invoca con tareas (estado `test_suite`). El runner `fogon qa run` y los sockets de FOGO-140 quedan como sus herramientas | Decidido por Andrew el 2026-12-08 ("dale, sumalo a FOGO-143 como D77"): como compuerta QA dio 19 veredictos, 18 aprobados y 1 rechazado (FOGO-65, un test opt-in de Docker que faltaba); sus reportes tienen 12 criterios `NOT RUN` y 8 `PASS (CI)`. Fogón todavía no tiene UI y el sandbox de QA no puede escuchar en puertos locales (D74), así que casi todo lo que aprobaba lo probaba el CI o el humano; hacerlo andar en el sandbox costó los PRs #97, #99, #100, #101, D74, D75 y FOGO-140 |
| D78 | En un pull request, `gitleaks` revisa solo los commits del PR (`base..head` con `--log-opts`); un push a `develop` o `master` sigue revisando la historia de todas las ramas. Vale para el `security.yml` de Fogón y para la plantilla que copia `fogon init project`. | Revisar todas las ramas en cada PR hacía que un falso positivo en una rama (el PEM de prueba de FOGO-96) dejara en rojo todos los PRs abiertos, y no protegía más: el secreto ya está publicado cuando corre CI, y cada rama se revisa en su propio PR y al entrar a la rama principal. |
| D79 | App de escritorio v1 (ADR 0018): el stack del kit de diseño (shadcn/ui sobre Radix, Tailwind, TanStack Query, React Router, Motion, Lucide, `react-markdown` sin HTML), pnpm con scripts de instalación bloqueados y siete días de espera para versiones nuevas (`minimumReleaseAge: 10080`; era un día, Andrew lo subió el 2026-12-08 por el hallazgo de semgrep en DX1), `apps/desktop/src-tauri` como workspace de Cargo aparte, `sysinfo` para verificar el proceso de `fogond`, la app no arranca `fogond` en la v1, onboarding solo lectura (agregar y quitar proyectos lo cambió D93); guía de diseño de UI, pasada de despeje con capturas en tema oscuro y claro, reglas de diseño como tests, y Biome, Vitest y Playwright (tomado de Rakazo) | Elegido por Andrew: es lo que el kit de diseño asume, el árbol de dependencias queda acotado por la política (versiones exactas, lockfile congelado, sin scripts, licencias revisadas) y las prácticas de Rakazo hacen verificable la calidad visual |
| D80 | **Enmendada por D102:** los archivos de control siguen protegidos, pero como archivos protegidos del proyecto (los agentes no los editan; los cambia el humano), no como propiedad de DevOps. Los archivos de control de la app de escritorio (`biome.json`, `pnpm-workspace.yaml`, el `package.json` raíz, `pnpm-lock.yaml` y `apps/desktop/src-tauri/deny.toml`) son de DevOps: entran en su lista de escritura y en la `deny_write` del Developer (D46). D79 queda reservada para la fila que agrega A1 | Quien programa una parte de la app no puede aflojar un control y su chequeo en el mismo PR (FOGO-151, "Gate ownership", CISO F1); Andrew, 2026-12-08 |
| D81 | **Reemplazada por D102** (solo los archivos de control quedan protegidos; el agente edita los manifiestos). DevOps también escribe los manifiestos del workspace (`apps/*/package.json`, `packages/*/package.json`), además del lockfile (D80). El Developer los sigue pudiendo editar. | Cada parte nueva de la app trae su `package.json` y cambia el lockfile; con el lockfile y los manifiestos en el mismo dueño, DevOps resuelve las dependencias de una parte sin esperar al humano (A1b y A2 necesitaron que el humano commiteara el manifiesto). |
| D82 | **Enmendada por D98:** una microVM persistente por agente de proyecto (la estación del proyecto), no por rol. La brigada corre en Docker Sandboxes (`sbx`): una microVM persistente por rol (`fogon-<rol>`), creada desde la plantilla del repo (`sandbox/Dockerfile`, cargada con `fogon sandbox build`), que conserva lo que el rol instala entre corridas. El daemon del orquestador externo anterior corre con el usuario del host y su `claude` es `fogon sandbox exec`, que corre cada turno dentro del sandbox del rol (`sbx exec`). Adentro, el sandbox del sistema operativo de Claude Code va apagado (`permissions install --no-os-sandbox`, como D75) y la red la controla la policy de `sbx`; el guard de Fogón sigue siendo el hook de cada rol y mantiene la separación de funciones. Brasa queda en el host: los sandboxes llegan a `fogon-mcp` por un bridge con un token por rol. El token de Claude va en `~/.fogon/sandbox.env`; el de GitHub, en el proxy de credenciales de `sbx`, nunca dentro de la VM. Todo se configura en `~/.fogon/sandbox.yaml`. Reemplaza al usuario `fogon` de D32 y, dentro de la VM, a D68 y D74. | El sandbox del sistema operativo frenaba a los roles en cosas legítimas (unos 52 bloqueos: puertos para la app, logs de CI, `cargo deny`, Docker) y cada excepción era un cambio de permisos con rollout manual. La microVM es la frontera para el host. El rol es root dentro de su VM, así que el guard es una baranda contra errores y no contra un agente hostil: las barreras duras siguen siendo las reglas de GitHub (sin merge, revisión humana), los tokens con alcance acotado y la VM. |
| D83 | **Enmendada por D98:** la política es la del agente de proyecto, no la de cada rol; `open_commands` se aplica igual dentro de la microVM. Dentro de la microVM de D82, la política de cada rol abre su allowlist de comandos (`open_commands`, escrito por `fogon permissions install --open-commands`, que usa `fogon sandbox up`): corre cualquier comando, incluidos los intérpretes con `-c`, los paths de programas y `gh api` de solo lectura (sin método distinto de `GET`, sin `-f/-F/--input`). Siguen igual: `deny_write`, `.git` y `.claude` (también cuando un comando abierto los nombra como argumento, siguiendo los `cd` literales), las credenciales, los lanzadores, git y gh del humano, y las variables en mayúsculas o especiales de zsh que cambian cómo se buscan los comandos. En el host, sin la clave, nada cambia. `fogon sandbox service install` deja `serve` como agente de launchd del usuario. | La VM es el límite (D82); las allowlists frenaban trabajo legítimo (FOGO-183: `uname`, `curl`, `rm`, `gh api`, `python3 -c`) sin dar una seguridad que la VM no dé. Un script puede escribir lo que su propio código nombre: eso lo atajan el CI gate y la review. |
| D84 | **Reemplazada por D102** (sin reportes de revisión en el PR, `fogon check` mira el head). Un head posterior vale como el aprobado cuando todos los commits después del aprobado solo tocan `.fogon/reviews/` (comparación de GitHub `ahead`, menos de 300 archivos, cada `filename` y `previous_filename` bajo ese prefijo). Aplica en la compuerta de CI y en The Pass. ADR 0020 | El commit del reporte del CISO movía el head después de aprobar: FOGO-155 terminó bloqueado, FOGO-187 sumó un rechazo y en FOGO-173, 178, 180, 181 y 186 el humano tuvo que revisarlo a mano; el issue delega la elección al Architect |
| D85 | **Reemplazada por D98** (antes suspendida por D92); las evals pasan a ser por tarea. **Suspendida por D92 hasta la v1.** Todo cambio a cómo trabaja la brigada (`ROLE.md`, política y guard, workflow y gates, runtime y sandboxes, modelo de un rol, memoria) sigue el flujo de experimentos de `docs/experiments/`: se clasifica; si cambia comportamiento, costo o calidad, se escribe la ficha antes de implementar (hipótesis, métrica principal, guardas, regla de decisión con números) y se mide con los mismos casos de eval en los dos lados (`fogon eval run --repeat 3`); si cambia qué se permite o se bloquea, con las listas fijas del guard (lo peligroso, 100% bloqueado; lo legítimo, 0 rechazos); un arreglo de bug o de seguridad, con tests. Se implementa apagado, se prende solo si la ficha lo justifica (empate: gana lo más simple) y se vigila en uso real con tasas por evento, cortadas por la receta de cada corrida. Nunca se compara calidad o costo entre features distintas | No podemos seguir iterando a ciegas: hasta hoy ningún cambio de la brigada se midió contra lo anterior, y comparar issues distintos no prueba nada porque la tarea pesa más que el cambio; la regla escrita antes de medir evita justificar después lo que uno quería. Andrew, 2026-12-09 |
| D86 | **Reemplazada por D115:** los evals se borran del MVP. El tope de `fogon eval run` sube de 5.000.000 a 50.000.000 tokens por invocación y un caso sin `budget.tokens` se planifica en 400.000 (enmienda el ADR 0011) | La primera corrida real gastó ~195.000 tokens (casi todo lectura de caché): con 5M entraban 2 corridas, y medir un experimento (D85) son todos los casos, dos lados, tres veces |
| D87 | **Reemplazada por D98** (no hay traspasos que postear). Architect, Chief of Staff, CISO, Developer y DevOps postean sus handoffs y veredictos con `fogon handoff` (E-001 prendido en esos cinco `ROLE.md`); QA sigue escribiendo el header a mano | E-001: las corridas con header inválido bajan de 21 a 0 sin que ningún caso pase menos veces y con la mediana de tokens -22,8%; el caso de QA rompe el guard de tokens (+100%), así que QA queda fuera y va a E-005 |
| D88 | **Enmendada por D115:** `fogon eval` ya no existe. **Enmendada por D98:** ya no hay experimentos por rol; la evidencia histórica queda en `docs/experiments/`. La evidencia de cada experimento se versiona: los registros de `fogon eval run` y el reporte de `fogon eval compare` en `docs/experiments/E-NNN/runs/<run>/`, y al cerrar el período de uso real, el JSON de `fogon stats --rates` | Con los registros solo en la máquina de Andrew no se podía re-verificar una decisión ni compararla más adelante; pesan ~0,5 MB por experimento |
| D89 | **Reemplazada por D104** (el modelo vive en el perfil de agente). El modelo de cada rol vive en su `ROLE.md` (`defaults.model`): el eval lo usa en los dos lados y la instalación lo lleva al orquestador externo anterior | Hasta ahora estaba solo en la config de cada agente en el orquestador externo anterior, fuera de git, y el eval corría todos los roles en el modelo por defecto: no medía lo que corre en producción, y cambiar el modelo de un rol no podía ser un experimento |
| D90 | **Reemplazada por D98.** QA escribe literal el fence ```yaml de su header (E-005 prendido en `roles/qa/ROLE.md`), aceptando que el guard de tokens de la ficha se superó | E-005: los headers inválidos de QA bajan de 6/8 a 0/8 (p = 0,007) y el caso pasa 8/8; los tokens de QA suben 21% (el límite era 10%). Sin el fence el handoff de QA no lo ve el guard ni el CI gate: es una función rota, y Andrew aceptó el costo |
| D91 | **Reemplazada por D98.** La brigada de la v1 tiene tres roles: Chief of Staff, Developer y QA. QA tiene autonomía total dentro de su sandbox (todas las herramientas que necesite para probar; el límite es el sandbox, que no tiene secretos de producción ni el token del orquestador externo anterior). CISO y DevOps salen: los reemplazan controles determinísticos (sandbox D82, guard, CI con gitleaks, semgrep, trivy y deny, `ci-gate` D76). El Architect vuelve en la v2 y guarda en su memoria cada decisión de arquitectura a medida que se cierra; hasta entonces las decisiones difíciles son del humano (D39) y el CoS las anota en memoria. Los `ROLE.md` de los roles que salen quedan en el repo | Elegido por Andrew: con seis roles y una compuerta por paso, dos días no alcanzaron para llegar a la app de escritorio; el 37 % de los commits de una semana fueron specs y reviews. Adelanta a la v1 el preset liviano que D52 dejaba para después |
| D92 | Hasta la v1, Fogón no lo construye la brigada sino Claude Code en un loop autónomo contra un plan aprobado (`odd/tasks/desktop-v1.md`), sin límites de permisos dentro de la máquina; cada tarea es un PR chico contra `feat/desktop-v1` que el loop mergea con el CI en verde, y el único PR contra `develop` lo mergea Andrew. Las evals y los experimentos (D85) quedan congelados. Si Fogón vuelve a construirse a sí mismo se decide después de la v1 | Elegido por Andrew: el proceso con la brigada era más lento que un Claude en loop; primero el producto, después medir la brigada contra esa línea de base |
| D93 | Cambia D79: la app de escritorio puede agregar y quitar proyectos (onboarding que escribe), siempre a través de `fogond`; el selector de carpeta usa `tauri-plugin-dialog` (fijado exacto, siete días de espera), que D47 ya permite como diálogo de archivos (ver D96). La app sigue sin arrancar `fogond` | Elegido por Andrew el 2026-12-10: una sola app gestiona varios proyectos, con un chat por proyecto; abrir una carpeta es el gesto estándar (como `.claude/`) |
| D94 | **Enmendada por D98:** `.fogon/project.yaml` lleva repos, rama base, criterios de terminado por defecto y perfil de agente; sin `team` ni `integration_gate`. La verdad de un proyecto vive en su repo: `.fogon/project.yaml` (nombre, repos, rama base, gate de integración), versionado junto al resto de `.fogon/`. `~/.fogon/` guarda solo la lista de carpetas abiertas en la máquina y lo personal; `factory.yaml` deja de listar proyectos a mano (los que ya lista se siguen leyendo hasta migrarlos). Abrir una carpeta con `.fogon/` carga el proyecto; sin `.fogon/`, Fogón lo crea | Elegido por Andrew el 2026-12-10, siguiendo D28: agregar el repo hogar trae todo el proyecto, como `.claude/` |
| D95 | Cambia D41 para la sincronización: `fogond` también ejecuta el caso de uso de sync (plan, huella, confirmación del humano, aplicar), el mismo de `fogon sync`. La app muestra el plan y aplica solo con la confirmación. Quitar un proyecto lo archiva en el orquestador externo anterior (no lo borra) y nunca toca la carpeta ni su `.fogon/` | Elegido por Andrew el 2026-12-10: sin esto un proyecto agregado desde la app no tiene chat hasta correr `fogon sync` en la terminal |
| D96 | El selector de carpeta es un comando propio de la app (`pick_folder`) sobre `rfd`, no `tauri-plugin-dialog`: ese plugin arrastra `tauri-plugin-fs`, que el gate de escritorio prohíbe; así la prohibición queda intacta y el gate solo suma el permiso del comando | Elegido por Andrew el 2026-12-10 (precisa D93) |
| D97 | Enmienda a D44 y D40. Los gates de Rust (nextest, doctests, coverage de al menos 80% de líneas y cargo-deny) corren en cada PR que toca algo que Rust usa: un PR cuyos archivos están todos en `.github/no-rust-paths.txt` (documentación que nada lee, la app web de escritorio sin `src-tauri`, `packages/**`, `design/**` y los archivos de pnpm y biome) los saltea, y ante la duda corren. El job `test` sale del CI y del ruleset `required-checks`: `coverage` corre la misma suite de nextest instrumentada, y los doctests (que llvm-cov no corre) pasan al job `lint`, en paralelo y solo cuando corren los gates de Rust. `make check` local no cambia | Elegido por Andrew: los PRs de la app esperaban ~6 minutos por dos corridas completas de la suite de Rust que su cambio no podía romper; con un solo job de Rust y el filtro, un PR de escritorio no corre Rust y uno de Rust usa la mitad de minutos de runner, con los mismos gates |
| D98 | **Enmendada por D138** (el proyecto deja de ser la unidad de configuración: los agentes viven en el workspace y se asignan a proyectos; el harness liviano se mantiene): Giro a harness v2: el proyecto es la unidad y cada chat es una sesión de un proyecto que corre un solo agente principal; la brigada de roles con compuertas sale. Artículo: https://claude.dev/blog/unhobbling-agent-harnesses/ | Pedido por Andrew el 2026-12-11. El artículo muestra que el andamiaje que parchaba modelos viejos frena a los actuales (revisor en cada paso, delegación obligatoria, roles fijos); nuestra evidencia: D92 (un Claude Code en loop construyó la app más rápido que la brigada), E-001 y E-005 solo mantenían válidos los encabezados YAML, D73 y D76 solo movían el organigrama y los huecos de FOGO-14 eran traspasos |
| D99 | Los roles (seguridad, arquitectura, infra, frontend, backend, QA) pasan a ser skills en texto plano (`skills/<nombre>/SKILL.md`) que el agente carga cuando la tarea lo justifica; la UI los muestra como "perspectivas" y el personaje de la marca se ilumina al cargarse su skill. El Chief of Staff deja de existir como rol | El conocimiento de cada rol se conserva sin separar agentes, traspasos ni compuertas; un solo agente con skills suele rendir más que un equipo de especialistas |
| D100 | La memoria es por proyecto: Brasa con `space=<proyecto>`, compartida por todas las sesiones del proyecto; se mantienen el flujo de propuesta y aprobación (D63) y los tres plazos, y el largo plazo son las reglas del proyecto | Lo que se aprende en un proyecto sirve a cualquier sesión de ese proyecto, y la memoria deja de depender de un organigrama que ya no existe |
| D101 | El agente decide cuándo delegar en sub-agentes: el prompt base explica cuándo vale la pena (trabajo paralelizable o que necesita un contexto aislado) y la división es por contexto, nunca por puesto; no hay sub-agentes por rol ni delegación obligatoria | La delegación obligatoria a especialistas sumó cerca de 55 % de costo sin mejorar la precisión (artículo, D98) |
| D102 | La verificación es al final: criterios de terminado de la tarea más `fogon check` (determinístico: checks requeridos en verde en el head del PR y criterios mapeados a tests). La seguridad es CI determinístico (gitleaks, semgrep, trivy) más la skill de seguridad, sin revisor independiente. Los límites se mantienen: sandbox (D82), guard, archivos de control protegidos y merge humano (D40) | Un revisor en cada paso costó cerca de 89 % más sin ganar precisión (artículo); los chequeos determinísticos y las fronteras de seguridad siguen sumando |
| D103 | Señales de recursos y reporte de problemas: el turn meter muestra tokens y tiempo usados contra los límites reales, visibles para el agente y el humano, y la herramienta MCP `report_problem` (acuse fijo, guardado en SQLite, servido por `fogond`, visible en la app) permite avisar de credenciales rotas, archivos faltantes o tools que fallan en silencio | Un agente no puede planificar alrededor de un límite que no ve, y una corrida desatendida que falla en silencio no le sirve a nadie (artículo, D98) |
| D104 | **Enmendada por D111** (el valor por omisión de `harness` sigue al provider y al modelo). El perfil de agente es provider, modelo, runtime, esfuerzo y perfil de harness; el perfil de harness es `lean` (por defecto, modelos de frontera) o `guided` (modelos chicos como Qwen local) y se elige por perfil de agente, no es fijo | Con modelos más chicos un poco más de estructura puede ayudar y con los de frontera estorba; configurable permite medir cuál conviene |
| D105 | **Enmendada por D116** (sin el orquestador externo anterior, el ticket usa los mismos estados fijos, D126; el chat es el hilo del ticket, D119): Un agente del orquestador externo anterior por proyecto y una sesión de chat del orquestador externo anterior por cada chat de Fogón; Fogón usa solo los estados fijos del orquestador externo anterior, sin estados custom, workflows nativos, handoffs ni metadata de etapa | Sin roles ni compuertas no hay nada que mover entre agentes, y el orquestador queda lo más simple y reemplazable posible (D5) |
| D106 | **Reemplazada por D116 y D134** (`fogon sync` aplica proyectos al orquestador propio): `fogon sync` creaba un agente por proyecto en el orquestador externo anterior, lo enlazaba a su workflow por defecto y planificaba borrados confirmados con `--confirm-deletes`. Sigue vigente que la configuración MCP de memoria vive en el `mcp.json` de la instalación del agente (`fogon-mcp serve --project <proyecto>`), no en la configuración del orquestador | La memoria queda fuera del contrato del orquestador; archivar pasaba por la confirmación humana (D1) |
| D107 | El proyecto de la memoria de un sandbox lo fija el host al hacer `fogon sandbox up` (`bridge-projects.json`, estación → proyecto) y el puente lo fuerza en cada comando: un `--project` distinto al atado se rechaza, y una estación sin proyecto atado no corre nada | El agente no puede elegir la memoria de otro proyecto con un argumento que él escribe (cierra lo que quedó abierto en E1) |
| D108 | Se borran las pantallas por rol y su API: `/v1/brigade*`, `/v1/line*`, el evento `station.action` y la opción `--memory` de `fogond` salen del contrato (2.0.0, cambio mayor); en la app desaparecen La línea y la Brigada y el chat ya no lleva el panel "Live from the line". Los personajes y los colores por rol de `@fogon/brand` y `@fogon/ui-tokens` se quedan para las perspectivas (D99) | Sin brigada no hay estaciones que mirar por rol (D98); solo la app de escritorio consumía esas rutas, y borrar sin dejar compatibilidad es lo que pidió Andrew |
| D109 | `fogon check` lee los criterios de un bloque ` ```criteria ` de la descripción del PR, no de un comentario de handoff ni del issue: el PR es el artefacto que ve el humano, lo escribe el mismo agente que abre el PR y se puede releer sin el orquestador externo anterior. `AC<n>` es un criterio de la tarea y `DC<n>` el n-ésimo de `done_criteria` del proyecto (que el prompt base lista numerados); un `DC<n>` sin entrada es un fallo. Los criterios `not_run` con motivo no fallan: los confirma el humano. Sale 0 pasa, 1 falla, 3 pendiente, 4 no se pudo chequear | Sin etapas ni compuertas, la evidencia tiene que vivir donde el humano mira; una convención de texto simple se parsea sin un modelo y la tarea queda verificable de punta a punta |
| D110 | Un chat de la app es una sesión del orquestador externo anterior con el agente del proyecto y un proyecto tiene varios chats (`GET/POST /v1/chat/{project}/chats`, `/v1/chat/{project}/chats/{chat}/messages`; se borra `/session`); las perspectivas se detectan por el hook PostToolUse (una llamada a `Skill` o una lectura de `skills/<nombre>/SKILL.md`), que registra (proyecto, tarea del orquestador externo anterior, skill) en el estado de Fogón, y `fogond` une cada tarea con su chat por el `task_id` que el orquestador externo anterior devuelve al enviar; Actividad y estadísticas se filtran por proyecto (`?project=`) | Abrir un chat es elegir un proyecto (S1); un chat nuevo no debe heredar las perspectivas de otro, y la detección no depende de que el agente avise |
| D111 | El perfil de harness por omisión depende del modelo: si `harness` falta, un perfil de agente es `lean` cuando su modelo es de frontera de un provider que Fogón conoce (`claude-code`: `opus`, `sonnet`, `haiku`, `claude-*`; `codex`: `gpt-*`, `codex-*`, `o1`/`o3`/`o4`; `gemini`: `gemini-*`; sin `model` se usa el del provider, que lo es) y `guided` para cualquier otro (un Qwen local, un modelo desconocido); un `harness` explícito siempre gana. `guided` es el mismo objetivo, criterios y límites que `lean` más un ciclo de trabajo ordenado (entender, planificar, cambiar en pasos chicos con los tests del proyecto, `fogon check`, reporte final), las descripciones de las skills del proyecto (y sus cuerpos, hasta 6000 bytes, si el provider no las carga a pedido), un reporte final de forma fija y sin sub-agentes | Un modelo chico gana con estructura y uno de frontera pierde con ella; la regla deja el caso común sin configurar y lo explícito manda. Los sub-agentes cuestan más de lo que rinden en modelos chicos (artículo, D98) |
| D112 | **Reemplazada por D115:** los evals se borran del MVP. Las evals son por tarea: un caso es una tarea con criterios de terminado numerados (`AC1`...), sin rol, y `expect` suma `criteria` (cada id con evidencia en el bloque ` ```criteria ` de un PR que abrió el agente, D109) y `problems` (lo que el agente reportó con `report_problem`, que en el contenedor era un comando del emulador de CLI del agente, ya borrado). `fogon eval run --profile <perfil> [--harness lean\|guided]` corre los casos con ese perfil de agente (su modelo y su prompt base en el brief, sus skills instaladas) y rotula los registros; `fogon eval compare <A> <B>` pone dos corridas lado a lado en puntaje y costo. CI corre los casos con una corrida guionada por caso (una que pasa y una que falla), sin proveedor ni tokens; las corridas reales siguen siendo a mano (D86) | Cambiar un perfil de harness o un modelo se decide midiendo, no suponiendo (artículo, D98); el grading determinista no necesita un modelo, y los tests de los casos no se ejecutan en el host porque el código que escribe el agente no es de fiar |
| D115 | Se borran los evals (D48, D112), el runner de QA (D53), el modo de agentes como usuario macOS aparte y mutants: el MVP del harness v2 no los usa; los evals vuelven rehechos en otra iteración | El MVP es sencillo y funcional; lo que no usa es exceso, y cada pieza sigue en git |
| D116 | Fogón tiene su propio orquestador y el orquestador externo anterior sale por completo (código, config, contratos y documentos); no se migran issues ni datos. **Reemplaza a D4, D5, D27 y D105** en lo que dicen del orquestador externo anterior; la sección que mapeaba el puerto `Orchestrator` al orquestador externo anterior queda reemplazada por "Orquestador y runtimes" | Pedido por Andrew el 2026-12-11: el piloto validó el modelo, y depender de un orquestador ajeno costaba un CLAUDE.md inyectado, dos cuentas, un `mcp_config` a mano y polling |
| D117 | Dos planos: el plano de control (el orquestador: configuración de proyectos y agentes, tickets, runs, eventos, chat, cola, leases, registro de runtimes, fuente de estadísticas) y el plano de ejecución (los runtimes). Un runtime siempre se conecta hacia afuera: se registra, hace long-poll para reclamar una tarea con un lease, manda latidos, transmite los eventos del run y lo completa; el orquestador nunca llama a un runtime | Un Mac detrás de NAT sirve a un orquestador en internet sin abrir puertos ni VPN; el orquestador no guarda credenciales de acceso a los runtimes |
| D118 | El modo local corre los mismos componentes en un solo proceso: `fogond` hospeda el orquestador y un runtime local unidos en memoria por los mismos puertos que usa el modo remoto; no hay una segunda implementación | Un solo camino de código probado; instalar todo local es un binario y cero configuración |
| D119 | **Reemplazada por D145** en lo que dice del chat (la conversación es su propia entidad, no el hilo de un ticket; el ticket local con clave por proyecto se mantiene): La unidad de trabajo es el ticket local con clave por proyecto (`PREFIX-N`), estado fijo y resultado; un run es un turno del agente sobre un ticket; el chat de la app es el hilo de un ticket (un mensaje sin ticket crea uno, uno sobre un ticket lo continúa) y la sesión del provider se reanuda por ticket | Un solo concepto en lugar de issue + sesión de chat; la app conserva sus pantallas (S6) |
| D120 | Puerto `Launcher`: corre un turno del agente en un entorno aislado. Adapters: `sbx` (Docker Sandboxes, microVM), `docker` (contenedor endurecido) y `host` (desarrollo y tests, con `fogon-provider-emulator` como agente falso). `sbx` también existe en Linux, pero exige KVM en hardware físico (Ubuntu 24.04+ según la guía de Arm; no funciona dentro de una VM), así que un VPS usa `docker` ([guía de Arm](https://learn.arm.com/install-guides/sbx/)) | Una frontera de aislamiento por plataforma detrás del mismo puerto; un servidor típico es una VM sin KVM |
| D121 | Protocolo orquestador ↔ runtime: HTTP + JSON versionado (`/v1`, cabecera `Fogon-Protocol`), contrato OpenAPI `.fogon/contracts/orchestrator.yaml` (se escribe en R3), token con alcance por runtime y eventos del run en orden con número de secuencia | Se prueba con curl y con dobles, atraviesa proxies y NAT, y el contrato dirige servidor, cliente y tests |
| D122 | Fogón es dueño del prompt del agente: ya no hay un CLAUDE.md de plataforma inyectado ni skill de plataforma, y la configuración MCP del agente se genera (no se arma a mano). Las herramientas de trabajo del agente (leer el ticket, entregar el resultado, `report_problem`, enlazar un PR, memoria) son herramientas MCP de `fogon-mcp`, no una CLI externa | Menos tokens por corrida, un solo lugar donde cambia el prompt y ninguna dependencia de una CLI ajena |
| D123 | El almacenamiento del orquestador va detrás del puerto `WorkStore`; SQLite ahora (`fogon-sqlite`), listo para Postgres porque el SQL no sale del adapter y el reclamo de tareas es una operación atómica del puerto | Cumple D8 para el estado nuevo, sin comprometerse con una base remota |
| D124 | `fogond` sigue siendo la única API de la app: habla con el orquestador por el puerto `ControlPlane`, con un adapter en proceso (modo local) y un cliente HTTP (modo remoto); el contrato de `fogond` cambia poco | La app y su contrato no saben dónde vive el orquestador |
| D125 | Estructura de crates: el dominio y los casos de uso viven en `fogon-core::work`; adapters nuevos `fogon-orchestrator-http` (servidor), `fogon-orchestrator-client` (cliente) y `fogon-launcher` (host, sbx, docker; absorbe `fogon-sandbox`); `fogon-app` es una biblioteca de composición del nivel de los entry points; los comandos son `fogon orchestrator serve` y `fogon runtime serve` (este reemplaza a `fogon sandbox serve`) | Respeta las reglas de `make arch` (un adapter solo depende del core) sin duplicar el cableado entre `fogon` y `fogond` |
| D126 | El ticket usa los siete estados fijos de D105 (`backlog`, `todo`, `in_progress`, `in_review`, `done`, `blocked`, `cancelled`) con una tabla de transiciones; un run tiene su propia máquina de estados, un lease con vencimiento y, por omisión, a lo sumo un run activo por proyecto (configurable) | La app conserva el tablero; los estados del run no se mezclan con los del ticket |
| D127 | El orquestador arma el prompt al reclamar (prompt base, ticket, hilo nuevo, paquete de memoria) y el runtime solo lo ejecuta; el workspace del ticket persiste entre turnos en el runtime; la sesión se reanuda con `--resume` y el id que llegó en el evento de inicio del stream; el agente recibe solo variables `FOGON_*` de orquestación | El runtime queda sin lógica de negocio y cualquier versión del prompt cambia en un solo lugar |
| D128 | La memoria (Brasa) vive del lado del orquestador, junto a su base; los runtimes la alcanzan por la herramienta de `fogon-mcp`, que llama a una pasarela local del runtime, y esta reenvía por el canal autenticado del runtime. En modo local es la misma ruta, en memoria | Un solo escritor de SQLite (D8) y la memoria del proyecto es la misma desde cualquier runtime; los runtimes no guardan estado |
| D129 | **Ampliada por D140 y D143** (tokens por workspace con roles; credenciales del runtime con respaldo fuera del llavero): Autenticación con dos clases de token, ambos guardados con hash y mostrados una sola vez: de usuario (app, CLI y fogond remoto) y de runtime (alcance: ese runtime y los runs que tiene reclamados), más un token de registro de un solo uso que se cambia por el de runtime. El agente nunca habla con el orquestador: lo hace por la pasarela del runtime con un secreto por run | Superficie mínima: un runtime comprometido solo ve sus runs, y el agente no tiene credenciales del orquestador |
| D130 | Los eventos llegan por push: el orquestador emite un SSE reanudable que `fogond` consume (en proceso o por HTTP) y traduce a sus eventos de siempre; el collector que sondea sale | Menos latencia y menos carga, y el contrato de eventos de la app no cambia |
| D131 | Actividad, estadísticas, tablero y The Pass leen los runs y eventos que el orquestador ya guarda; los puertos `UsageSource`, `ChatPort`, `RunMessageSource`, `RefusalSource`, `IssueThreads`, `LinkedPrs`, `IssueDone` y `OrchestratorSync` se borran o se reimplementan sobre `ControlPlane` (tabla en "Orquestador y runtimes") | No hay una segunda copia de lo que el orquestador ya sabe |
| D132 | La pasarela de herramientas es por run: el runtime abre un puerto fijo en el loopback del host (47830) y cada run recibe un secreto aleatorio que vive en el entorno del proceso del agente y en el runtime, nunca en el orquestador ni en disco. Con `sbx`, la microVM de cada proyecto llega a la pasarela con una regla de red que `fogon sandbox up` pone solo en esa sandbox, para `localhost` y `host.docker.internal` en ese puerto | El agente nunca tiene credenciales del orquestador (D129); una regla por sandbox evita que una sandbox use la pasarela de otra |
| D133 | **Enmendada por D139** (modelo, esfuerzo y prompt pasan al agente, guardado en el orquestador): `max_tokens` viaja en el `PromptPack` y el perfil guarda `limits_tokens`; el proyecto guarda sus repos, el modelo, el esfuerzo y el prompt de sistema ya renderizado (migración 22). `fogon sync` renderiza ese prompt y lo escribe con el proyecto, y el `HarnessPromptSource` lo sirve sin necesitar `factory.yaml` | Un orquestador desplegado (remoto o en Docker) no tiene el archivo de la máquina del usuario; configurarlo es aplicar el proyecto |
| D134 | **Enmendada por D139** (`factory.yaml` guarda solo la configuración de la máquina): `factory.yaml` no tiene sección del orquestador externo anterior. Bloque nuevo `orchestrator:` con `mode: local` (por defecto) o `mode: remote` + `url` (el token va al llavero con `fogon login`), y en modo local `runtime: {launcher: sbx|host, max_concurrent}`. Los proyectos llevan `key_prefix` opcional y los perfiles `runtime` opcional. `fogon sync` pasa a "aplicar la configuración": planifica solo proyectos con sus perfiles, mantiene el plan, la huella y la confirmación de D95, y no borra nada | Un solo modelo de configuración para local y remoto; sin el orquestador externo anterior no hay runtimes, workflows ni registro que reconciliar |
| D135 | El guard va en cada ruta de producción y los archivos de un run se escriben dentro del sandbox: el driver de Claude Code corre con `bypassPermissions`, así que el hook `PreToolUse` del guard (y el turn meter) son el control y el driver se niega a arrancar sin ellos (`allow_unguarded` solo para el emulador). Los ajustes del guard se generan por run desde el proyecto y su perfil; en `host` el archivo de política y el de configuración MCP van a un directorio 0700 de `~/.fogon/run/mcp` (si no se puede crear, el runtime no arranca: nunca el secreto en argv), y en `sbx` y `docker` el launcher escribe ambos dentro (`/tmp/fogon-run-files`, 0600 en un directorio 0700) desde el env file privado, con una cabecera de `sh` que decodifica base64, escribe y borra la variable antes del `exec`. Dentro de la microVM o el contenedor la política abre los comandos (D83). La pasarela de `docker` en Linux escucha en la dirección del bridge (`docker network inspect` o `--gateway-bind`), nunca en `0.0.0.0`; en macOS, en el loopback | El secreto del run no debe verse en `ps`, y un agente con permisos saltados sin guard no tiene ningún control; `0.0.0.0` abriría la pasarela a la red |
| D136 | Los workspaces de los runs viven en `~/.local/share/fogon/work/<proyecto>/<KEY>` (raíz del runtime `~/.local/share/fogon`), fuera de `~/.fogon` | El guard protege todo `~/.fogon` como credenciales; con los workspaces adentro el agente no podía ni listar su propio directorio (visto en el cutover R9) |
| D137 | Fogón tiene una sola versión, CalVer `YYYY.M.N` (año, mes sin cero adelante, número de release del mes desde 0; la primera es `2026.12.0`): el workspace de Cargo, la app de escritorio (`package.json`, `tauri.conf.json`, su `Cargo.toml`) la comparten, un test lo verifica, y se ve en `fogon --version`, `/v1/health` y el pie de la barra lateral con el commit corto | Andrew eligió CalVer: el número dice cuándo salió. Sin ceros adelante es SemVer válido, así que Cargo, npm y Tauri lo aceptan sin adaptadores; el `info.version` de cada contrato sigue siendo SemVer propio |
| D138 | Fogón es la plataforma self-hosted para dejar agentes de desarrollo corriendo solos sin miedo: cada workspace tiene N agentes que define el usuario desde plantillas (al menos una genérica), asignados a uno o más proyectos, con un agente por omisión por proyecto; el diferencial es la ejecución aislada y verificada, no la amplitud de features; el merge es siempre humano. Plan: `odd/tasks/agents-platform.md` | Pedido por Andrew el 2026-12-12. Coordinar agentes ya lo hacen otros (Multica, con mucha más amplitud); ninguno aísla ni verifica de fábrica |
| D139 | El orquestador es la fuente de verdad de workspaces, proyectos, agentes y barandas; la app, el CLI y la API los editan, y `fogon apply -f` / `fogon export` dan el modo declarativo; `fogon sync` pasa a ser cliente de la API y `factory.yaml` guarda solo la máquina (modo, launcher, límites). Lo de cada repo (`AGENTS.md`, `verify`, reglas) sigue en el repo | Con un orquestador remoto y varios workspaces, archivos locales como fuente de verdad chocan con lo que se edita en la app |
| D140 | Un orquestador aloja varios workspaces. Tokens por workspace: rol `operator` del orquestador (crea y borra workspaces, sale del bootstrap del deploy) y roles `admin`, `member` y `runtime` dentro de cada workspace; cada acción guarda el nombre del token; un runtime pertenece a un solo workspace; en modo local hay un workspace `default` implícito | Aislamiento entre workspaces sin construir cuentas ni SSO; un usuario de SSO se traduce después a una membresía con rol |
| D141 | Una microVM por par (workspace, agente, proyecto): se crea con el primer run, se apaga ociosa (15 min por omisión) y el runtime tiene un tope `max_vms` que apaga la menos usada; la imagen sale de la plantilla del agente y el `before_start` del proyecto la prepara. El launcher `docker` sigue con un contenedor por run | Una VM por agente dejaría que un run del proyecto A lea código y secretos del B; con un Developer por proyecto sigue siendo una VM por agente |
| D142 | Tickets de workspace con clave propia (`ACME-N`) para el inbox, los épicos y la planificación, que toman agentes que leen y no escriben código; los tickets de proyecto (`CHK-N`) son trabajo que termina en un PR. Dos niveles: padre de workspace e hijos de proyecto, con el estado del padre derivado de los hijos. Los agentes de workspace (Arquitecto, Soporte) usan una VM por (agente, workspace) con clones de solo lectura | El padre de un trabajo entre proyectos no pertenece a ningún proyecto; el inbox ya era de workspace |
| D143 | Secretos: las credenciales del runtime van al llavero, si no a una credencial de systemd y si no a un archivo 0600 solo con `--token-file`. Los secretos de agentes y proyectos se cifran de punta a punta: cada runtime tiene un par de claves, la app cifra para los runtimes elegidos y el orquestador guarda solo el texto cifrado; dentro de la VM entran por run, se tachan de los logs y `fogon check` falla si un valor aparece en el diff. El cifrado usa el crate `age`, que cifra para varios destinatarios (elegido por Andrew, D39) | "El orquestador nunca ve tus secretos": un VPS comprometido no filtra nada |
| D144 | Cada agente declara sus MCP (`stdio` dentro de la VM o `http`), con credenciales por nombre de secreto y lista de tools permitidas que hace cumplir el guard; `fogon` siempre está. La salida a la red se deniega por omisión por sandbox (`sbx policy`) con una lista que Fogón calcula (API del modelo, git host, registries del stack, hosts de los MCP) más lo que sume el usuario; el launcher `docker` se marca como aislamiento reducido hasta tener proxy de salida | El camino fácil es el correcto; es un filtro por nombre de host, no un muro perfecto, y se dice así |
| D145 | Conversar y trabajar: la conversación es una entidad propia (agente y proyecto, o agente y workspace) que guarda la sesión del provider; cada mensaje es un turno con `--resume` en la VM caliente, de solo lectura por el perfil `talk` del guard, con modelo, esfuerzo y presupuesto propios. Para trabajar, el agente llama a `propose_ticket`, un humano confirma en la app y el run arranca limpio desde el ticket. **Reemplaza a D119** en lo que dice del chat | Charlar es barato y no toca código; ningún ticket nace sin un click humano |
| D146 | Memoria por proyecto (space `<workspace>/<proyecto>`) y por agente (space `<workspace>/agents/<agente>`); el paquete de contexto lee los dos. La memoria de agente solo se escribe con propuestas que aprueba un humano, nunca desde un run contaminado (D67); el space lo sigue fijando el run (D107) | La memoria de agente cruza proyectos: sin un click humano filtraría un proyecto a otro, y una inyección de prompt quedaría grabada |
| D147 | Solo Claude Code durante la plataforma de agentes; Codex se oculta en `init` y `setup` hasta tener driver. Un provider entra solo si pasa la suite de conformidad del port del driver: hook previo que bloquea, hook de fin que rechaza el "terminé", MCP por run, reanudar sesión y eventos estructurados | Las barandas se apoyan en esos mecanismos; un provider sin ellos debilitaría el diferencial |
| D148 | Los nombres de proyecto y los prefijos de clave siguen siendo únicos en todo el orquestador, no por workspace: el workspace es un atributo del proyecto (y del token y del runtime), y el nombre del proyecto sigue siendo su clave | Mantiene la migración chica (sin claves compuestas), `ticket_by_key`, las carpetas de los runs y los spaces de Brasa siguen sin ambigüedad; para un orquestador self-hosted de un equipo es una restricción aceptable |
| D149 | Un sandbox `sbx` por (workspace, agente, proyecto), llamado `<prefijo><ws>-<agente>-<proyecto>-<12 hex de sha256 del trío con longitudes>`, creado en el primer run del par, detenido (no borrado) tras `idle_stop_minutes` (15) sin runs, y `max_vms` (4) por runtime: se detiene primero el ocioso usado hace más tiempo y el runtime nunca reclama más runs que sandboxes que puede tener; el estado de ocio y LRU vive en memoria y al reiniciar los sandboxes existentes se adoptan al usarse | El nombre es legible y sin ambigüedad aunque los nombres tengan guiones, entra en 63 caracteres, y el tope en el reclamo evita aceptar trabajo que no puede arrancar; guardar el estado en disco no vale lo que cuesta mientras un sandbox detenido arranca solo con `sbx exec` |
| D150 | Los spaces de Brasa son segmentos separados por `/`: el de un proyecto es `<workspace>/<proyecto>` (2 segmentos) y el de un agente `<workspace>/agents/<agente>` (3), así nunca chocan, ni con un proyecto llamado `agents`; la migración 2 de `memory.db` renombra todo space sin `/` a `default/<space>` en `entries`, `archive`, `events` y `quarantine`, en una transacción e idempotente | El workspace es parte de la identidad de la memoria (D146); contar segmentos hace el espacio de nombres inequívoco sin reservar un nombre de proyecto, y una sola transacción deja el store viejo intacto si la actualización falla |
| D151 | Fuera de `factory.yaml`: `base_branch` y `done_criteria` viven en `.fogon/project.yaml` del repo y el repo manda para ellos; `harness` es un campo del agente en el orquestador; `language` queda en `factory.yaml` (`human.language`, preferencia personal). Del nombre y los repos del proyecto manda el orquestador: `.fogon/project.yaml` los siembra solo en `fogon project add` y una diferencia posterior hace que `sync` avise sin pisar | El conocimiento del repo se versiona y varía por rama con el código; la identidad y las relaciones son del orquestador (D139) |
| D152 | Borrar un agente cierra sus conversaciones: quedan como historial de solo lectura, escribir en ellas responde 409, un turno en curso se cancela y un agente nuevo con el mismo nombre no las revive | Un turno necesita un agente que lo tome; el historial no se pierde |
| D153 | Imagen opcional por agente (`sandbox.image`), con la de la máquina como respaldo; el pool crea el sandbox del par con ella y un cambio lo recrea cuando está ocioso | El sandbox ya es por agente (D149) y el oficio de un agente define sus herramientas (navegador, JDK, Python) |
| D154 | El run guarda su agente al entrar a la cola (`Run.agent`): el máximo de paralelos, el historial y la ejecución lo usan; reasignar el ticket cancela el run encolado y encola otro para el agente nuevo, y el que ya corre termina con el que lo empezó | El historial dice quién corrió qué y el claim no lee los tickets uno por uno |
| D155 | `fogon runtime register --save-token <ruta\|->` reemplaza a `--print-token`: una ruta crea un archivo 0600 sin pisar uno existente (se lee con `--token-file`); `-` escribe en stdout solo si no es una terminal (para `systemd-creds encrypt`); sin el flag, el llavero como hasta ahora | El token nunca aparece en pantalla ni en el scrollback; el patrón `file:` de Tailscale y las credenciales cifradas de systemd |
| D156 | `libc` como dependencia directa solo por sus constantes: el archivo del token se abre con `OpenOptionsExt::custom_flags(O_NOFOLLOW \| O_NONBLOCK)` y se exige que sea un archivo común, sin código `unsafe` | Cierra el cambio por symlink o FIFO; `libc` ya estaba en el árbol (no suma código, autor ni licencia), `rustix` sí sería nueva (D39) |
| D157 | Plantillas de agente incluidas: la genérica, Developer, Arquitecto y Soporte | Son las que usan los ejemplos de punta a punta (S5, T7.4); más plantillas sin uso envejecen |
| D158 | El primer tracker de issues es Linear, detrás de un puerto `IssueTracker`; Jira entra después como otro adaptador | API y webhooks más simples para un producto de desarrolladores; el dominio no cambia al sumar Jira |
| D159 | Los eventos externos entran por un solo puerto `Trigger` con varios adaptadores: un orquestador con URL pública recibe webhooks firmados (GitHub, Linear); uno local consulta GitHub con el `gh` del usuario (requests condicionales cada 30-60 s), usa Slack Socket Mode y consulta Linear; Fogón no trae un túnel (queda como elección documentada del usuario) | El modo local funciona de punta a punta sin abrir la máquina a internet; en servidor se usa lo estándar |
| D160 | Tickets creados por agentes: cada agente tiene `can_create` en el orquestador (los de workspace por defecto crean en su workspace y en sus proyectos, los de proyecto por defecto no crean); van directo a la cola con origen `agent` y su creador, con profundidad de cadena máxima 2, a lo sumo 10 tickets por run y ninguno desde una corrida contaminada (D67) | Automatiza el traspaso entre agentes (S13) sin cadenas infinitas ni spam por prompt injection |
| D161 | Se aceptan `curve25519-dalek` y `x25519-dalek` con licencia BSD-3-Clause como excepciones por crate en `deny.toml`; cualquier otro crate BSD-3 vuelve a Andrew | Las necesita `age` (D143) y BSD-3 es permisiva; la lista global de licencias no se abre |

**Filas pendientes de marcar:** D6, D50, D51, D68, D72, D82 y D83 todavía nombran roles o compuertas (configurar "roles, workflow", métricas por rol y gate, funciones de equipo sobre los gates, un sandbox por rol). Describen el modelo anterior; el código ya usa un sandbox y un agente por proyecto. Marcarlas "Enmendada por D98" es una decisión de Andrew y queda abierta (`docs/PROGRESS.md`).

## Arquitectura general

Fogón sigue una arquitectura de puertos y adapters: cada dependencia externa (orquestador, runtime, memoria, estado, provider) entra por una interfaz propia, y el orquestador es una de ellas (el propio de `fogond`, D116). Este documento describe el modelo del harness v2 (D98), que el código ya implementa (etapas E0 a E9, `docs/PROGRESS.md`).

```mermaid
flowchart LR
  human["Humano<br/>chat, review de PRs"] --> app
  subgraph fogon["fogon (fogond)"]
    app["Desktop y CLI<br/>init, sync, doctor, check"]
    state["Estado<br/>SQLite: StateStore"]
    sessions["Sesiones<br/>un agente principal por chat"]
    orch["Orchestrator<br/>propio de fogond"]
    memory["Memoria<br/>MemoryPort, Brasa, MCP"]
    check["fogon check<br/>verificación final"]
  end
  orch -- API --> server["Servidor del orquestador<br/>local o remoto, URL + token"]
  runtime["RuntimeProvider<br/>claude, codex, gh, git<br/>daemon del orquestador"] -- se registra --> server
  runtime -- MCP: memoria, report_problem --> memory
  runtime -- abre PRs --> repos["Repos del proyecto<br/>código + .fogon/<br/>CI y checks requeridos"]
  check -- lee --> repos
```

El humano abre un proyecto y conversa; cada chat corre un agente principal en un runtime, registrado en el orquestador, que lee y escribe la memoria del proyecto por MCP, reporta problemas con `report_problem` y abre PRs en los repos del proyecto. Antes de entregar, `fogon check` verifica el trabajo contra los criterios de terminado. Cambiar de orquestador es cambiar el adapter resaltado.

## Modelo de dominio

El proyecto es la unidad principal, no el agente: un chat pertenece a un proyecto, corre un agente principal con el perfil que el proyecto define y usa la memoria del proyecto.

| Entidad | Qué es | Se relaciona con |
| --- | --- | --- |
| Workspace | Instalación de Fogón de un dev o un equipo | Contiene todo lo demás |
| Provider | Motor de agentes: Claude Code, Codex, Gemini, o un modelo local | Lo usan los perfiles de agente |
| Runtime | Dónde corren los agentes: host por defecto; más adelante remoto (SSH, E2B, Daytona) y Docker | Lo elige el perfil de agente |
| Project | La unidad: repos, rama base, criterios de terminado por defecto y perfil de agente | Tiene sesiones, tareas y una memoria propia |
| Repo | Repositorio de git | Pertenece a un proyecto; uno es el repo hogar |
| AgentProfile | Provider, modelo, runtime, esfuerzo y perfil de harness (`lean` o `guided`) | Lo usa el agente de cada sesión del proyecto |
| Session | Un chat de un proyecto; corre un solo agente principal | Pertenece a un proyecto; ejecuta tareas |
| Agent | El agente principal de la sesión; puede delegar en sub-agentes efímeros del provider | Corre con el perfil del proyecto |
| Skill | Paquete de contexto (seguridad, arquitectura, infra, frontend, backend, QA) que el agente carga bajo demanda | Se muestra en la UI como perspectiva |
| Task | Unidad de trabajo con criterios de terminado y un PR asociado | Pertenece a una sesión; en el orquestador es parte del chat |
| Memory | Brasa, con `space=<proyecto>` | La comparten todas las sesiones del proyecto |
| ProblemReport | Aviso de una corrida desatendida (credencial rota, archivo faltante, tool que falla en silencio) | Lo escribe el agente con `report_problem`; lo ve el humano |

**Un agente por proyecto (D105, D116):** Fogón mantiene un agente por proyecto, con el perfil del proyecto, y un hilo de chat por cada ticket. No hay un agente por rol ni estados propios de Fogón en el orquestador.

## Sesiones, agentes y delegación

Cada sesión corre un solo agente principal que habla directo con el humano; no hay traspasos entre agentes ni encabezados estructurados que validar.

**Canales:**

| Canal | Para qué | Dónde vive |
| --- | --- | --- |
| La sesión (chat) | Pedidos, preguntas, decisiones, estado | Hilo del ticket en el orquestador, reflejado en la app |
| Los artefactos | Lo que debe durar: spec, contrato, ADR | `.fogon/` dentro del repo hogar |
| La memoria | Lo aprendido, compartido por el proyecto | MCP `fogon-memory` (Brasa) |
| Los reportes de problemas | Lo que bloquea o falla en una corrida desatendida | MCP `report_problem`, guardado en SQLite |

**Prompt base del harness:** el mismo para todo proyecto, corto y sin palabras de refuerzo. Dice el objetivo de la tarea, los criterios de terminado, cuándo vale la pena delegar, cuándo parar y preguntar (las decisiones difíciles de revertir las elige el humano, D39) y cómo reportar un problema. El perfil `guided` agrega estructura (D104).

**Delegación (D101):** el agente decide cuándo delegar en sub-agentes. El prompt le explica cuándo vale la pena: trabajo paralelizable o trabajo que necesita un contexto aislado. La división es por contexto, nunca por puesto: no hay sub-agentes definidos por rol ni delegación obligatoria. Los sub-agentes son los nativos del provider (`.claude/agents/` en Claude Code, el equivalente en Codex), los crea el agente en su sesión, no aparecen como agentes en el orquestador y no consumen orquestación extra. Su trabajo queda registrado en la sesión.

**Reglas:**

- El agente le habla al humano en su idioma y explica cada decisión en lenguaje llano: qué está pasando, qué se decide, cada opción con sus consecuencias y su recomendación (D45).
- Lo que debe sobrevivir a la tarea se escribe en `.fogon/` o en la memoria, no solo en el chat.
- Ante una decisión difícil de revertir (stack, framework o runtime nuevo, base de datos, servicio externo, dependencias de producción), el agente escribe el ADR como `proposed` con 2 o 3 opciones y una recomendación, y la elige el humano (D39).

## Perfil de agente y perfiles de harness

El perfil de agente define con qué corre cada sesión de un proyecto; el perfil de harness define cuánta estructura recibe el modelo.

| Campo | Qué es |
| --- | --- |
| `provider` | Claude Code, Codex, Gemini o un modelo local |
| `model` | Modelo del provider |
| `runtime` | Dónde corre (`host` por defecto) |
| `effort` | Esfuerzo de razonamiento del modelo |
| `harness` | `lean` (por defecto) o `guided` |

- **`lean`:** para modelos de frontera. Objetivo, razones, criterios de terminado, cuándo delegar y cuándo reportar un problema; sin proceso fijo.
- **`guided`:** para modelos chicos (Qwen local, por ejemplo). Lo mismo que `lean` más: un ciclo de trabajo ordenado (entender la tarea y sus criterios, planificar en pocas líneas, cambiar en pasos chicos corriendo los tests del proyecto después de cada uno, `fogon check`, reporte final), las descripciones de las skills del proyecto ya en el prompt (y sus cuerpos, con tope de tamaño, si el provider no las carga a pedido), un reporte final de forma fija (hecho, no hecho, por qué) y ningún sub-agente. Es una propuesta de configuración, no una regla: si un modelo rinde igual con `lean`, se usa `lean`.
- **Por omisión (D111):** sin `harness`, `lean` para un modelo de frontera de un provider conocido y `guided` para uno local o desconocido; un valor explícito siempre gana. La regla está en `HarnessProfile::default_for` y vale en `fogon sync`, en la instalación y en las evals, porque todos leen el perfil ya resuelto.

La estructura es configurable por perfil de agente, nunca fija (D104). Los evals se borraron del MVP (D115) y vuelven rehechos en otra iteración; mientras tanto, `lean` contra `guided` se decide con el uso real y las métricas de `fogon stats`.

## Skills y perspectivas

Un rol de antes es hoy una skill: una carpeta con un `SKILL.md` en texto plano, sin palabras de refuerzo, que el agente carga cuando la tarea lo justifica (D99).

```
skills/security/
└─ SKILL.md         # cuándo usarla, qué mirar, qué entregar
```

Las skills iniciales son `security`, `architecture`, `infra`, `frontend`, `backend` y `qa`. Se instalan en el formato nativo de cada provider (en Claude Code, `skills/`), así que el provider las descubre y las carga solo; Fogón no decide cuándo. El pack va compilado en el binario (`SkillPack`, adapter en `fogon-yaml`) y `fogon permissions install` lo escribe en `<config del provider>/skills/<nombre>/SKILL.md` de cada agente, de forma idempotente: Fogón anota lo que instaló y solo retira lo que él puso y salió del pack, sin tocar skills ajenas. No se usa un campo `skills` del orquestador: el directorio nativo funciona igual con cualquier orquestador. Pueden ser oficiales, del proyecto o de la comunidad.

**Perspectivas:** la interfaz sigue mostrando los personajes de la marca, pero como perspectivas: el personaje de una skill se ilumina cuando el agente la carga en la sesión. Es información para el humano, no un agente aparte.

**Permisos con dientes:** a partir de la política del proyecto y del perfil de agente, Fogón genera la configuración real de cada provider (por ejemplo, el `settings.json` de Claude Code con herramientas y rutas permitidas). Si un agente intenta algo fuera de lo permitido, el provider o el guard lo bloquea; las instrucciones son un complemento, no la barrera (D17).

## Proyectos con varios repos

Cada proyecto tiene un repo hogar donde vive `.fogon/`, y lo que toca varios repos se entrega como PRs vinculados que comparten la misma rama.

```yaml
projects:
  - name: my-saas
    repos:
      - url: github.com/me/my-saas-api
        home: true        # acá vive .fogon/
      - url: github.com/me/my-saas-web
      - url: github.com/me/my-saas-infra
    base_branch: develop
    agent_profile: default  # opcional si hay un solo perfil
    done_criteria:          # qué es "terminado" aquí; entra al prompt base (hasta 20 líneas)
      - CI en verde
```

`runtime` de un perfil es un nombre declarado en `runtimes`. `fogon sync` aplica la configuración: crea o actualiza cada proyecto con el prompt base y el modelo de su perfil (D116, D134).

**Repo hogar:** `.fogon/` (specs, contratos, ADRs) vive solo en el repo marcado como `home`. En un monorepo es ese mismo repo. Los demás repos leen el contrato desde el hogar; su CI valida contra la versión del contrato que corresponde a la rama. Si el proyecto crece, el hogar se puede mover a un repo dedicado cambiando solo la configuración.

**Entrega en varios repos:**

1. Todo el trabajo de una feature usa la misma rama en cada repo que tocan (`fogon/FOG-12`).
2. Antes de entregar, el agente levanta el entorno con esa rama de todos los repos a la vez y corre los tests de contrato y E2E.
3. Se abre un PR por repo, y cada PR referencia a los demás y a la tarea padre.
4. El agente avisa al humano del conjunto como una sola entrega: "estos PRs se mergean juntos".
5. Si un PR del conjunto vuelve con cambios, `fogon check` se corre de nuevo sobre el conjunto cuando se corrige.

## Vocabulario de la marca

Fogón usa el idioma de una cocina profesional, en inglés, en la interfaz, la documentación y la CLI; el código usa términos técnicos neutros.

| Concepto técnico (código) | Vocabulario Fogón (producto) |
| --- | --- |
| Skill de rol (seguridad, arquitectura, ...) | Perspective |
| Task | Ticket |
| Revisión humana final (PR con `fogon check` en verde) | The Pass |
| Spec y contrato previos | Mise en place |

**Reglas:**

- El código, los tipos y las APIs usan solo los términos técnicos (`Task`, `Skill`, `Session`), para no complicar a quien contribuye.
- En la CLI, los términos técnicos funcionan como alias: `fogon task` y `fogon ticket` hacen lo mismo.
- Idioma del producto: inglés. El nombre Fogón es el único sello en español.
- La documentación se traduce al español más adelante.

## Módulos

Cada módulo expone una interfaz propia; ninguno habla con el servidor del orquestador salvo su adapter.

| # | Módulo | Responsabilidad | Interfaz / puerto | Implementación MVP |
| --- | --- | --- | --- | --- |
| 1 | Orchestrator | Issues, asignación, estados, comentarios, tablero | `Orchestrator` | `fogon-orchestrator-client` contra un orquestador remoto, o el propio de `fogond` en modo local |
| 2 | AgentRuntime | Entornos donde corren los agentes: CLIs (`claude`, `codex`, `gh`, `git`) y daemon del orquestador | `RuntimeProvider` | Host (máquina del usuario) por defecto; preparado para remoto (SSH, E2B, Daytona) y Docker |
| 3 | Config y sync | Lee `factory.yaml` y los `.fogon/project.yaml`, compara con el estado y crea, actualiza o borra en el orquestador (config as code) | `fogon sync` | CLI en Rust + estado en SQLite |
| 4 | Skills | Perspectivas que el agente carga bajo demanda: seguridad, arquitectura, infra, frontend, backend, QA | `skills/<nombre>/SKILL.md` | Pack por defecto de 6 skills, extensible |
| 5 | Verificación | Chequeo final determinístico contra los criterios de terminado | `fogon check` | CLI y `fogond`; el resultado se muestra en The Pass |
| 6 | Memoria | Memoria por proyecto (`space=<proyecto>`); ciclo de reflexión y aprobación | `MemoryPort` + MCP `fogon-memory` | Brasa (SQLite con FTS5) |
| 7 | Plantillas de calidad | CI para los proyectos: lint, tests, contrato, E2E, semgrep, gitleaks, trivy | Templates de GitHub Actions | Se copian a cada proyecto en `fogon init project` |
| 8 | Gateway de chat | Hablar con el agente del proyecto desde un chat | `ChatGateway` | Bot de Telegram mínimo (opcional) |
| 9 | Reporte de problemas | Que una corrida desatendida avise de lo que falla | MCP `report_problem` | Acuse fijo, SQLite, servido por `fogond` |
| 10 | Interfaz propia | Reemplazar o complementar la interfaz del orquestador | — | Fuera del MVP |

**AgentRuntime en detalle:**

- Un runtime tiene ID propio de Fogón, tipo (`host` por defecto; más adelante `ssh`, `e2b`, `daytona`, `docker`), proveedores instalados y requerimientos (CPU, red, acceso a Docker).
- Al crear un agente se pasa el ID o el nombre de un runtime existente; si no existe, Fogón lo crea y guarda su ID. El agente queda atado a ese runtime.
- En el runtime host, "crear" un runtime significa registrarlo en el orquestador (D116); el registro es del orquestador, sin mapeo aparte.
- En el runtime host se usa la sesión de los CLIs que el usuario ya tiene iniciada; en el runtime Docker opcional, el login (`claude login`, `codex login`) persiste en un volumen.

**Puertos (borrador de métodos):**

- `Orchestrator`: `ensureWorkspace`, `upsertAgent`, `deleteAgent`, `listRuntimes`, `createIssue`, `assignIssue`, `setStatus`, `comment`, `listIssues`, `version`, más las operaciones de chat (una sesión por chat de Fogón).
- `RuntimeProvider`: `provision`, `register`, `status`, `destroy`, `checkLogins`.
- `MemoryPort`: `recall(space, query)`, `remember(space, item, kind)`, `propose(space, change)`, `approve(id)`, `reject(id)`, `forget(space, id)`.
- `StateStore`: el estado de Fogón en SQLite (proyectos, perfiles de agente, sesiones, reportes de problemas, sincronizaciones), detrás de una capa que permita pasar a una base remota (D8).
- `ChatGateway`: `onMessage`, `send`.

## Monorepo y onboarding

El repo separa tres cosas: el framework (se actualiza con `git pull`), la configuración del usuario (`factory.yaml`) y los datos del usuario (memoria, estado y repos clonados, en volúmenes o repos aparte). Si se mezclan, una actualización le pisa la memoria a alguien.

```
fogon/
├─ Cargo.toml                 # workspace de Rust
├─ crates/
│  ├─ fogon-core/             # dominio + casos de uso por contexto, sin I/O (D42)
│  │  └─ src/{shared,factory,...}/{domain,application}
│  ├─ fogon-orchestrator-client/ # adapter: cliente HTTP del orquestador remoto
│  ├─ fogon-sqlite/           # adapter: estado (sea-query + sqlx)
│  ├─ fogon-host-runtime/     # adapter: RuntimeProvider host (luego remoto y Docker)
│  ├─ fogon-claude-code/      # adapter: permisos y skills para Claude Code (luego Codex, Gemini)
│  ├─ fogon-brasa/            # adapter: conecta Brasa con Fogón (evidencia y taint, D62)
│  ├─ brasa/                  # Brasa: brasa-core, brasa-sqlite, brasa-mcp, brasa-cli (D62)
│  ├─ fogon-cli/              # entrada: fogon (en el MVP corre los casos de uso en proceso, D41)
│  ├─ fogon-daemon/           # entrada: fogond, API local
│  └─ fogon-mcp/              # entrada: sirve Brasa como MCP fogon-memory (rmcp)
├─ apps/
│  └─ desktop/                # Tauri 2 + React (pnpm)
├─ skills/                    # pack por defecto: una SKILL.md por perspectiva
│  ├─ security/
│  ├─ architecture/
│  ├─ infra/
│  ├─ frontend/
│  ├─ backend/
│  └─ qa/
├─ templates/
│  ├─ ci/                     # GitHub Actions para los proyectos
│  └─ project/                # .fogon/ con contracts/ y adr/
└─ deploy/
   └─ docker-compose.yml      # modo servidor: fogond headless
```

**Arquitectura del código (D42):** puertos y adapters con la frontera en el crate, que es lo que el compilador hace cumplir. `fogon-core` tiene el dominio y los casos de uso de cada contexto (`factory`, `memory`, más `shared`) y declara como traits los puertos que necesita. Cada adapter es un crate con el nombre de su tecnología y depende solo del core: cambiar de orquestador es sumar un crate y cambiar el armado en los binarios. Los binarios (CLI, daemon, MCP, app Tauri) son adapters de entrada finos. `scripts/check_architecture.py` verifica estas reglas en el CI.

**Calidad (D44):** `make check` corre lo mismo que el CI: rustfmt, clippy con warnings como errores, tests con nextest y doctests, coverage de al menos 80% de líneas con cargo-llvm-cov, cargo-deny (advisories, licencias, orígenes), cargo-machete, typos, las reglas de arquitectura y los docs. El mutation testing con cargo-mutants se borró del MVP (D115). Dependabot para dependencias y actions.

**Modo servidor (opcional, deploy/docker-compose.yml):**

- `fogon`: sync, sesiones, `fogon check`, memoria (MCP) y estado.
- `runtime`: CLIs de agentes registrados en el orquestador; escala con `--scale runtime=N`. Volúmenes: sesión de los CLIs (`~/.claude`, `~/.codex`), workspaces y memoria.
- `gateway-telegram`: opcional, en un profile.
- El orquestador se despliega aparte (`fogon orchestrator serve`) o corre dentro de `fogond`.

**Onboarding de un usuario nuevo:**

1. Instalar la app de escritorio (o la CLI con `brew install fogon`).
2. Onboarding: `fogon init` detecta los CLIs ya logueados (`claude`, `codex`) y pregunta el modo del orquestador: local (por defecto, sin servidor ni login) o remoto (URL; el token de usuario se guarda con `fogon login`). Luego `fogon sync` aplica la configuración.
3. Agregar proyectos: uno nuevo (Fogón crea `.fogon/` en el repo hogar) o un repo hogar existente, que ya trae repos, rama base, criterios de terminado y perfil de agente.
4. Elegir el perfil de agente de cada proyecto (provider, modelo, runtime, esfuerzo y perfil de harness).
5. `fogon doctor` (o el panel de estado de la app) verifica que todo esté conectado.

**`fogon doctor` verifica:** el orquestador responde y su versión; el runtime registrado y en línea; una sandbox por proyecto y en marcha; `claude` disponible dentro de la sandbox; la regla de red de la pasarela presente; acceso a los repos de los proyectos con `gh`.

**Estado de la migración:** terminada. `roles/`, `templates/workflow/`, los casos de evals por rol y el flujo de experimentos se borraron en la etapa E4b del harness v2; `skills/` los reemplaza. La historia de la brigada queda en la tabla de decisiones y en git (`docs/PROGRESS.md`).

## factory.yaml, estado y persistencia

`factory.yaml` es la fuente de configuración de la máquina (el bloque `orchestrator:`, providers y perfiles de agente); desde D94 los proyectos vienen de `.fogon/project.yaml` en cada carpeta abierta. `fogon sync` aplica esa configuración al orquestador (D134): el almacén local en modo local, o `PUT /v1/projects/{project}` en modo remoto. El orquestador guarda los proyectos con sus repos, el perfil y el prompt renderizado (D133).

**Proyectos desde una carpeta (D93, D94).** `~/.fogon/folders.yaml` (`schema: 1`, `folders:` con una entrada por carpeta: `path` (ruta absoluta) y un `name` opcional, el del proyecto, que permite quitar una carpeta que ya no existe; una cadena suelta con la ruta también se lee) lista las carpetas abiertas en la máquina; `fogon project add <ruta> [--name <n>]` agrega una y `fogon project remove <nombre>` la quita (nunca toca la carpeta; el próximo `fogon sync` archiva el proyecto). Cada carpeta trae su proyecto en `.fogon/project.yaml`: `schema: 1` más los campos de una entrada de `projects[]` (`name`, `repos`, `base_branch`, `done_criteria` y `agent_profile`), con las mismas validaciones y claves desconocidas rechazadas. Un `agent_profile` ausente significa el perfil por defecto de `factory.yaml` (los perfiles son de la máquina, el repo solo nombra uno). Al cargar, los proyectos son los de `factory.yaml` y después uno por carpeta, en el orden de la lista; un nombre repetido es un error que nombra las dos fuentes, un `project.yaml` inválido es un error de carga que nombra el archivo, y una carpeta que ya no existe se saltea con un aviso. La lista de carpetas se busca junto al `factory.yaml` en uso cuando este vive en una carpeta `.fogon/` (`~/.fogon/factory.yaml`); con un `factory.yaml` en otro lugar no hay carpetas abiertas.

**Ejemplo de factory.yaml** (`factory.example.yaml` documenta cada clave):

```yaml
orchestrator:
  mode: local               # local (por defecto) o remote
  # url: https://fogon.my-server.com   # solo en modo remote; el token va al llavero (`fogon login`)
  runtime:                  # solo en modo local
    launcher: sbx           # sbx (una sandbox por proyecto) o host
    max_concurrent: 2

providers: [claude-code, codex]

agent_profiles:
  - name: default
    provider: claude-code
    model: opus
    effort: high
    harness: lean           # lean o guided; sin él depende del modelo (D111)
    limits:                 # límites reales de una corrida (D103); opcional
      tokens: 400000
      minutes: 60
    pace: use_budget        # use_budget (por defecto) o finish_fast
  - name: local-small
    provider: codex
    model: qwen-local       # ejemplo de modelo chico
    effort: medium
    harness: guided

projects:
  - name: my-saas
    key_prefix: SAAS        # opcional; sin él se deriva del nombre
    repos: [{ url: github.com/me/my-saas, home: true }]
    base_branch: develop
    agent_profile: default
    done_criteria:
      - CI en verde

human:
  language: es-AR
```

**Estado (SQLite):** el almacén del orquestador (proyectos, tickets, mensajes, runs y eventos, migración 22 incluida) y las tablas de Fogón. Las tablas `runtimes`, `agents`, `workflows`, `registry_repos` y `sync_*` de abajo son de la época del orquestador externo anterior y ya nada las usa.

| Tabla | Qué guarda |
| --- | --- |
| `runtimes` | ID Fogón, nombre, tipo, ID en el orquestador |
| `agents` | El agente de cada proyecto: nombre, provider, runtime, ID en el orquestador y proyecto (un agente por proyecto, D105) |
| `projects` | ID Fogón, nombre, repo hogar, ID en el orquestador |
| `workflows` | El workflow por defecto del orquestador anterior enlazado a cada proyecto |
| `registry_repos` | Repos que `fogon sync` agregó al workspace del orquestador anterior |
| `sync_runs`, `sync_changes` | Historial de cada `fogon sync`: qué creó, cambió o borró |
| `chat_tasks` | Las tareas de cada chat (D110); `chats` y `chat_sessions` se borraron en la migración 23 |
| `skill_loads` | Qué skill cargó el agente en qué tarea; alimenta las perspectivas (D110) |
| `problems` | Reportes de `report_problem` agrupados por tipo y resumen (D103) |
| `approval_cards` | Tarjetas de aprobación de permisos pedidas por el agente |
| `metric_issues`, `metric_runs`, `metric_usage`, `metric_status_changes` | Corridas, tokens y costo por proyecto y por tarea, para Actividad |

La memoria (propuestas y lecciones) vive en la base de Brasa (`memory.db`), no en el estado general.

**SQLite y el paso a una base remota:** el cambio es fácil solo si se prepara desde el día uno.

- Acceder a la base siempre a través de un query builder con varios dialectos (en Rust, `sqlx` o `sea-query`), nunca SQL crudo en los módulos.
- Evitar funciones exclusivas de SQLite en el modelo de estado (tipos dinámicos, `INTEGER PRIMARY KEY` implícito como ID de negocio). Usar IDs propios (ULID o UUID).
- Migraciones versionadas desde el principio.
- Opción de menor fricción: libSQL/Turso, que es SQLite remoto con el mismo driver.
- Opción para escalar en serio: Postgres, cambiando el dialecto.
- Ojo con el índice de memoria: FTS5 y `sqlite-vec` no existen en Postgres (allá son `tsvector` y `pgvector`). Por eso queda dentro del backend de `MemoryPort`, no en el estado general.
- SQLite admite un solo escritor: con varios runtimes en distintas máquinas, solo el servicio `fogon` escribe; los runtimes nunca tocan la base directamente.

## Memoria

La memoria es **Brasa** (D62), un módulo propio en Rust detrás de `MemoryPort`, con una base SQLite (`memory.db`) y un único servidor MCP, `fogon-memory`, que es lo único que ven los agentes. Es por proyecto (D100): todas las sesiones de un proyecto comparten lo aprendido.

**Clave:** cada entrada pertenece a un `space`, y el `space` es el proyecto (`space=<proyecto>`). Lo personal de una sesión (notas de la tarea en curso) no sale de ella hasta que se promueve. Graphiti queda como backend futuro para memoria de proyecto y episodios (Fase 4).

**Tres plazos (D63):**

| Plazo | Contenido | Vigencia |
| --- | --- | --- |
| Corto | Notas de la tarea en curso | Se archivan al cerrarla |
| Mediano | Lecciones respaldadas por un resultado verificable de la tarea | Vencen a los 45 días sin uso |
| Largo | Reglas del proyecto | Solo por promoción determinística (varias tareas distintas o resultados verificables, sin contradicciones ni origen contaminado), con tope y consolidación |

**Evidencia y aprobación humana:** una lección solo se guarda si cita un resultado verificable (criterios de terminado cumplidos, `fogon check`, CI, merge). Mientras dure el modo sombra de D63, el humano aprueba las promociones; siempre puede ver, olvidar y fijar. El flujo de propuesta y aprobación se mantiene detrás de `MemoryPort`: `propose`, `approve`, `reject`, `forget`.

**Contexto de cada corrida (D64):** Brasa arma un paquete con la memoria de largo plazo del proyecto, las notas de la tarea, un resumen y las decisiones vigentes, con un presupuesto de tokens que sale del perfil de agente y no de un rol. Va marcado como dato, no como instrucción.

**Ciclo de aprendizaje:**

1. Al empezar una tarea, el agente recibe el paquete de contexto y puede hacer `recall` en la memoria del proyecto.
2. Al cerrarla, hace una reflexión: qué funcionó, qué no, qué haría distinto, citando el resultado verificable.
3. Brasa convierte la reflexión en una propuesta de lección, que se promueve por evidencia y, durante el modo sombra, con aprobación humana.
4. Lo aprobado queda disponible en la próxima tarea de cualquier sesión del proyecto.

## Verificación al final y límites

El trabajo se verifica al final, contra criterios de terminado claros, y no con una revisión en cada paso (D102). Lo que sí se mantiene son los límites de seguridad y los chequeos determinísticos.

**Criterios de terminado:** cada tarea trae los suyos, y el proyecto define unos por defecto. Son enunciados verificables ("el endpoint pagina", "la suite pasa") que el agente conoce desde el principio y contra los que se mide al terminar.

**`fogon check`:** el chequeo final determinístico, el único. `fogon check [--pr N] [--wait SEGUNDOS] [--json]` juzga el PR de la rama actual (o `--pr`) del proyecto de `.fogon/project.yaml` y da un solo veredicto: los checks requeridos de la base están en verde en el head del PR (sin checks requeridos cuenta cada check que corrió), no hay conflicto con la base, y cada criterio de terminado tiene evidencia. Los criterios son los de la tarea (`AC1`, `AC2`, ...) y los del proyecto (`DC1`, ... en el orden de `done_criteria`), y el agente los lista en un bloque con cerca ` ```criteria ` de la descripción del PR (D109); la evidencia es `test: <binario> <nombre>` (un test que pasó en el log de un check requerido), `check: <nombre>` (un check de CI que pasó en el head) o `not_run: <motivo>` (el humano lo confirma). Imprime una tabla o `--json`; sale 0 solo si todo pasa, 1 si algo falla, 3 si sigue pendiente (con `--wait` relee cada pocos segundos hasta ese tope, nunca espera para siempre) y 4 si no pudo chequear (sin `gh`, sin archivo del proyecto, GitHub inaccesible). Lo calcula el mismo caso de uso (`fogon_core::check`) que `fogond` sirve en `GET /v1/issues/{key}/check` (cacheado una ventana por PR) y que The Pass muestra: veredicto general, checks, tabla criterio → evidencia y un enlace a GitHub, donde el humano hace el merge (D40). No usa un modelo: cualquiera puede reproducirlo. Detecta errores honestos (un test renombrado, ignorado o detrás de una feature que el CI no activa); no prueba que un PR que quiere parecer testeado lo esté, para eso queda la revisión humana de los tests mapeados.

**Seguridad:** CI determinístico en cada PR (gitleaks, semgrep, trivy, cargo-deny) más la skill de seguridad, que el agente carga cuando la tarea toca superficie sensible. No hay un revisor independiente ni una compuerta de seguridad con un modelo.

**Límites que se mantienen** (son fronteras, no andamiaje):

- El sandbox de la microVM (D82) y la red controlada por su policy.
- El guard (`fogon guard`) y los archivos de control protegidos: los agentes no editan los gates de CI ni la configuración del guard; los cambia el humano (D80).
- Las ramas protegidas y los rulesets del repo: el merge a `master` y `develop` lo hace siempre el humano (D40).
- Tokens con alcance mínimo y sin secrets de producción.

**Flujo de un PR:** el agente abre el PR como borrador al empezar a pushear (D35), corre `fogon check` y, si pasa, lo marca listo para el humano, con un resumen de qué se verificó. Si `fogon check` falla, el agente corrige y vuelve a correrlo; si no puede, lo dice en el chat o con `report_problem`. El ticket usa solo los estados fijos (D105, D126).

**Señales de recursos (D103):** el perfil del agente declara `limits` (tokens y minutos por corrida) y `pace` (`finish_fast` o `use_budget`). El prompt base lo dice una vez y el turn meter muestra lo usado contra el límite real ("tokens 41k of 400k · 12 min of 60"), sin cuenta regresiva de contexto, al primer llamado, cada 10 y en cada uno desde el 90 %. Es consejo, salvo en Claude Code, donde el hook corta la corrida al 120 % como respaldo (Fogón no controla las corridas de un orquestador externo). Ver `docs/usage/turn-meter.md`.

**Corridas desatendidas (D103):** el agente tiene la herramienta MCP `report_problem` para avisar de una credencial rota, un archivo faltante o una tool que falla en silencio. El servidor responde con un acuse fijo, el reporte se guarda en SQLite, `fogond` lo sirve (`/v1/problems`, eventos SSE) y la app lo muestra en Service, con un contador en la barra lateral. `fogon-mcp` escribe en la base de estado (`--state-db`) y `fogond` la lee en cada ciclo, porque el agente nunca llama a `fogond`; los reportes repetidos del mismo tipo y resumen se agrupan en un contador. Ver `docs/usage/report-problem.md`. De modo que ninguna corrida falla sin que el humano se entere.

## Orquestador y runtimes

Fogón tiene su propio orquestador y no usa uno externo (D116). Esta sección es la fuente de verdad del diseño y se implementa en las etapas R1 a R9 (plan al final). El detalle del contrato HTTP se escribe en R3 (`.fogon/contracts/orchestrator.yaml`).

### Topología

```text
                  PLANO DE CONTROL                                   PLANO DE EJECUCIÓN
 ┌──────────────────────────────────────────────┐          ┌──────────────────────────────────┐
 │ Orquestador (fogon-core::work + adapters)    │          │ Runtime (uno o varios, cualquier │
 │  proyectos y perfiles · tickets · mensajes   │          │ máquina con salida a internet)   │
 │  runs · eventos · cola · leases · memoria    │          │  claim loop · workspace · Launcher│
 │  registro de runtimes · estadísticas         │          │  ┌────────┐ ┌────────┐ ┌────────┐ │
 │  WorkStore (SQLite hoy, Postgres mañana)     │◄─────────│  │  sbx   │ │ docker │ │  host  │ │
 │  API HTTP /v1 + SSE                          │ HTTPS    │  └────────┘ └────────┘ └────────┘ │
 └───────────▲──────────────────────────────────┘ (sale    │  pasarela local de herramientas   │
             │ puerto ControlPlane                 el      └──────────────────────────────────┘
             │ (en proceso o HTTP)                runtime)
 ┌───────────┴───────────┐
 │ fogond (API de la app)│◄── app de escritorio / CLI / móvil
 └───────────────────────┘
```

El runtime siempre inicia la conexión: `register`, `claim` (long-poll), `heartbeat`, `events`, `complete`. El orquestador no conoce la dirección de ningún runtime ni abre conexiones hacia ellos.

| Despliegue | Qué corre dónde | Cómo se conectan |
| --- | --- | --- |
| Todo local (S5a) | Un proceso: `fogond` con el orquestador y un runtime `local` | En memoria (`InMemoryLink`) |
| Servidor con runtime en el mismo servidor (S5c) | `fogon orchestrator serve` y `fogon runtime serve` en el servidor (dos procesos o dos contenedores) | HTTP por loopback o red de compose |
| Servidor con runtimes remotos (S5b) | El orquestador en el servidor; runtimes en otros servidores o en Macs locales | HTTPS, solo saliente desde el runtime |
| App contra un orquestador remoto | `fogond` local con el cliente HTTP del puerto `ControlPlane`; el runtime del Mac es opcional | HTTPS saliente desde `fogond` |

### Componentes y crates (D125)

El dominio y los casos de uso viven en `fogon-core` (sin I/O y sin tokio); todo lo que toca red, disco o procesos es un adapter que solo depende del core, como exige `scripts/check_architecture.py`.

| Pieza | Dónde | Rol |
| --- | --- | --- |
| `work::domain` | `fogon-core` | `Ticket`, `Message`, `Run`, `RunEvent`, `Lease`, `TicketKey`, máquinas de estado y política de reclamo: funciones puras |
| `work::application` | `fogon-core` | Casos de uso del plano de control (`ControlPlane`: crear ticket, publicar mensaje, encolar, reclamar, latido, anexar eventos, completar, cancelar, vencer leases) y del runtime (`RunExecutor`: ejecutar un `RunTask`). Los bucles y los timers los lleva el entry point: el core solo ofrece pasos (`claim_once`, `sweep_leases`) |
| Puertos de salida | `fogon-core::work` | `WorkStore`, `Clock`, `IdSource`, `EventBus`, `QueueWaker` (espera con tope del long-poll, implementada con tokio por el adapter), `MemoryPort` (ya existe) y, del lado runtime, `RuntimeLink`, `Launcher`, `ProviderDriver`, `Workspace` |
| `SqliteWorkStore` | `fogon-sqlite` | Implementa `WorkStore` con migraciones versionadas; sin SQL fuera del adapter (D8) |
| `fogon-orchestrator-http` (nuevo, adapter de entrada) | axum | Expone los casos de uso como la API de `orchestrator.yaml`: autenticación, SSE, límites de cuerpo |
| `fogon-orchestrator-client` (nuevo, adapter de salida) | reqwest | Implementa `RuntimeLink` y el cliente de `ControlPlane` sobre HTTP; https obligatorio salvo loopback, sin redirecciones, tokens fuera de los errores (las reglas del adapter del orquestador externo anterior pasaron aquí) |
| `fogon-launcher` (nuevo, adapter de salida) | módulos `host`, `sbx`, `docker`, `workspace`, `gateway` | Implementa `Launcher` y `Workspace`; absorbe `fogon-sandbox` (config, bridge y la lógica de `prepare-run`) |
| `fogon-claude-code` | existente | Implementa `ProviderDriver` para Claude Code: arma la invocación (`claude`, settings, MCP) y decodifica el stream-json en `RunEvent` (el turn meter pasa a usar el mismo decodificador); el guard sigue aquí |
| `fogon-mcp` (entry point) | existente | Servidor MCP del agente: herramientas de memoria y de trabajo (ver "Ejecución de un run") |
| `fogon-app` (nuevo, biblioteca de composición) | `crates/fogon-app` | Cableado: `build_orchestrator`, `build_runtime`, `build_local`. Es de la capa de entry points: puede depender de adapters y solo la usan `fogon-cli` y `fogon-daemon` |
| `fogon-cli`, `fogon-daemon` (entry points) | existentes | `fogon orchestrator serve`, `fogon runtime serve|register`, `fogon ticket ...`; `fogond` en modo local (todo en uno) o remoto |
| `fogon-provider-emulator` | existente | El agente falso de los tests y del launcher `host` |

**Reglas para `make arch` (R1 las agrega):** `fogon-app` es de una capa nueva (`COMPOSITION`): puede depender del core y de adapters, y solo los entry points pueden depender de ella; los adapters siguen sin depender entre sí (`fogon-orchestrator-http` y `fogon-launcher` no se conocen); `fogon-core` no suma dependencias externas (tokio, axum y reqwest quedan en los adapters); los crates nuevos se llaman `fogon-*`. `fogon-sandbox` desapareció en R2 y los crates del orquestador externo anterior y su emulador en R8.

**Binarios:** `fogon` (CLI) y `fogond` siguen siendo los dos binarios. La imagen del servidor ejecuta `fogon orchestrator serve`; un runtime remoto, `fogon runtime serve`. En modo local, `fogond` llama a `fogon-app::build_local`.

### Modelo de dominio

**Proyecto y perfil.** La configuración sigue siendo código (D28, D93, D94): `factory.yaml` y `.fogon/project.yaml`. `fogon sync` pasa a ser "aplicar la configuración": sube proyectos y perfiles de agente al orquestador (en modo local, a su store) con el mismo plan, huella y confirmación (D95). El proyecto suma `key_prefix` (2 a 6 caracteres `A-Z0-9`, único, inmutable cuando tiene tickets; por omisión las primeras letras del nombre).

**Ticket.** `id` (ULID), `project`, `number` (secuencia atómica por proyecto), `key` (`PREFIX-N`), `title`, `description`, `status`, `result` (resumen, PRs, resultado verificable), `session` (id del provider y el runtime donde vive, para reanudar), `origin` (`chat`, `cli`, `api`), tiempos. Sus mensajes (`Message`: autor humano o agente, texto, `submission_id` idempotente) son el hilo; la app lo muestra como un chat. Abrir un chat nuevo no crea nada hasta el primer mensaje; ese mensaje crea el ticket (título: primera línea) y encola un run. Un mensaje sobre un ticket existente lo continúa (mismo hilo, misma sesión).

**Estados del ticket** (los siete fijos de D105; el tablero de la app no cambia):

| Desde | Hacia | Quién o qué lo dispara |
| --- | --- | --- |
| `backlog` | `todo` | El humano lo manda a trabajar (o el ticket nace en `todo` si se creó con un mensaje) |
| `todo` | `in_progress` | Un runtime reclama su run |
| `in_progress` | `in_review` | El agente entrega con `deliver_result` (`outcome: review`) o el turno termina sin entrega |
| `in_progress` | `done` | El agente entrega con `outcome: done` (una respuesta sin código) |
| `in_progress` | `blocked` | `deliver_result` con `outcome: blocked` (pregunta al humano), un problema sin salida, o un run fallido o perdido |
| `in_review`, `blocked`, `done` | `todo` | Llega un mensaje humano: se encola un run nuevo |
| `in_review` | `done` | El humano lo cierra o se detecta el merge del PR (The Pass) |
| cualquiera menos `done` y `cancelled` | `cancelled` | El humano cancela; cancela también el run activo |

Una transición que no está en la tabla es un error de dominio. `cancelled` es final; `done` vuelve a `todo` solo con un mensaje humano.

**Run.** Un turno del agente. Campos: `id`, `ticket`, `project`, `attempt`, `status`, `runtime` (cuando se reclama), `lease` (`runtime`, `expires_at`, `last_heartbeat`), `cancel_requested`, `session` usada y producida, `usage` (cuatro contadores de tokens, como el turn meter), `failure` (código y texto corto sin datos del provider), `queued_at`, `started_at`, `finished_at`.

| Estado del run | Significado | Transiciones |
| --- | --- | --- |
| `queued` | Esperando un runtime | → `claimed`, → `cancelled` |
| `claimed` | Un runtime tiene el lease y aún no arrancó | → `running`, → `queued` (lease vencido sin arrancar), → `cancelled` |
| `running` | El agente corre; llegan eventos | → `succeeded`, `failed`, `cancelled`, `lost` |
| `succeeded`, `failed`, `cancelled`, `lost` | Finales | ninguna |

**RunEvent.** `run`, `seq` (de 1, sin huecos, lo asigna el runtime), `at`, `kind` y un `payload` acotado. Tipos: `session` (id de sesión del provider, del evento `system/init`), `text` (mensaje del agente), `tool_use` (etiqueta de la herramienta y su id, como `Bash: git push`), `tool_result` (resultado recortado y si fue un error), `usage` (contadores acumulados del turno), `refusal` (el guard rechazó una acción), `problem` (de `report_problem`) y `result` (lo que entregó `deliver_result`). Tope de 16 KiB por evento y 256 eventos por lote; lo que lo supera se recorta en el runtime y se marca `truncated`.

**Leases y concurrencia.**

- *Reclamo:* el runtime manda `free_slots` y las capacidades que declaró al registrarse (providers, launchers, etiquetas). El orquestador entrega el run más viejo que cumple: su perfil nombra ese runtime (o una etiqueta que el runtime tiene), el provider está soportado y el proyecto tiene menos runs activos que `max_concurrent_runs` (por omisión **1**, por proyecto, en `factory.yaml`). Dos runs del mismo ticket nunca corren a la vez. El reclamo es atómico en el `WorkStore` (una transacción en SQLite; `FOR UPDATE SKIP LOCKED` en Postgres).
- *Lease:* vence a los 60 s y cada latido (cada 15 s) lo renueva. El lease, no el número de intentos, es lo que mantiene a un runtime dueño del run.
- *Vencimiento* (un barrido cada 10 s en el orquestador): un run `claimed` vuelve a `queued` con `attempt + 1` (hasta 3 intentos; después `failed`); un run `running` pasa a `lost`, el ticket a `blocked` y se agrega un evento `problem` ("el runtime se perdió"). No se reintenta solo, porque el turno pudo haber hecho cambios (un PR, un push); el humano manda otro mensaje. Un perfil puede pedir `retry_lost: true`. Un runtime que vuelve después del vencimiento recibe `409 lease_lost` y debe matar el proceso del agente.
- *Cancelación:* el humano pide cancelar; un run `queued` se cancela en el acto; uno activo recibe `cancel_requested` y el runtime se entera en el siguiente latido o respuesta de eventos (como mucho 15 s). El runtime manda SIGTERM, espera 10 s, manda SIGKILL y completa con `cancelled`.
- *Vigilancia:* `limits` del perfil (D103): el runtime corta el run al 120 % de los minutos o los tokens, como hoy hace el hook. Como respaldo, el orquestador marca `cancel_requested` pasado el 150 % de `limits.minutes` (o `max_run_minutes`, por omisión 240, sin `limits`) más 60 s de gracia.

**Aclaraciones de R1** (sin cambiar decisiones; las fija el código y sus pruebas):

- Un run `claimed` que agota sus 3 intentos pasa a `failed` (transición `claimed → failed`, que la tabla del run no listaba) y su ticket a `blocked`.
- Un run `claimed` que vuelve a la cola, o un run de reintento (`retry_lost`) o de seguimiento, deja al ticket en `in_progress`: el reclamo de un ticket que ya está `in_progress` no aplica otra transición. Un mensaje humano sobre un ticket con un run activo encola a lo sumo un run de seguimiento; al completar el run, el ticket pasa a su estado de salida y de ahí a `todo` (ambas transiciones están en la tabla).
- Un lease vencido ya no sostiene el run aunque el barrido no haya pasado: `start`, `events` y `complete` responden `lease_lost`; el latido de un runtime lo informa en `lost`. Cada respuesta de `events` también renueva el lease. El `RunEvent` de tipo `session` fija la sesión del ticket al runtime que la produjo.
- La unicidad de `submission_id` es por proyecto (un reintento del primer mensaje todavía no tiene ticket); el store numera los mensajes de cada hilo y los tickets de cada proyecto dentro de la misma transacción. Las tablas `work_*` viven en la base de estado (migración 20) y el escritor es el mismo (D8).

### Ciclo de vida de un run

1. El humano manda un mensaje (app, CLI o API): `ControlPlane::post_message` crea el ticket si falta, guarda el mensaje (idempotente por `submission_id`) y encola un run; el ticket pasa a `todo`.
2. El runtime hace `claim`. El orquestador entrega un `RunTask` y marca el run `claimed` y el ticket `in_progress`.
3. El `RunExecutor` prepara el workspace, pide al `ProviderDriver` la invocación, la pasa al `Launcher` y avisa `start` (el run pasa a `running`).
4. Mientras el agente corre, el runtime decodifica su salida en `RunEvent`, los acumula en un lote por tiempo o tamaño (cada 1 s o 64 eventos) y los manda con `events`; cada respuesta lleva `acked_seq`, los `cancel` pedidos y la renovación del lease.
5. Al terminar, el runtime hace `complete` con el resultado (`succeeded`, `failed` o `cancelled`), el uso y el id de sesión; el orquestador cierra el run, aplica la transición del ticket y publica los eventos de dominio.
6. Si el agente entregó con `deliver_result`, el resultado ya está en el ticket; si no, el último mensaje del agente es el resultado y el ticket pasa a `in_review`.

**Entrega ordenada de eventos.** El orquestador acepta solo el `seq` siguiente al último guardado: lo ya guardado se ignora (idempotente) y un hueco responde `409 {expected_seq}`, y el runtime reenvía desde ahí. El runtime guarda sus eventos sin confirmar en memoria con un tope y, si el orquestador no responde, sigue reintentando mientras el lease lo permita.

### Ejecución de un run en el runtime

El `RunTask` que recibe el runtime trae todo lo que necesita y nada más: el run y el ticket (clave, título, descripción, criterios de terminado), los mensajes nuevos desde la última sesión, el proyecto (repos, rama base), el perfil del agente (provider, modelo, esfuerzo, harness, `limits`, `pace`), el prompt ya armado, el id de sesión a reanudar y el lease.

- **Workspace:** `<raíz del runtime>/work/<proyecto>/<KEY>/`, que persiste entre los turnos del ticket (sirve a la sesión y a la rama de trabajo). Antes de lanzar el agente, el runtime, fuera de su aislamiento, clona los repos que falten con la lógica de `fogon prepare-run` (clone en un staging privado y un `rename`; `check_repo_url`), que pasa de hook a paso del runtime (`fogon-launcher::workspace`). El hook `UserPromptSubmit` y el subcomando `fogon prepare-run` se borran.
- **Prompt:** lo arma el orquestador al reclamar con la función pura de `harness.rs` (prompt base más perfil `lean` o `guided`) y se pasa como prompt de sistema; el turno recibe el mensaje del humano (el primer turno suma la descripción del ticket y los criterios de terminado) y el paquete de memoria que arma Brasa, marcado como dato (D64). No hay CLAUDE.md de plataforma ni skill de plataforma.
- **Invocación (Claude Code):** `claude` en modo no interactivo con salida `stream-json`, el prompt de sistema, el modelo y el esfuerzo del perfil, los settings y la configuración MCP generados por `fogon-claude-code`, y `--resume <session>` cuando el ticket tiene sesión. Los flags exactos se confirman en R2 contra el `claude` instalado. Si la sesión no existe (otro runtime, otra instalación), el runtime relanza sin `--resume` y el hilo del ticket reemplaza al historial perdido; el evento `session` informa el id nuevo.
- **Sesión:** el id sale del evento `system/init` del stream y se guarda con el run y el ticket. Reanudar solo funciona donde vive la sesión, así que el perfil que nombra un runtime ya lo fija y, si cambia, se empieza una sesión nueva.
- **Entorno del agente:** solo variables de orquestación `FOGON_*`: `FOGON_RUN_ID`, `FOGON_TICKET`, `FOGON_PROJECT`, y `FOGON_GATEWAY_URL`. El secreto del run (`FOGON_RUN_SECRET`, aleatorio por run; vence con él) **no** está en el entorno del agente, porque cualquier programa permitido (un script, `node -e`, un hook de git) lo leería: viaja solo en el `env` de la definición del servidor MCP (`mcpServers.fogon.env`), que `claude` entrega únicamente a `fogon-mcp`. En `host` esa configuración es un archivo `fogon-run-mcp-<run>.json` de modo 0600 en un directorio privado 0700 fuera del workspace (`mcp_config_dir`), que se borra al terminar el run y que el guard no deja leer (como `/proc/*/environ` y `/proc/*/cmdline`); en `sbx` y `docker` `fogon-mcp` corre dentro del sandbox junto al agente, donde un archivo del host no existe, así que la configuración va inline en la línea de comandos de `claude` y solo la ve el sandbox de ese run (un archivo dentro del sandbox lo escribiría el launcher: pendiente). Las credenciales del provider y de GitHub son configuración del launcher en el runtime (allowlist como la de `sandbox.env`; en `sbx`, el proxy de credenciales de la microVM), nunca vienen del orquestador. Las variables del orquestador anterior desaparecieron.
- **Herramientas del agente:** `fogon-mcp` sirve, además de la memoria, `get_ticket` (ticket y criterios), `deliver_result` (`outcome`: `done`, `review` o `blocked`; resumen; PRs; reflexión opcional que Brasa convierte en propuesta), `report_problem` (ya existe) y `link_pr`. El agente no habla con el orquestador: `fogon-mcp` llama a la **pasarela** del runtime (`fogon-launcher::gateway`, un listener local con el secreto del run; las conexiones sin autenticar se cortan a los 2 s de `accept` (plazo total para leer y validar la cabecera), no cuentan contra el tope de llamadas y, pasado su propio tope, se descarta la más vieja; en `sbx`, a través del bridge existente), que reenvía por `RuntimeLink::tool_call` al orquestador con el token del runtime. El orquestador solo atiende la herramienta de un run que tiene leased ese runtime.
- **Hooks de Claude Code que quedan:** `PreToolUse` con el guard (sin las reglas de la CLI del orquestador anterior) y `PostToolUse` con el turn meter (muestra los límites al agente). Salen `UserPromptSubmit` (clone y paquete de memoria, ahora del runtime y del orquestador) y el hook de skills (las cargas de skills se derivan de los `tool_use` del stream). El `guard` marca cada rechazo con una línea reconocible en el resultado de la herramienta y el decodificador emite el evento `refusal`; si R4 comprueba que eso no alcanza, el guard escribe en un spool por run que el runtime lee.

### Launchers

`Launcher::run(invocation, io)` ejecuta una invocación ya armada en un entorno aislado y devuelve el flujo de líneas de su salida, el código de salida y la forma de cancelarlo. No sabe de Claude ni de tickets.

| Adapter | Aislamiento | Dónde | Notas |
| --- | --- | --- | --- |
| `sbx` | microVM de Docker Sandboxes, una por proyecto (D82) | macOS hoy; Linux solo con KVM en hardware físico | Reusa `fogon sandbox up/build/exec`; el token de GitHub vive en el proxy de credenciales |
| `docker` | Contenedor endurecido por proyecto: usuario sin root, `--cap-drop ALL`, `no-new-privileges`, raíz de solo lectura con `tmpfs`, tope de CPU, memoria y procesos, sin el socket de Docker y red por política (proxy de salida más adelante) | Servidores Linux, también VMs | Imagen derivada de `sandbox/Dockerfile`; volumen por ticket para el workspace y otro para el login del provider; `runsc` (gVisor) opcional |
| `host` | Ninguno (procesos del usuario) | Desarrollo y tests | Con `fogon-provider-emulator` como agente falso en la CI |

**Sobre Docker Sandboxes en Linux:** `sbx` tiene instalación para Linux, pero la guía de Arm pide Ubuntu 24.04 LTS o posterior en aarch64, KVM habilitado y hardware físico ("KVM requires bare metal and does not work on virtual machines": [guía de Arm](https://learn.arm.com/install-guides/sbx/)); otra fuente de terceros menciona Ubuntu 22.04 en x86_64 y no está confirmada. Un servidor en la nube suele ser una VM sin KVM, por eso `docker` es el adapter de servidores y `sbx` queda donde haya KVM (R7 lo verifica en el servidor real).

### Protocolo (resumen; el contrato completo es R3)

Versionado en la ruta (`/v1`) y con `Fogon-Protocol: 1` en cada pedido: el servidor responde `426` a un runtime con un protocolo que no soporta, y `GET /v1/version` informa el rango. Cuerpos JSON de hasta 1 MiB (16 KiB para mensajes), errores con un código estable, redirecciones nunca seguidas.

| Endpoint | Quién | Para qué |
| --- | --- | --- |
| `POST /v1/runtimes/register` | runtime (token de registro) | Se registra con nombre, etiquetas, providers, launchers y capacidad; recibe `runtime_id`, el token de runtime, el TTL del lease y el tope del long-poll |
| `DELETE /v1/runtime` | runtime | Se da de baja; sus runs reclamados vuelven a la cola |
| `POST /v1/runtime/claim` | runtime | Long-poll (hasta 30 s): `200` con un `RunTask` o `204` sin trabajo |
| `POST /v1/runtime/heartbeat` | runtime | Renueva los leases de sus runs; la respuesta trae los runs a cancelar |
| `POST /v1/runs/{run}/start` | runtime | El run pasa a `running`; trae el id de sesión conocido |
| `POST /v1/runs/{run}/events` | runtime | Lote ordenado de eventos; responde `acked_seq` o `409 expected_seq` |
| `POST /v1/runs/{run}/tools/{tool}` | runtime (por el agente) | Herramienta del agente (`get_ticket`, `deliver_result`, `report_problem`, `link_pr`, memoria) |
| `POST /v1/runs/{run}/complete` | runtime | Cierra el run: resultado, uso, id de sesión, fallo |
| `PUT /v1/projects/{project}`, `GET /v1/projects` | usuario | Aplicar y leer la configuración (proyecto y perfil) |
| `GET /v1/runtimes` | usuario | Runtimes, estado y capacidad |
| `POST /v1/projects/{project}/tickets`, `GET` (lista) | usuario | Crear y listar tickets |
| `GET /v1/tickets/{key}`, `PATCH /v1/tickets/{key}` | usuario | Leer; cambiar estado permitido |
| `POST /v1/tickets/{key}/messages`, `GET` | usuario | Mensaje del humano (encola un run) e hilo paginado |
| `POST /v1/tickets/{key}/cancel` | usuario | Cancela el run activo y los encolados |
| `GET /v1/tickets/{key}/runs`, `GET /v1/runs/{run}/events?after=` | usuario | Runs y eventos de un run (actividad en vivo y pasada) |
| `GET /v1/stats` | usuario | Uso y costo agregados |
| `GET /v1/events` | usuario | SSE de eventos de dominio, reanudable con `Last-Event-ID` |
| `POST /v1/tokens`, `POST /v1/runtimes/tokens`, `DELETE /v1/tokens/{id}` | administrador | Crea y revoca tokens de usuario y de registro |
| `GET /v1/health`, `GET /v1/version` | ninguno | Estado y versión; sin datos |

### Autenticación (D129)

- **Usuario:** token de 256 bits aleatorios que el orquestador guarda con hash y muestra una vez. El primero se crea al arrancar (`fogon orchestrator serve --init-token`) y se guarda en el llavero (`fogon-keyring`) de la máquina que lo usa. En modo local no hay token de usuario: `fogond` y el orquestador comparten proceso y el desktop usa el token de conexión actual de `fogond`.
- **Runtime:** `fogon runtime token create` (administrador) emite un token de registro de un solo uso con vencimiento; `fogon runtime register` lo cambia por el token del runtime, que solo permite las rutas del runtime y los runs que tiene reclamados. Se revoca por runtime. En modo local, el runtime `local` no usa token.
- **Agente:** sin credenciales del orquestador; solo el secreto por run de la pasarela local, que muere con el run.
- **Transporte:** https obligatorio salvo loopback (con certificado de un proxy inverso o `--tls-cert`); sin redirecciones; la verificación de certificados no se desactiva; un token nunca aparece en un log, error o `Debug`. Los secretos viven en el llavero o en variables de entorno, jamás en archivos que van a git (`.env` ignorado). El token de GitHub y el login del provider viven solo en el runtime.
- **`fogon login`:** deja de validar un token del orquestador anterior. Recibe la URL del orquestador y el token de usuario (o los pide), los valida con `GET /v1/projects` y los guarda en el llavero; sin URL usa el modo local. Cambia en R6.

### Memoria en las topologías remotas (D128)

Brasa corre del lado del orquestador (`memory.db` junto a la base de trabajo, un solo escritor). Cuando el orquestador arma un `RunTask` incluye el paquete de memoria; las herramientas de memoria del agente (`recall`, `remember`, `propose`) pasan por la pasarela y por `POST /v1/runs/{run}/tools/{tool}` con el `space` fijado al proyecto del run (el cliente no lo elige, como D107). El runtime no guarda memoria. En modo local el camino es el mismo con `InMemoryLink`. Alternativa descartada: un Brasa por runtime, que parte la memoria del proyecto entre máquinas y obliga a sincronizar.

### Eventos hacia la app (D130)

El orquestador publica eventos de dominio por un `EventBus` y los sirve en `GET /v1/events` (SSE, ids ordenados y reanudación con `Last-Event-ID`, como `fogond`): `ticket.created`, `ticket.status_changed`, `message.added`, `run.queued`, `run.started`, `run.event` (opt-in por run), `run.finished`, `runtime.online`, `runtime.offline`, `problem.reported`. `fogond` se suscribe (en proceso o por HTTP, con reanudación y un `resync` si pierde el hilo) y los traduce a los eventos de su propio SSE (`issue.status_changed`, `run.started`, `run.finished`, `kitchen.changed` y demás); la app no cambia de fuente. El collector que sondeaba el orquestador sale.

### Qué lee cada función de fogond

| Función de `fogond` | Antes (orquestador externo) | Después |
| --- | --- | --- |
| Chat | `ChatPort`: sesiones y mensajes del orquestador externo, con poller | `ControlPlane`: mensajes del hilo del ticket; estado del agente según el run activo; push por SSE |
| The Pass | `LinkedPrs`, `IssueDone`, issue del orquestador externo | Resultado y PRs del ticket; `mark_done` es la transición `in_review → done`; `fogon check` y el forge de GitHub no cambian |
| Actividad y Service | collector con `UsageSource` y tablas `metric_*` | Consultas sobre `runs` y `run_events` del orquestador; las tablas `metric_*` y el collector se borran |
| Aprobaciones | `RefusalSource` leyendo mensajes del run | Eventos `refusal` de los runs; las tarjetas se arman con ellos |
| Problemas | `fogon-mcp` escribe en la base de estado y `fogond` la lee | `report_problem` es una herramienta que llega al orquestador y se guarda como evento `problem` más su agrupación; SSE `problem.reported` |
| Estadísticas | `usage_report_for` sobre datos del collector | Los mismos `CostRules` sobre `runs.usage` |
| Estado de la cocina | Runtimes y agentes del orquestador externo | Registro de runtimes del orquestador y perfiles aplicados |
| Sync | `OrchestratorSync` contra el orquestador externo | `ConfigApply`: el mismo plan y huella; el estado vivo son los proyectos y perfiles del orquestador; salen workflows, `registry_repos` y el mapeo de runtimes |

**Puertos:** se borran `Orchestrator` (de `factory`), `OrchestratorSync`, `ChatPort`, `UsageSource`, `RunMessageSource`, `IssueThreads`, `LinkedPrs` e `IssueDone`; `RefusalSource` se reimplementa sobre los eventos del run. Se reimplementan, sobre `ControlPlane` y `WorkStore`, el contrato de los casos de uso que sobreviven (sync, chat, pass, actividad, estadísticas, aprobaciones). En R8 se borraron también los crates del orquestador externo anterior y su emulador, sus contratos, las reglas de su CLI en el guard y sus variables de entorno.

### Estrategia de pruebas (S4)

| Puerto | Doble o prueba |
| --- | --- |
| `WorkStore` | `InMemoryWorkStore` y una suite de conformidad que corre contra ese y contra `SqliteWorkStore` |
| `Clock`, `IdSource` | Reloj fijo e ids secuenciales |
| `RuntimeLink` | `InMemoryLink` (el modo local) y, en R3, el cliente HTTP contra el servidor real en loopback |
| `Launcher` | `ScriptedLauncher` (líneas de stream programadas) para los casos de uso; `host` con `fogon-provider-emulator` para procesos reales; `sbx` y `docker` con pruebas de integración que se saltean sin la herramienta |
| `ProviderDriver` | Tablas de líneas reales de stream-json de Claude Code (decodificación) y de snapshot de la invocación |
| `EventBus`, `QueueWaker` | Doble síncrono; el real, con pruebas de reanudación y de espera con tope |
| Dominio | Pruebas unitarias de cada transición de ticket y de run, del reclamo (concurrencia por proyecto, afinidad) y del vencimiento de leases |
| HTTP | Respuestas validadas contra `orchestrator.yaml`; pruebas de alcance de tokens; verificación independiente en R3 |

Cada etapa trae sus pruebas en el mismo PR; el criterio de salida de cada una incluye `make check` sobre lo que toca, y R5 suma las capturas del escritorio.

### Plan de etapas

Cada etapa es un PR contra la rama de la salida del orquestador externo; el PR final a `develop` lo decide Andrew.

| Etapa | Alcance | Criterio de salida |
| --- | --- | --- |
| R0 | Este diseño: D116 a D131, la sección y el plan | El documento sin ambigüedades para escribir cada etapa |
| R1 | Dominio y store: `fogon-core::work` (tickets, mensajes, runs, eventos, cola, leases, política de reclamo), `WorkStore`, `InMemoryWorkStore`, `SqliteWorkStore` con migraciones, `fogon-app` y las reglas nuevas de `scripts/check_architecture.py` | Pruebas unitarias de cada transición, del reclamo y del vencimiento; la suite de conformidad verde en los dos stores; `make arch` con las reglas nuevas |
| R2 | Runtime y modo local: `RunExecutor`, `Launcher` y `ProviderDriver` (decodificador y invocación de Claude Code), `fogon-launcher` con `host` y `sbx` (absorbe `fogon-sandbox` y la lógica de `prepare-run`), `InMemoryLink`, `fogon-app::build_local` | Prueba de punta a punta con el emulador: un ticket nace, un runtime lo reclama, quedan sus eventos y el ticket cambia de estado; el segundo turno reanuda con `--resume`; el adapter `sbx` corre un turno real en el Mac |
| R3 | API HTTP y runtime remoto: `orchestrator.yaml`, `fogon-orchestrator-http`, `fogon-orchestrator-client`, tokens (usuario, registro, runtime), `fogon orchestrator serve`, `fogon runtime serve|register`, `fogon ticket` | Las mismas pruebas de R2 con el runtime en otro proceso por HTTP; el runtime nunca escucha un puerto; alcance de tokens y orden de eventos probados; verificador independiente (contrato y doble) |
| R4 | Prompt propio, herramientas de `fogon-mcp` y pasarela, memoria del lado del orquestador, hooks reducidos (guard y turn meter), vigilancia por `limits` | Prueba con el emulador que llama a cada herramienta; instantáneas del prompt; ninguna variable del orquestador anterior en el entorno de un run; el guard sin sus reglas; verificador independiente |
| R5 | `fogond` y la app sobre el orquestador: puerto `ControlPlane` (en proceso y HTTP), chat, Pass, actividad, aprobaciones, problemas, estadísticas, SSE de dominio; contrato de `fogond` actualizado | `pnpm -r test` y las capturas del escritorio (1440, 1100 y 820 px, los dos temas) sin cambios inesperados; no queda el collector |
| R6 | Configuración y onboarding: `orchestrator` en `factory.yaml` (local o URL), `fogon init`, `fogon login`, `fogon doctor`, `fogon sync` como aplicar configuración | Arranque desde cero en modo local y contra un orquestador remoto; `fogon doctor` sin pasos del orquestador anterior |
| R7 | Despliegue: imagen y compose del orquestador, launcher `docker`, runtime en Linux, documentación de topologías | Contenedor del orquestador en el Mac y un runtime en la máquina conectándose por la red y corriendo una tarea (S5b), más el runtime en el mismo compose (S5c); verificador independiente; el servidor real solo con autorización de Andrew |
| R8 | Borrado: el adapter del orquestador externo anterior, su emulador, sus contratos, sus variables, sus reglas del guard y sus documentos | Ninguna referencia al orquestador externo anterior en el árbol (S1) |
| R9 | Corte real en el Mac: humo de chat a PR, el daemon del orquestador externo anterior detenido | Un ticket real de punta a punta con un PR abierto, con Fogón sin ese orquestador en pie |

**Puntos que cada etapa debe confirmar contra el código** (no son decisiones abiertas, son riesgos medidos): R2, los flags de `claude` y el formato del evento `system/init`; R4, si el rechazo del guard se reconoce en el stream o necesita el spool por run; R5, qué parte de la base de estado de `fogond` (problemas, aprobaciones) pasa al store del orquestador (se recomienda todo lo que se deriva de runs); R7, la compatibilidad de `sbx` en el servidor.

## Seguridad

Los agentes corren con permisos amplios y sin aprobación por acción, así que el aislamiento lo da la infraestructura, no los agentes; estas fronteras se mantienen con el harness v2 (D102).

- **Un worktree o rama por issue**; nunca trabajo directo en `main`.
- **Aislamiento del runtime:** microVM de Docker Sandboxes, con la red controlada por su policy (D82); el guard es una baranda contra errores, no contra un agente hostil.
- **Archivos de control protegidos:** los agentes no editan los gates de CI ni la configuración del guard; los cambia el humano (D80).
- **Chequeos determinísticos en cada PR:** gitleaks, semgrep, trivy y cargo-deny; son la seguridad automática, junto con la skill de seguridad (D102).
- **Token de GitHub con alcance mínimo:** solo los repos de los proyectos configurados; sin permisos de admin ni de merge a ramas protegidas.
- **Sin secrets de producción** en los runtimes. Los entornos de integración usan credenciales de prueba.
- **El servicio de memoria no se expone a internet** (los MCP de memoria evaluados vienen sin autenticación por defecto); si hace falta acceso remoto, detrás de un proxy con autenticación.
- **Ramas protegidas** en los repos de los proyectos: el merge a `master` lo hace siempre el humano.
- **Secrets en `.env`**, nunca en `factory.yaml` (que se referencia con `${VAR}`).
- **El secret de un run** solo da acceso a las herramientas de ese run, y un intérprete abierto (D83) puede leer los archivos del run con el uid del agente; los límites de tokens y minutos los aplica el runtime desde el stream y el reloj, no el hook del medidor de turno (D83).

## Riesgos y validaciones pendientes

Lo que sigue abierto después de la Fase 0 y de la reorientación del harness v2 (D98).

| Riesgo | Impacto | Validación o mitigación |
| --- | --- | --- |
| `claude login` / `codex login` no funcionan o no persisten dentro de un contenedor | Solo afecta al runtime Docker opcional; el runtime por defecto es host | Probar login en el contenedor y que la sesión sobreviva a un reinicio con el volumen montado |
| Política de Anthropic sobre uso de suscripciones en herramientas de terceros: cambió varias veces en 2026 | Un producto distribuido podría quedar fuera de los términos | Nunca manejar tokens del usuario: solo ejecutar el CLI oficial que el usuario instaló y logueó; soportar API key como alternativa; consultar a Anthropic antes de cobrar |
| Límites de uso de una sola suscripción con varias sesiones y sub-agentes en paralelo | Agentes frenados por rate limit | Concurrencia de 1 o 2 en el MVP; las señales de recursos (D103) muestran cuánto queda; repartir proyectos entre Claude Code y Codex |
| Memoria que se llena de ruido | Los agentes empeoran con el uso | Promoción solo con evidencia verificable (D63) y aprobación humana durante el modo sombra |
| Un harness liviano deja a un modelo chico sin la estructura que necesita | El modelo se desvía o entrega PRs que `fogon check` rechaza | Perfil `guided` por perfil de agente (D104) y el uso real medido con `fogon stats` para decidir cuánta estructura hace falta |
| Una corrida desatendida falla en silencio | El humano se entera tarde o nunca | `report_problem` (D103) y `fogon check` al final, visibles en la app |

## Plan de validación, métricas y roadmap

La tesis se da por validada si, después de 2 o 3 semanas de uso, las sesiones con la memoria del proyecto entregan PRs claramente mejores que con la memoria vacía, y si el harness liviano no cuesta calidad frente a uno con más andamiaje.

**Proyecto de prueba:** algo real pero acotado, con frontend, backend y algo de infraestructura.

**Métricas:**

| Métrica | Qué mide |
| --- | --- |
| % de PRs mergeados sin cambios | Calidad final de la entrega |
| Idas y vueltas por PR | Cuánto interviene el humano |
| `fogon check` en verde al primer intento | Qué tan bien funcionan los criterios de terminado |
| Consumo de suscripción por tarea | Costo y límites de uso |
| Problemas reportados con `report_problem` | Qué tan honestas y visibles son las corridas desatendidas |
| Propuestas de memoria aprobadas vs rechazadas | Calidad del aprendizaje |

**Experimentos clave:** (1) las mismas tareas con la memoria del proyecto vacía y después de 2 o 3 semanas de aprendizaje; (2) las mismas tareas con el perfil `lean` y con el `guided` en cada modelo, para decidir qué estructura aporta y cuál estorba (se miden con el uso real: los evals se borraron, D115).

**Roadmap:**

1. **Fase 0, validaciones:** hecha. Mapeo del puerto `Orchestrator` contra el orquestador externo de entonces y permisos por agente (D17).
2. **Fase 1, proceso a mano:** hecha, con la brigada de cinco roles sobre fogon.dev. Su resultado y sus huecos de proceso (FOGO-14) están en la tabla de decisiones; D98 la reemplaza.
3. **Fase 2, MVP de Fogón:** CLI (`init`, `sync`, `doctor`, `login`, `check`), estado en SQLite, el orquestador, runtime host, Brasa, app Tauri y el harness v2 por etapas (E0 a E9, `docs/PROGRESS.md`). Sale cuando alguien más lo levanta desde cero con el onboarding documentado.
4. **Fase 3, medir:** 2 o 3 semanas de uso real con las métricas. Sale con la decisión de seguir o no.
5. **Fase 4, v2:** Graphiti para memoria de proyecto y episodios, más runtimes (remoto por SSH, E2B, Daytona, Docker), gateway de chat.
6. **Fase 5:** orquestador propio dentro de `fogond` y apps pulidas de escritorio y móvil, solo si la tesis se validó.
7. **Plataforma de agentes (D138 a D147):** workspaces, N agentes desde plantillas, una microVM por agente y proyecto, secretos cifrados de punta a punta, MCP y red por agente, barandas, conversar y trabajar, memoria por agente y por proyecto, tickets de workspace y triggers, en las fases P0 a P8 de `odd/tasks/agents-platform.md`.

**Proyecto de prueba:** las semanas 1 y 2 fueron el sitio fogon.dev (landing, lista de espera con API y base de datos, devlog público de Fogón, deploy con Docker). Desde entonces Fogón se construye con un solo agente en loop contra un plan aprobado (D92), y cada PR es contenido para el devlog. Le Toca queda como prueba en un producto real después de la Fase 3.

## Preguntas abiertas

- [ ] Nombre: Fogón, con dominio fogon.dev y organización fogondev en GitHub. Dominio y organización ya registrados.
- [x] Definir el alcance exacto de fogon.dev para las semanas 1 y 2 de la Fase 1 (documento en el historial de git).
- [ ] ¿Qué perfil de agente (provider, modelo) recomienda Fogón por defecto para repartir límites de uso?
- [ ] Modelo para extracción y embeddings cuando se sume Graphiti: API o modelo local.
- [ ] ¿Cuánta estructura necesita el perfil `guided` para que un modelo local chico (Qwen) sea útil? Se resuelve con el uso real y `fogon stats` (los evals se borraron, D115); falta probarlo con un modelo chico real.

## Referencias

- [Unhobbling agent harnesses](https://claude.dev/blog/unhobbling-agent-harnesses/) (Lance Martin, 8 de diciembre de 2026): el artículo que motiva el harness v2 (D98).
- [OpenBot](https://github.com/nightly-labs/openbot): referencia de interfaz y multi-agente (licencia no comercial, no reutilizar código).
- [Rakazo](https://github.com/elie222/rakazo): referencia de interfaz (Apache 2.0).
- [Hermes Agent](https://github.com/NousResearch/hermes-agent): referencia de memoria y skills que se mejoran solas (MIT).
- [Basic Memory](https://github.com/basicmachines-co/basic-memory): propuesta A de memoria evaluada en D10 (AGPL; histórica, hoy Brasa, D62).
- [Mem0 self-hosted](https://mem0.ai/blog/self-host-mem0-docker): propuesta B de memoria evaluada en D10.
- [Graphiti](https://github.com/getzep/graphiti): propuesta C de D10, backend futuro.
- [Claude Code: legal y compliance](https://code.claude.com/docs/en/legal-and-compliance) y [Agent SDK con plan de Claude](https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan): reglas sobre uso de suscripciones.
