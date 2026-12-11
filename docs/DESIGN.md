# Fogón — Diseño de la software factory de agentes

Dec 4, 2026 · @Andrew Ortiz

## Visión y diferencial

Fogón es una software factory de agentes: un desarrollador instala la app de escritorio (o la CLI), conecta sus providers, agrega sus repos y define sus agentes por rol. Los agentes codean de forma autónoma y entregan PRs listos para revisar.

**Tesis a validar:** un equipo de agentes con roles separados, memoria propia por rol y compuertas obligatorias entrega PRs que se pueden mergear con poca intervención humana, y mejora con el uso.

**Lo que ya es commodity (no es el diferencial):** workspaces con agentes de varios proveedores, tableros de issues y chat con agentes. Multica, OpenBot y Rakazo ya lo resuelven.

**El diferencial:**

- **Memoria por rol que aprende:** cada agente acumula conocimiento de su especialidad (el CISO aprende seguridad, el arquitecto aprende arquitectura), con aprobación humana de lo que aprende.
- **Roles como compuertas, no como chats:** un PR no llega al humano hasta que el CISO y la compuerta de integración lo aprobaron; si lo rechazan, vuelve solo al dev que corresponde.
- **Todo como configuración:** el usuario nunca configura el orquestador a mano; Fogón lo gestiona por adapters y el orquestador queda reemplazable.

**Roles iniciales:** Chief of Staff, Arquitecto, Developer (uno fullstack o varios especializados: frontend, backend, etc.), DevOps/Infraestructura y CISO. Cada usuario puede crear roles nuevos, darles personalidad y asignarles un sandbox local o en la nube.

## Visión de producto: app de escritorio

El producto final es una app de escritorio fácil de instalar, con CLI y, más adelante, app móvil; todos son clientes de un daemon local (`fogond`) que hace el trabajo.

**Experiencia esperada:**

1. El usuario instala la app la primera vez y un onboarding lo guía: conectar providers (sus CLIs ya logueados), agregar repos locales, crear agentes o cargar plantillas de roles.
2. Si el proyecto ya usaba Fogón, alcanza con agregar el repo hogar: trae la brigada, los roles del proyecto, el workflow y los contratos. Solo falta conectar sus propios providers.
3. Desde ahí, el usuario opera desde la app o la CLI: crea tickets, sigue el tablero y revisa PRs.

**Arquitectura:**

```
            ┌──────────── fogond (daemon local) ────────────┐
 Desktop ──►│ API local · estado SQLite · motor de workflow │
 CLI     ──►│ runtimes · adapters de providers · git        │──► Claude Code / Codex / Gemini
 Mobile  ──►│ memoria (MCP) · orquestador                   │    (CLIs del usuario, logueados)
 (futuro)   └───────────────────────────────────────────────┘
```

- `fogond` corre en la máquina del usuario o en modo headless en un servidor (por ejemplo, la Mac mini).
- La app de escritorio es la interfaz principal; la CLI `fogon` es un cliente liviano del mismo daemon; el móvil se conecta al daemon del usuario.
- `docker compose` deja de ser la instalación principal y queda como modo servidor del daemon.

**Orquestador:** el piloto (Fases 1 a 3) y el MVP con los primeros usuarios usan Multica a través de `MulticaAdapter`; en el onboarding, el usuario ingresa la URL y el token de su Multica. Si el concepto funciona, se construye un orquestador propio dentro de `fogond`, inspirado en Multica, y Multica queda como opción para quien ya lo use.

**Pantallas de la app (MVP):** la app reemplaza al asistente que hoy hace de intermediario entre el humano y la brigada.

| Pantalla | Qué hace | Prioridad |
| --- | --- | --- |
| Bandeja de decisiones | Las preguntas que la brigada le hace al humano (D39 y otras), con contexto, opciones, recomendación y respuesta en un clic | MVP |
| The Pass | PRs listos para revisar: resumen de la CoS, tamaño, checks, veredictos de los gates, capturas, link para mergear en GitHub | MVP |
| Tablero | Cada issue en su gate, qué agente trabaja en ella y qué está trabado | MVP |
| Brigada | Agentes, roles y `factory.yaml`; el plan de `fogon sync` visual y aplicarlo con confirmación | MVP |
| Onboarding | `fogon init` y `fogon login` con formularios; el token se guarda en el llavero del sistema | MVP |
| Terminal en vivo | Ver a un agente trabajar en tiempo real (xterm.js) | Después del MVP |

La app no edita código ni mergea: el merge sigue siendo del humano, en GitHub.

**Configuración en dos niveles:**

| Nivel | Qué guarda | Dónde | Versionado |
| --- | --- | --- | --- |
| Máquina | Providers, runtimes, credenciales, plantillas de roles instaladas, URL y token del orquestador | App y `~/.fogon/` | No; es personal |
| Proyecto | Brigada, roles del proyecto, workflow, repos, contratos, ADRs | `.fogon/` en el repo hogar | Sí, en git |

**Plantillas de roles:** los roles se instalan como paquetes (`fogon role add fogondev/ciso`), oficiales o de la comunidad.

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

Todas las decisiones son del 4 de diciembre de 2026 y salen de la sesión de diseño inicial.

| # | Decisión | Motivo |
| --- | --- | --- |
| D1 | Validar el concepto desarrollando lo mínimo: Multica como orquestador y la suscripción de Claude Code como motor | Probar la tesis antes de invertir en interfaz propia |
| D2 | Interfaz propia solo cuando el flujo funcione; mientras tanto, la de Multica o un chat simple | La interfaz no es el diferencial |
| D3 | Monorepo que se levanta con `docker compose` (reemplazada en parte por D26: compose queda como modo servidor) | Onboarding de un comando para quien lo clone |
| D4 | Multica NO viene dentro del repo: Fogón se conecta a un Multica externo ya levantado (URL + token) | Evita el tema de licencia, versiones independientes, compose más chico |
| D5 | Multica se usa detrás de un puerto `Orchestrator` con un `MulticaAdapter` | Que Multica sea reemplazable (otro orquestador o uno propio) |
| D6 | Toda la configuración (agentes, runtimes, roles, workflow, proyectos) se hace desde Fogón, nunca a mano en Multica | El usuario no depende de Multica directamente |
| D7 | Módulo `AgentRuntime`: cada agente referencia un runtime; si no existe, se crea y su ID queda fijo para ese agente (default: host, ver D29) | Hoy un runtime, mañana varios con distintos requerimientos |
| D8 | Estado propio en SQLite, detrás de una capa que permita pasar a una base remota | Simple para el MVP, migrable a cloud |
| D9 | Memoria detrás de un puerto `MemoryPort` y un único servidor MCP propio | Backend de memoria intercambiable sin tocar a los agentes |
| D10 | Memoria del MVP: markdown en git con índice (texto completo + vectores; ver D54: primero solo texto) y flujo de propuesta/aprobación; Graphiti como backend futuro para memoria de proyecto y episodios | Revisable, sin costo extra de LLM, con camino a algo más avanzado |
| D11 | Stack: TypeScript con pnpm workspaces (reemplazada por D30) | La CLI, el gateway y la futura interfaz comparten schema y cliente |
| D12 | Nombre: Fogón. Dominio `fogon.dev`, organización `fogondev` en GitHub, CLI y paquetes como `fogon` (sin tilde) | Un lugar donde se cocina y alrededor del cual se reúne el equipo; la llama es una mascota natural; open source pensado como una cocina de software |
| D13 | La memoria aprendida vive en el rol y la comparten todos sus agentes, con registro de qué agente aportó cada entrada | El conocimiento se acumula más rápido y no se repiten errores entre instancias |
| D14 | Subagentes nativos del provider, definidos en el pack del rol y traducidos al formato de cada provider | Rápidos, sin costo extra de orquestación; el tablero queda limpio |
| D15 | Solo el Chief of Staff le pregunta al humano; el resto le pregunta al Chief of Staff | Un solo punto de contacto y menos ruido |
| D16 | Mensajes estructurados: encabezado YAML validado (`handoff`, `question`, `verdict`, `note`) más texto libre | Permite validar transiciones, medir y mostrar bien en la futura app |
| D17 | Los permisos del rol se aplican con la configuración real de cada provider, generada por Fogón | Las instrucciones solas fallan justo cuando más importa |
| D18 | Personalidad del agente: texto libre más tres perillas (`autonomy`, `verbosity`, `strictness`) | Controlable desde la futura app y medible |
| D19 | Límite de rechazos por compuerta, configurable (3 por defecto); al superarlo la tarea se escala al Chief of Staff | Evita bucles infinitos que consumen la suscripción sin avanzar |
| D20 | Trabajo en paralelo con tarea padre y subtareas por rol o repo; la padre pasa a integración cuando todas terminan | Estado claro de cada parte; encaja con sub-issues y con proyectos de varios repos |
| D21 | `.fogon/` vive en un repo hogar por proyecto (`home: true`); en un monorepo es el mismo repo | Una sola fuente de verdad; sirve igual para uno o varios repos |
| D22 | Entregas que tocan varios repos: misma rama en todos, un PR por repo vinculados entre sí, avisados como una sola entrega | Evita mergear una parte sin la otra |
| D23 | Vocabulario de cocina en interfaz, documentación y CLI; el código usa términos técnicos; en la CLI ambos funcionan como alias | Personalidad de marca sin complicar a quien contribuye |
| D24 | Producto en inglés; Fogón es el único sello en español; documentación en español más adelante | Llegar a la audiencia global de un proyecto open source |
| D25 | Prueba en dos etapas: fogon.dev en las semanas 1 y 2, y desde la semana 3 el mismo equipo construye Fogón | Calibrar el proceso sin riesgo y después usarlo en el proyecto que más importa, con contenido para el devlog |
| D26 | Producto final: app de escritorio + CLI (+ móvil más adelante), todos clientes de un daemon local `fogond`; `docker compose` queda como modo servidor | Instalación fácil, como los productos profesionales; el daemon también corre headless en un servidor |
| D27 | Multica para el piloto y el MVP con los primeros usuarios (URL y token en el onboarding); después, orquestador propio inspirado en Multica dentro de `fogond` | Validar sin construir un orquestador; el producto final no exige instalar nada aparte |
| D28 | Configuración en dos niveles: máquina (`~/.fogon/`, personal) y proyecto (`.fogon/` en el repo hogar, versionado) | Agregar el repo hogar trae todo el proyecto; las credenciales nunca van a git |
| D29 | Runtime por defecto: host (máquina del usuario, git worktree por tarea, sesión del CLI ya iniciada); `RuntimeProvider` preparado para sumar remoto (SSH, E2B, Daytona) y Docker | Cero configuración en la app de escritorio; elimina el riesgo del login dentro de contenedores |
| D30 | Stack: núcleo en Rust (`fogond`, CLI, MCP de memoria con rmcp) y app de escritorio en Tauri 2 con interfaz React | Binarios chicos y eficientes; la interfaz avanza rápido con el ecosistema web; un solo núcleo para daemon, CLI y app |
| D31 | Las compuertas usan los workflows nativos de Multica (estados custom + handoff con agente, instrucciones, estado siguiente y de vuelta), no la metadata `fogon_stage`; el contador de rechazos (D19) sigue en metadata. Desde D76 y D77, la compuerta `integration` de los proyectos `ci` es un hook y no un rol con LLM (el contador sigue en metadata), y no hay compuerta `qa` | Validado en la Fase 0: aprueba y rechaza solo, con menos instrucciones frágiles en los roles |
| D32 | **Reemplazada por D82** (Docker Sandboxes, el daemon corre con el usuario del host). Los agentes corrían como un usuario macOS dedicado (`fogon`, sin admin) con su propio daemon de Multica, logueado con una cuenta de Multica que solo es miembro del workspace del proyecto; cada rol tiene su `CLAUDE_CONFIG_DIR` y la sesión de Claude llega por `CLAUDE_CODE_OAUTH_TOKEN` (`claude setup-token`) | Validado en la Fase 0: el daemon fuerza `bypassPermissions`, los tokens de Multica dan acceso a toda la cuenta y los agentes heredaban la config de Claude del usuario del host |
| D33 | Las claves de estado del workflow usan guion bajo (`spec_ready`, `design_review`, `in_dev`, `integration`, `security_review`, `ready_for_human`) | Multica exige ese formato y las claves no se pueden cambiar una vez creadas |
| D34 | `permissions` del `ROLE.md` admite `deny_write` además de `write` | Un rol que escribe casi todo el repo (Developer) necesita excluir carpetas; el hook guardián lee ambas listas |
| D35 | El Developer abre el PR como borrador al pasar a `integration`; el Chief of Staff lo marca listo en `ready_for_human` | El CI corre desde el primer push y las compuertas revisan el PR real |
| D36 | Una `question` se hace pasando la tarea a `blocked`, guardando el estado de origen en la metadata `fogon_resume_status` y asignándola al Chief of Staff; el límite de rechazos (D19) se cuenta en la metadata `fogon_rejects_<estado>` | Usa solo mecanismos validados en la Fase 0 (asignar dispara, metadata legible y escribible) |
| D37 | (Cuenta reemplazada por D40.) En el piloto los agentes usan GitHub con un token *fine-grained* de la cuenta de Andrew, limitado a la organización `fogondev`; la protección de `master` exige PR pero no aprobación, porque GitHub no deja aprobar un PR propio. Docker de los agentes: una VM de Colima del usuario `fogon`, nunca el socket de Docker de Andrew | Elegido por Andrew sobre una cuenta bot aparte; compartir el socket de Docker anularía el aislamiento de D32 |
| D38 | (Reemplazada por D40 para `fogondev/fogon`.) Durante el piloto, `fogondev/fogon.dev` y `fogondev/brigade-memory` son privados y sin protección de rama (el plan Free no la permite en repos privados); el push directo o forzado a `master` lo frena solo el hook guardián | Elegido por Andrew: costo cero en el piloto; revisar al pasar a la Fase 2 o al hacer público el sitio |
| D39 | Las decisiones difíciles de revertir (stack, framework o runtime nuevo, base de datos, servicio externo, dependencias de producción) las elige el humano: el Architect escribe el ADR como `proposed` con 2 o 3 opciones, pros, contras y una recomendación, pregunta por D36, el Chief of Staff presenta las opciones sin decidir y el Architect acepta el ADR con la elección del humano | En FOGO-14 el Architect eligió Astro sin consultar; elegir tecnologías en un producto nuevo es una decisión de producto (D15) |
| D40 | `fogondev/fogon` es público y tiene dos rulesets en `master` y `develop`: `protect-history` (sin borrado ni force push, sin excepciones) y `human-merges` (PR con 1 aprobación; solo los admins de la org pueden saltearlo) y `required-checks` (los jobs de `ci` y `security` en verde, D44; mismo bypass). Los agentes usan la cuenta bot `fogondev-agent` y su token *fine-grained*, y commitean con su identidad. **Enmienda (D97):** `required-checks` ya no exige `test`, que salió del CI; `coverage` corre esos tests | Elegido por Andrew al arrancar la Fase 2: la brigada va a tocar el repo que define su propio guard, así que la protección no puede depender solo del hook; con una cuenta bot GitHub distingue al agente del humano. Requiere que el bot no sea admin |
| D41 | D26 se mantiene, pero en el MVP la CLI ejecuta los casos de uso de `fogon-core` en proceso, sin pasar por `fogond`; el daemon los expone después (la sincronización ya la expone, D95) | Elegido por Andrew: evita construir la API local antes de tener un caso de uso; los casos de uso viven en el core, así que no se reescriben |
| D42 | Puertos y adapters con la frontera en el crate: `fogon-core` (dominio y casos de uso por contexto, con los puertos como traits) y un crate por tecnología para cada adapter (`fogon-multica`, `fogon-sqlite`, ...); las reglas se verifican en el CI. Reemplaza el árbol de crates del diseño inicial | Elegido por Andrew: el compilador hace cumplir la dirección de las dependencias y cambiar de orquestador o provider es sumar un crate |
| D43 | Licencia `MIT OR Apache-2.0` | Elegido por Andrew: estándar del ecosistema Rust; Apache cubre patentes y MIT es la más compatible |
| D44 | Gates de calidad en cada PR: rustfmt, clippy con warnings como errores, nextest y doctests, coverage de al menos 80% de líneas, cargo-deny, cargo-machete, typos, reglas de arquitectura y docs; mutation testing semanal y Dependabot. **Enmienda (D97):** los gates de Rust corren en cada PR que toca algo que Rust usa (un PR que solo cambia la documentación que nada lee o la app web de escritorio y sus paquetes los saltea); nextest corre dentro de `coverage`, sin job `test` aparte | Elegido por Andrew: control automático de calidad y de cadena de suministro, igual en local (`make check`) y en el CI |
| D45 | La CoS le habla al humano en su idioma preferido y explica cada decisión en lenguaje llano: qué está pasando, qué se decide y por qué importa, cada opción con sus consecuencias, su recomendación con el porqué y qué pasa después; responde las preguntas del humano antes de pedirle que decida. El encabezado YAML de D16 y todo lo que va entre agentes sigue en inglés. La preferencia vive en `.fogon/scope.md` hasta que exista `factory.yaml` | Pedido por Andrew: el humano puede no ser técnico ni conocer las tecnologías del proyecto; la CoS es su única interfaz con la brigada (D15) |
| D46 | Hasta el MVP, la definición de la fábrica (roles, workflow, guard, scripts de instalación) la cambian Andrew y su asistente; la brigada solo construye funcionalidades de Fogón. Desde el MVP, una versión publicada y fija de Fogón corre la brigada que construye la siguiente versión en el repo (bootstrapping, como un compilador que se compila con su versión anterior); la fábrica nunca modifica la versión con la que está corriendo, y actualizarla es un paso del humano | Elegido por Andrew: si la fábrica edita las reglas con las que corre, un error la puede dejar sin poder repararse; con una versión fija siempre hay una que funciona |
| D47 | La interfaz React le habla a `fogond` solo por su API (HTTP/WebSocket), no por comandos propios de Tauri; las APIs de Tauri quedan para lo que es de escritorio (notificaciones, bandeja, ventanas, diálogos de archivos). La API exige un token secreto que `fogond` genera en un archivo legible solo por el usuario, escucha solo en `127.0.0.1` salvo en modo servidor, y rechaza pedidos cuyo `Origin` o `Host` no sea el esperado. Exact (expo/exact) queda como candidato para la fase 5, cuando tenga 1.0 | El mismo React sirve después como web desde `fogond` (modo servidor de D26) y facilita el móvil, sin reescribir; la API por red hace falta igual para el móvil y el modo servidor; el token y el chequeo de `Origin` evitan que otro proceso o una página web abierta en el navegador controle `fogond`; Exact hoy es pre-1.0 sin releases ni estabilidad |
| D48 | La verificación es clave para el desarrollo autónomo: cada integración externa (Multica, providers como Claude Code, GitHub) tiene un emulador con estado para tests de punta a punta; cada PR muestra lo que cambió (salida real de la CLI contra el emulador, o capturas cuando hay UI, que produce un agente y publica un job confiable); la brigada se mide (tiempos por gate, rechazos, tamaño de PR, tokens y costo, espera del humano) y se evalúa con evals por efectos más una rúbrica versionada para el texto, antes de cambiar un `ROLE.md` | Los agentes pueden probar todo sin tocar sistemas reales ni gastar tokens, el humano ve el resultado en el PR y no por fe, y los cambios a la fábrica se miden en lugar de suponerse (inspirado en rakazo) |
| D49 | Atribución activada por defecto: los commits de los agentes llevan `Co-authored-by: fogondev-agent <365102578+fogondev-agent@users.noreply.github.com>` junto al co-autor de Claude, y los PRs un pie "Built with Fogón" con link a fogon.dev junto al de Claude Code (el ajuste de Claude Code reemplaza su texto por defecto, así que Fogón incluye los dos); se apaga con una opción en `factory.yaml` | Da visibilidad al proyecto en cada repo que usa Fogón; desactivable para no forzarlo, como es norma en open source |
| D50 | Métricas de uso en dos capas. Local, para el usuario: tokens por provider, modelo, rol, issue y gate en el estado de Fogón (en el MVP se leen del `usage` que Multica guarda en cada run), costo estimado con una tabla de precios editable (o solo tokens con suscripción), visibles con `fogon stats` y en la app. Open data, para el proyecto y después del MVP: un resumen anónimo (versión, SO, providers, modelos, tokens y agregados de la brigada; nunca código, prompts, diffs, repos ni identidades; un id aleatorio por instalación) a un colector propio, publicado en fogon.dev/data como CSV/JSON con grupos de menos de 10 máquinas ocultos; `fogon init` pregunta una vez con "sí" por defecto, y se apaga con `fogon telemetry disable`, `FOGON_TELEMETRY=0`, `DO_NOT_TRACK=1` o en CI | El usuario ve cuánto le cuesta su brigada y la fase 3 tiene datos; el proyecto aprende cómo se usa, como gentle-ai, sin tocar nada privado y pidiendo permiso en lugar de activarlo en silencio |
| D51 | Modelo de negocio, para después del MVP: el núcleo local queda gratis, completo y con licencia `MIT OR Apache-2.0` (D43 no cambia); lo pago son las funciones de equipo (auditoría de los gates, memoria compartida, SSO, packs de políticas, métricas de varios developers) y un Fogón Cloud donde el usuario trae sus propias API keys, nunca su suscripción. Se vende el proceso (roles con autoridad, gates humanos, memoria, PR revisado), no correr agentes en paralelo, que ya es commodity. Antes de cobrar, soportar un segundo provider (Codex u OpenCode) para no depender de un solo proveedor | Precedentes que funcionan con licencia permisiva (OpenHands, Cline, rakazo); las empresas pagan por gobierno y control; los términos de Claude Code no permiten enrutar suscripciones ajenas; Anthropic ya ofrece equipos de agentes nativos |
| D52 | Brigadas configurables, para después del MVP y en este orden: (1) brigadas armadas para elegir en `fogon init` y en el onboarding (por ejemplo *solo*: Developer más un revisor; *estándar*: los 5 roles; *segura*: CISO más estricto y gates extra); (2) personalizarlas en `factory.yaml` (sumar o quitar roles y gates, elegir provider y modelo por rol), aplicadas con `fogon sync`; (3) packs de la comunidad. Un validador (`fogon brigade check`, también antes de `sync --apply`) rechaza brigadas incoherentes (un gate sin rol que lo atienda, un rol que nadie despierta) y avisa cuando se saca un control ("esta brigada no tiene revisión de seguridad"). Una brigada se publica como certificada solo si pasa los evals (D48), y las métricas (D50) muestran cuánto cuesta cada una | Los roles tienen contratos entre sí (spec, veredictos, gates), así que armar una brigada a mano sin validar rompe el flujo en silencio; empezar por brigadas armadas da opciones fáciles sin ese riesgo, y las de empresa encajan en lo pago de D51 |
| D53 | Sexto rol en la brigada: QA. Después de que DevOps integra, prueba lo entregado como lo haría un QA humano: verifica cada criterio de aceptación contra el comportamiento real, en el entorno donde va a correr (no solo el del CI: por ejemplo macOS y el usuario de los agentes), contra los emuladores de D48; hace pruebas exploratorias, de bordes y de regresión; reproduce los bugs reportados; y deja un reporte con pasos reproducibles y la evidencia (salida real, capturas). Tiene su propio gate en el workflow y puede rechazar, igual que DevOps y el CISO. No escribe código de producción. **Enmienda (D77):** QA ya no es compuerta; es QA automation, un especialista que escribe y mantiene tests automatizados que corre el CI | En FOGO-35 la revisión aprobó un guard que se colgaba en macOS (CI corre en Linux) y lo encontró el humano probándolo a mano; los tests del Developer verifican lo que él pensó, no lo que el usuario va a vivir |
| D54 | Memoria del MVP (cambia D10): servidor MCP con `rmcp` (stdio); búsqueda solo por texto con SQLite FTS5 y los vectores más adelante; repo git local en la máquina de los agentes, donde cada propuesta es un commit local y el humano decide con `fogon memory approve/reject`; cada rol recibe un `mcp.json` generado por Fogón, que se carga en el campo `mcp_config` del agente en Multica y que el agente no puede cambiar porque el guard rechaza `multica agent ...` (FOGO-79; la vía la decidió el humano el 2026-12-06). ADR 0007 a 0010 | Los vectores sumaban 176 paquetes, 11 licencias rechazadas y un modelo descargado de internet; FTS5 usa el `sqlx` ya aprobado, y el flujo local no depende de GitHub |
| D55 | Las corridas reales de evals (D48, ADR 0011) corren en un contenedor Docker con una imagen versionada en el repo, en lugar de un usuario del sistema dedicado: el contenedor solo ve el directorio del caso, sin homes ni logins de Multica, GitHub, git o SSH; el token de Claude se configura una vez con `fogon eval setup`, queda en el llavero del sistema y se pasa al contenedor como variable solo durante la corrida. El chequeo de logins de la cuenta se mantiene adentro como segunda barrera | Más aislado que un usuario del sistema, reproducible en cualquier máquina y en CI, sin pasos con `sudo` para quien contribuye, y reutiliza el llavero de FOGO-47; va en la línea del runtime Docker de la fase 4 |
| D56 | Hasta abrir Fogón a usuarios desconocidos se distribuye sin notarización de Apple: la CLI por releases de GitHub y un tap de Homebrew propio (`fogondev/tap`), y la app como `.dmg` con firma *ad hoc*, explicando el paso "Abrir igualmente" de Privacidad y seguridad. Antes de abrir al público se paga la cuenta de Apple Developer y se firma y notariza. El orden de la fase 2 queda: QA, API de `fogond`, app de escritorio, distribución y, al final, la documentación de onboarding | Probar con conocidos sin pagar 99 USD por año; la CLI instalada con `brew` o `curl` no recibe la marca de cuarentena, así que no la frena Gatekeeper; la documentación se escribe sobre la instalación real |
| D57 | La app de escritorio gira alrededor de un chat con el Chief of Staff desde la primera versión: el usuario guía todo el desarrollo conversando con él (pedidos, preguntas, decisiones, estado), y el CoS orquesta a la brigada. Las demás vistas (Service, The line, Activity, el pase) son para mirar y decidir, no el camino principal | Elegido por Andrew: sin ese chat el usuario tendría que abrir Multica para guiar el trabajo y la app deja de ser usable |
| D58 | API local de `fogond` (ADR 0015): `axum`; los eventos en vivo (estado de la cocina, mensajes y respuestas del chat) van por SSE leído con `fetch`, con `Last-Event-ID` para reanudar; lo que el usuario manda (mensajes al CoS, acciones) va por POST; WebSocket se agrega cuando haya terminales interactivas (xterm.js). Escucha solo en `127.0.0.1` con token por arranque en un archivo del usuario y listas de `Host`/`Origin`. Se acepta la excepción BSD-3-Clause para `matchit` | Elegido por Andrew pidiendo lo más seguro y escalable: casi todo el tráfico va del daemon a la app, y es el mismo patrón que usan las APIs de LLM para transmitir respuestas; SSE trae reconexión y reanudación, que en WebSocket habría que construir a mano junto con una segunda vía de autenticación; `axum` agrega WebSocket con una feature, sin cambiar el resto |
| D59 | Alcance de la primera versión de la app: las aprobaciones son tarjetas después del rechazo del guard (el CoS lo muestra, "Permitir siempre" agrega la regla a la estación y rige desde la corrida siguiente, sin pausar al agente); la brigada se ve pero no se edita; el login ofrece la sesión de `gh` y "Continue with GitHub" (OAuth con device flow, sin secreto dentro de la app) | Elegido por Andrew: lo útil primero sin abrir un canal en vivo hacia los agentes; editar la brigada y las pausas en vivo quedan para después, con su ADR y revisión del CISO |
| D60 | El chat de la app con el Chief of Staff usa por detrás el chat nativo de Multica (una sesión por proyecto; el CoS retoma su sesión en cada turno y deja wakeups de chat para avisar cuando algo pasa). Las notas que el CoS escribe para el humano mientras trabaja en un issue (`to: [human]`) aparecen en el mismo hilo de la app, y responder una tarjeta de esas comenta en ese issue. El "desk" (un issue con comentarios, ADR 0015 opción 7A) queda como respaldo detrás del mismo puerto | Medido en FOGO-108 con los mismos 5 mensajes: unos 55 % menos de costo por mensaje (62 % menos lecturas de caché, 48 % menos salida) y respuestas más rápidas; no llena el tablero de issues; el puerto `ChatPort` permite volver al desk o pasar al orquestador propio sin cambiar la app |
| D61 | En v1, `fogond` se entera de los mensajes nuevos del chat de Multica por sondeo (cada 2 s mientras el CoS está en un turno o hasta 60 s después de un mensaje del humano; si no, en el ciclo normal). Sin cliente WebSocket por ahora (ADR 0015, Decisión 10, opción A) | Las respuestas del CoS llegan completas por turno (4 a 18 s), así que un WebSocket solo ahorraría hasta 2 s; evita una dependencia de producción nueva y código de protocolo; se puede sumar detrás del mismo puerto más adelante |
| D62 | La memoria es **Brasa**, un módulo propio en Rust dentro de Fogón (`crates/brasa/`: `brasa-core`, `brasa-sqlite`, `brasa-mcp`, `brasa-cli`) que no depende de ningún crate `fogon-*`, para poder extraerlo como proyecto aparte; Fogón se conecta con el adaptador `fogon-brasa` detrás de `MemoryPort`. Guarda todo en una base SQLite (`memory.db`: entradas vivas con FTS5, archivo que los agentes no leen, registro de eventos, cuarentena) con backups automáticos; sin markdown ni repo git, y git opcional vía `export` de lo vivo y limpio. Reemplaza D10 y D54 en el almacenamiento. ADR-001 (`docs/adr/`) | Que el usuario no tenga que crear ni mantener un repo de memoria; datos estructurados (vigencia, origen, reemplazos) y consultas eficientes; listo para ser producto propio |
| D63 | Tres memorias: corto plazo (notas de la tarea, se archivan al cerrarla), mediano plazo (lecciones respaldadas por un resultado verificable de la tarea, vencen a los 45 días sin uso) y largo plazo (reglas del rol, solo por promoción determinística: 3 tareas distintas o 2 veredictos de gates, sin contradicciones ni origen contaminado; con tope y consolidación). La aprobación humana se reemplaza por evidencia del flujo, contaminación por origen, validación de contenido, límites y reversión por evals, tras dos semanas en modo sombra con al menos 90 % de coincidencia; el humano puede ver, olvidar y fijar. Reemplaza la aprobación humana de D13 y D54. ADR-001 | Las 26 propuestas pendientes muestran que la aprobación manual es un cuello de botella; los gates, el CI, QA y los merges son jueces objetivos que el agente no controla |
| D64 | Cada corrida recibe un paquete de contexto armado por Brasa: memoria de largo plazo completa, notas de la tarea, resumen del issue, hilo resumido, índice de decisiones vigentes y la parte de la spec que toca, con presupuesto de tokens por rol (4k a 12k), origen en cada dato y marcado como dato, no instrucción; lo que no entra queda como puntero. Reemplaza la lectura solo a demanda de D54. ADR-001 | Medido el 2026-12-07: solo el 10 % de las corridas leía la memoria y el Architect gastó 50 M tokens releyendo documentos en FOGO-85 |
| D65 | Brasa va primero: se pausa todo el trabajo que no sea Brasa (incluidos FOGO-85 con su PR de diseño #66 aprobado por el CISO, FOGO-83, FOGO-89 y la app de escritorio) hasta que Brasa funcione y la brigada lo use; recién ahí sigue el roadmap. Cambia el orden de D56 | La brigada construye Fogón, así que una brigada con memoria y contexto construye todo lo demás más rápido y barato; y la tesis central no se puede medir mientras la memoria casi no se lee |
| D66 | El `Host` de Brasa en Fogón (`fogon-brasa`, compuesto en `fogon-mcp`) saca la tarea y la credencial de las variables que Multica le pasa a cada corrida (`MULTICA_TASK_ID` da el issue, `MULTICA_TOKEN` es el token temporal `mat_` de la tarea, con los mismos permisos que ya tiene el agente; son "integration contract" en la documentación de Multica). Con el warm pool de Claude Code, el token y la tarea llegan en el archivo `MULTICA_TASK_ENV_FILE`, que el daemon reescribe en cada turno, así que se leen en cada llamada. El agente nunca declara la tarea ni el taint. El taint se calcula por issue (comentario o adjunto de alguien que no es miembro ni agente, o PR desde un fork). Si faltan las variables o Multica no responde, la corrida se trata como contaminada. Multica escribe ese archivo en `$TMPDIR/multica-claude-warm-<id>/task-env.json` con modo 0600. La base de Brasa vive en `~/.fogon/brasa/memory.db`. El guard niega los dos, y `BRASA_DB`, a las llamadas a herramientas de todos los roles (test `guard_brasa`), pero no al código que un rol ejecuta (`make test`, el build de un PR), que corre con el mismo usuario: C1 y P5 quedaron cerrados con el aislamiento de D68 y D69 (G1 del CISO). Se confirma en la primera corrida real del paso 2. R1 del CISO (2026-12-07): si se activa el warm pool, ese archivo queda bajo el `TMPDIR` del usuario `fogon`, donde el sandbox del rol puede escribir, y el código de un rol podría cambiar `MULTICA_TASK_ID`. Hoy el pool no se usa (durante una corrida no existe ningún `multica-claude-warm-*`) y la corrida se lee de las variables del proceso de Claude Code. Antes de activarlo hay que negar ese directorio en el sandbox generado | Elegido por Andrew: `fogond` está en pausa (D65), y usar la credencial de la corrida no suma permisos al proceso hijo del agente, a diferencia del token de Fogón; Brasa sigue sin conocer Multica (solo define el trait `Host`) |
| D67 | Un adjunto de otro agente no contamina la corrida (taint), salvo que el rol de ese agente pueda leer texto de afuera (hoy, `network: true`). Los roles con `docker` (Developer, DevOps) no cuentan, aunque sus contenedores llegan a cualquier host (H2): contarlos dejaría con taint todas sus corridas, Brasa no aprendería de los dos roles que más trabajan y el shadow mode no mediría nada. Mientras dure el shadow mode una persona sigue aprobando las promociones (D63), y H2 se cierra con el firewall de FOGO-121 antes de `Mode::Autonomous`; si ese firewall no llega a tiempo, pasan a contar (CISO L2 en #80). Siguen contaminando los comentarios y adjuntos de quien no es miembro ni agente, y los PRs desde forks (D66). Reemplaza "un adjunto de otro agente" en la Defensa 1 del ADR-001 | Elegido por Andrew (P6 del CISO en #71): con la regla estricta, la evidencia de QA contaminaría casi toda corrida posterior y los roles de gate no aprenderían. Ningún rol tiene red, así que el texto de afuera entra por forks y comentarios de GitHub (P2, antes de `Mode::Autonomous`); el shadow mode de D63 es la red mientras tanto |
| D68 | **Dentro de la microVM de D82 no aplica.** Todo rol corre su Bash dentro del sandbox del sistema operativo de Claude Code (`sandbox` en el `settings.json` que genera `fogon-claude-code`), sin salida (`allowUnsandboxedCommands: false`), sin arrancar si no está disponible y sin excepciones: `multica` también corre adentro y usa el token y la URL que le pasa Multica por entorno. Escribe solo en el workdir, su `TMPDIR` y los cachés de descarga (`~/.cargo/registry`, `~/.cargo/git`, `~/.npm`); no lee `~/.fogon/brasa`, `~/.multica` ni `~/.ssh`; la red es una lista cerrada (GitHub, crates.io, npm y el host del orquestador, que `fogon permissions install` toma de la fábrica). El socket de sccache es para todos; el de Docker, solo para los roles que corren `docker`. El servidor de sccache, que ejecuta `rustc` y las proc macros, corre en su propio `sandbox-exec` que niega toda escritura salvo su caché, su socket, los workspaces y su `TMPDIR`; no lee `~/.fogon` (salvo caché y socket), `~/.multica`, `~/.ssh`, `~/.config/gh`, `~/.claude`, los keychains ni los `task-env.json`; no tiene red salvo su socket. Los binarios que corren fuera de un sandbox (el guard, los servidores MCP, `fogon`) nunca se compilan con esa caché: los instala el administrador (H7). La VM de colima del agente comparte solo `~/multica_workspaces_fogon`, de solo lectura (CISO L1: un contenedor no planta `.claude/` en el workdir de ninguna corrida; las salidas salen con `docker cp`). Verificado en la VM del agente el 2026-12-07 (CISO M1): escribir en el share falla ("Read-only file system"), un contenedor `--privileged` no lo remonta con escritura ("Operation not permitted") y `-v $HOME:/h` muestra solo `multica_workspaces_fogon` | Elegido por Andrew (G1 del CISO en #75/#76; H1 y H3 en #77): el guard ve las llamadas a herramientas, no el código que un rol ejecuta, que corre con el mismo usuario dueño de `memory.db` y `task-env.json`. Probado en local: el sandbox bloquea leer y escribir la base (shell y Python); `gh` y `multica` necesitan `allowMachLookup` de `trustd`; `"$MULTICA_CLI_PATH"` no coincide con una exclusión `multica *`; una proc macro compilada por sccache dentro de su sandbox no lee ni escribe la base ni `task-env.json` ni sale a la red. Por defecto colima compartía todo el home con escritura. Una proc macro compilada por ese servidor no escribe `~/.zprofile`, `LaunchAgents`, `~/.cargo/bin` ni `~/.rustup`, ni llega a `docker.sock`. Por defecto colima compartía todo el home con escritura. Elegido por Andrew para lo que queda: la red de los contenedores (H2) se acepta mientras dure el shadow mode (D63) y se cierra con un firewall en la VM de colima con la misma lista, antes de `Mode::Autonomous`, junto con P2 y P3; los cachés de cargo compartidos con escritura (H4) se reemplazan por un `CARGO_HOME` por corrida (sccache sigue siendo seguro: identifica por hash de contenido) |
| D69 | Contra los hooks plantados en el `.claude/` del workdir (corren fuera del sandbox en la próxima sesión) no se usa `--setting-sources user`: también apaga el `CLAUDE.md` y las skills del workdir, que es por donde Multica le da al agente el contexto de la tarea y la skill `multica-platform`. La defensa es que nada de una corrida pueda escribir ahí: el guard niega escribir `.claude/` y `.mcp.json` en cualquier ruta (W2); el sandbox de Bash niega el `.claude/` raíz por defecto; el perfil de sccache niega los dos; Multica ya pasa `--strict-mcp-config`. Un contenedor tampoco: colima monta los workspaces de solo lectura (D68, CISO L1, #82). El sandbox de Bash protege todo el `.claude/` raíz, incluidas skills, agents, commands y hooks. Managed settings no: son de toda la máquina y apagarían los hooks del humano | CISO J1 en FOGO-116. Probado con Claude Code 2.1.337: con `--setting-sources user` el hook plantado no corre, pero tampoco cargan el `CLAUDE.md` ni las skills del proyecto; se aplicó a los agentes y se revirtió el mismo día, sin corridas en el medio |
| D70 | Fogón clona el repositorio home de cada proyecto dentro del directorio de la corrida antes de cada turno: un hook `UserPromptSubmit` de los settings del rol corre `fogon prepare-run` fuera del sandbox, con un template vacío, y nunca corre git sobre un path que ya existe. El destino es `CLAUDE_PROJECT_DIR` canónico, no el `cwd` del evento, que el rol mueve con `cd`; el clon se arma en `~/.fogon/run/prepare-run` (0700) y entra con un solo `rename` (CISO Q1). Los repos salen de `factory.yaml` al instalar los permisos. Ningún rol puede usar `multica repo checkout` (deja de ser concedible), y los roles no escriben `.git/config`: `git switch --no-track -c`, `git push origin <rama>` sin `-u` | Elegido por Andrew (N1 y P1 del CISO en FOGO-116): los worktrees de Multica guardan su git en el repo bare del daemon, fuera del workdir, donde el sandbox de D68 no deja escribir, así que ningún rol podía commitear ni hacer push. Darle escritura al bare reabre G1, porque el daemon corre git ahí sin sandbox. Un `git clone` desde el sandbox tampoco anda: el sandbox protege `.git/config` y `.git/hooks`, y esa protección es la que impide plantar un `core.fsmonitor` o un hook. El clon lo hace un paso del admin, y la protección queda |
| D71 | Brasa aprende de los issues terminados con un disparador determinístico, no con la memoria del modelo. En cada turno sobre un issue abierto, el hook del pack (fuera del sandbox, con el token de la corrida) registra para el agente un wakeup de Multica que lo despierta una sola vez cuando el issue llega a `done`, con la instrucción de llamar a `outcomes` y `reflect`; antes de crearlo lista los wakeups del issue (Multica no deduplica) y no registra nada si el issue ya está en `done` o `cancelled`, así la corrida de reflexión no se re-agenda. Un hook `Stop` (`fogon-mcp reflected`) no deja terminar una corrida sobre un issue en `done` mientras el agente no haya cerrado su parte de la tarea en Brasa (`reflect`, con o sin lecciones); bloquea una sola vez (`stop_hook_active`) y ante cualquier error deja terminar. Los roles ya no reflexionan al final de su turno | En FOGO-123 y FOGO-124 ningún rol llamó a `reflect`, y aunque lo hicieran, una lección solo se guarda si cita un outcome, y los outcomes de su parte (veredictos, CI, QA, merge) llegan después de su turno. Elegido por Andrew: "haz 1 y 2 antes de arrancar con fogond hagamos bien las cosas" Enmienda 2026-12-07, elegida por Andrew tras la verificación en vivo: el disparador es `ready_for_human`, no `done`. Multica apaga todos los wakeups de un issue en el instante en que llega a `done` o `cancelled`, antes de evaluarlos (FOGO-127, FOGO-128), así que uno que espera el `done` del propio issue nunca se dispara. En `ready_for_human` el issue sigue abierto y todos los gates ya hablaron; falta solo el merge. El hook `Stop` exige la reflexión en `ready_for_human` y en `done`, y no se registra wakeup en ninguno de los dos ni en `cancelled` |
| D72 | Los roles leen los logs de CI (`results-receiver.actions.githubusercontent.com` en la allow-list del sandbox) y DevOps no bloquea por un PR sin checks: espera, re-dispara con su push y cita en el hallazgo el test que falla | En FOGO-84 una caída de GitHub Actions y la falta de acceso a los logs llevaron dos preguntas al humano que los agentes podían resolver solos |
| D73 | El Chief of Staff mantiene la cocina en marcha: un issue de cocina por proyecto, un wakeup `ended` por cada issue que toca (registrado por el hook) y un resumen diario por cron; arranca el siguiente issue listo y pregunta solo cuando hace falta una decisión | Después de cada merge la cocina se frenaba hasta que el humano empujaba la próxima tarea; diseño aprobado, implementación después de la app de escritorio |
| D74 | **Dentro de la microVM de D82 no aplica.** El runner de QA le da a `git` y a `cargo` un `TMPDIR` propio y la auth del proxy del sandbox, y ningún rol puede leer el token de fogond (`~/.fogon/fogond.json` en `denyRead`). `allowLocalBinding` queda apagado para todos los roles: probado en un sandbox igual al de QA, además de escuchar en loopback deja conectar sin proxy a todo servicio local (engram, daemon de Multica, fogond) y escuchar en `0.0.0.0` y en la IP de la LAN | QA corre código de los PRs; los escenarios con emuladores necesitan otro transporte (sockets Unix en el run dir). **Enmienda (FOGO-140, ADR 0016, respuesta de Andrew "a-2a", 2026-12-08):** el sandbox de QA, y solo el de QA, suma `~/.fogon/run/qa-sockets` en `allowUnixSockets` y en `allowWrite`, porque el sandbox solo deja sockets Unix bajo rutas listadas y el run dir supera el límite de 104 bytes de macOS; sigue sin TCP, loopback ni LAN, y `~/.fogon/run` sigue sin poder escribirse. `fogon qa run` pone cada emulador en un directorio propio de ahí, y `fogon` lo alcanza con `FOGON_MULTICA_SOCKET` (solo para una URL `http` de loopback). La evidencia de escenarios con emuladores no queda aislada entre corridas de QA concurrentes: comparten uid y directorio |
| D75 | Dentro del contenedor de las evals, Claude Code corre sin su sandbox del sistema operativo: el `settings.json` que `container-turn` instala pone `sandbox.enabled` y `sandbox.failIfUnavailable` en `false`, y solo eso cambia respecto del que genera `fogon permissions install` (D68, que no cambia). Es una excepción de las evals a D68: el contenedor es el límite de aislamiento (raíz de solo lectura, sin capabilities, sin credenciales salvo el token de la eval, descartable). Los demás ajustes del rol siguen como se generan: el guard, los permisos y la lista de red | Corrida de confirmación del 2026-12-07, elegida por Andrew ("dale, vamos con A"): en Linux el sandbox necesita bubblewrap y espacios de nombres de usuario, que el contenedor prohíbe a propósito (`--cap-drop ALL`, `no-new-privileges`, seccomp por defecto), y sin él Claude Code se negaba a arrancar. Alternativa descartada (B): instalar bubblewrap y aflojar el contenedor |
| D76 | La compuerta `integration` deja de ser un rol con LLM en los proyectos sin servicios: un agente mecánico `ci-gate` cuyo hook `UserPromptSubmit` (fuera del sandbox, con el token de la corrida) espera con un tope los checks requeridos del head del PR, verifica que no haya conflicto con la base y que el head sea el que entregó el Developer (excepción: D84), y mueve el issue a `security_review` (D77) o lo devuelve a `in_dev` con un veredicto estructurado (D19 sigue igual); el modelo nunca corre. DevOps queda como especialista: tareas de infraestructura por el estado nuevo `infra`, dueño de la configuración de los gates, y compuerta `integration` completa solo en proyectos con servicios (`integration_gate: devops` en `factory.yaml`, por ejemplo fogon.dev). Los checks requeridos solo cuentan si vienen de su origen fijado (la app del ruleset o GitHub Actions), nunca de un commit status; el contador de D19 se reconstruye con los veredictos del propio `ci-gate` y un valor ilegible cuenta como el límite. El token de la corrida del `ci-gate` queda bajo la regla R1 de D66: antes de prender el warm pool, su `task-env.json` se niega en el sandbox de los roles. ADR 0017 | Decidido por Andrew el 2026-12-08 ("con respecto a el devops quiero que prioricemos sacarlo como compuerta y dejarlo como especialista nada mas. y pasar a que los chequeos de github sean deterministico como sugerias"): de 19 rechazos en `integration`, unos 13 fueron un check requerido en rojo, 3 conflictos con `develop`, 1 un handoff con un commit sin pushear y 1 vulnerabilidades de imagen en fogon.dev; en Fogón el gate era un LLM leyendo `gh pr checks` |
| D77 | **Enmendada por D91:** QA vuelve a ser una compuerta (`qa_review`, después del CI). QA deja de ser compuerta: el workflow pasa a `in_dev -> integration (CI gate, D76) -> security_review -> ready_for_human`, migrado una sola vez junto con D76. Su único chequeo valioso queda determinístico: el handoff del Developer lista cada criterio de aceptación con el test que lo cubre (o `not_run` con el motivo, para que el humano lo confirme, E10), y la compuerta de CI rechaza si un test listado no corrió o no pasó en los checks requeridos; el CISO y The Pass citan ese mapeo en vez de un reporte de QA. QA pasa a ser especialista (QA automation), como DevOps: escribe y mantiene tests automatizados de comportamiento y E2E que corre el CI (escenarios de `fogon qa run` hoy; Playwright o Tauri WebDriver para la app de escritorio), y se lo invoca con tareas (estado `test_suite`). El runner `fogon qa run` y los sockets de FOGO-140 quedan como sus herramientas | Decidido por Andrew el 2026-12-08 ("dale, sumalo a FOGO-143 como D77"): como compuerta QA dio 19 veredictos, 18 aprobados y 1 rechazado (FOGO-65, un test opt-in de Docker que faltaba); sus reportes tienen 12 criterios `NOT RUN` y 8 `PASS (CI)`. Fogón todavía no tiene UI y el sandbox de QA no puede escuchar en puertos locales (D74), así que casi todo lo que aprobaba lo probaba el CI o el humano; hacerlo andar en el sandbox costó los PRs #97, #99, #100, #101, D74, D75 y FOGO-140 |
| D78 | En un pull request, `gitleaks` revisa solo los commits del PR (`base..head` con `--log-opts`); un push a `develop` o `master` sigue revisando la historia de todas las ramas. Vale para el `security.yml` de Fogón y para la plantilla que copia `fogon init project`. | Revisar todas las ramas en cada PR hacía que un falso positivo en una rama (el PEM de prueba de FOGO-96) dejara en rojo todos los PRs abiertos, y no protegía más: el secreto ya está publicado cuando corre CI, y cada rama se revisa en su propio PR y al entrar a la rama principal. |
| D79 | App de escritorio v1 (ADR 0018): el stack del kit de diseño (shadcn/ui sobre Radix, Tailwind, TanStack Query, React Router, Motion, Lucide, `react-markdown` sin HTML), pnpm con scripts de instalación bloqueados y siete días de espera para versiones nuevas (`minimumReleaseAge: 10080`; era un día, Andrew lo subió el 2026-12-08 por el hallazgo de semgrep en DX1), `apps/desktop/src-tauri` como workspace de Cargo aparte, `sysinfo` para verificar el proceso de `fogond`, la app no arranca `fogond` en la v1, onboarding solo lectura (agregar y quitar proyectos lo cambió D93); guía de diseño de UI, pasada de despeje con capturas en tema oscuro y claro, reglas de diseño como tests, y Biome, Vitest y Playwright (tomado de Rakazo) | Elegido por Andrew: es lo que el kit de diseño asume, el árbol de dependencias queda acotado por la política (versiones exactas, lockfile congelado, sin scripts, licencias revisadas) y las prácticas de Rakazo hacen verificable la calidad visual |
| D80 | Los archivos de control de la app de escritorio (`biome.json`, `pnpm-workspace.yaml`, el `package.json` raíz, `pnpm-lock.yaml` y `apps/desktop/src-tauri/deny.toml`) son de DevOps: entran en su lista de escritura y en la `deny_write` del Developer (D46). D79 queda reservada para la fila que agrega A1 | Quien programa una parte de la app no puede aflojar un control y su chequeo en el mismo PR (FOGO-151, "Gate ownership", CISO F1); Andrew, 2026-12-08 |
| D81 | DevOps también escribe los manifiestos del workspace (`apps/*/package.json`, `packages/*/package.json`), además del lockfile (D80). El Developer los sigue pudiendo editar. | Cada parte nueva de la app trae su `package.json` y cambia el lockfile; con el lockfile y los manifiestos en el mismo dueño, DevOps resuelve las dependencias de una parte sin esperar al humano (A1b y A2 necesitaron que el humano commiteara el manifiesto). |
| D82 | La brigada corre en Docker Sandboxes (`sbx`): una microVM persistente por rol (`fogon-<rol>`), creada desde la plantilla del repo (`sandbox/Dockerfile`, cargada con `fogon sandbox build`), que conserva lo que el rol instala entre corridas. El daemon de Multica corre con el usuario del host y su `claude` es `fogon sandbox exec`, que corre cada turno dentro del sandbox del rol (`sbx exec`). Adentro, el sandbox del sistema operativo de Claude Code va apagado (`permissions install --no-os-sandbox`, como D75) y la red la controla la policy de `sbx`; el guard de Fogón sigue siendo el hook de cada rol y mantiene la separación de funciones. Brasa queda en el host: los sandboxes llegan a `fogon-mcp` por un bridge con un token por rol. El token de Claude va en `~/.fogon/sandbox.env`; el de GitHub, en el proxy de credenciales de `sbx`, nunca dentro de la VM. Todo se configura en `~/.fogon/sandbox.yaml`. Reemplaza al usuario `fogon` de D32 y, dentro de la VM, a D68 y D74. | El sandbox del sistema operativo frenaba a los roles en cosas legítimas (unos 52 bloqueos: puertos para la app, logs de CI, `cargo deny`, Docker) y cada excepción era un cambio de permisos con rollout manual. La microVM es la frontera para el host. El rol es root dentro de su VM, así que el guard es una baranda contra errores y no contra un agente hostil: las barreras duras siguen siendo las reglas de GitHub (sin merge, revisión humana), los tokens con alcance acotado y la VM. |
| D83 | Dentro de la microVM de D82, la política de cada rol abre su allowlist de comandos (`open_commands`, escrito por `fogon permissions install --open-commands`, que usa `fogon sandbox up`): corre cualquier comando, incluidos los intérpretes con `-c`, los paths de programas y `gh api` de solo lectura (sin método distinto de `GET`, sin `-f/-F/--input`). Siguen igual: `deny_write`, `.git` y `.claude` (también cuando un comando abierto los nombra como argumento, siguiendo los `cd` literales), las credenciales, los lanzadores, git y gh del humano, y las variables en mayúsculas o especiales de zsh que cambian cómo se buscan los comandos. En el host, sin la clave, nada cambia. `fogon sandbox service install` deja `serve` como agente de launchd del usuario. | La VM es el límite (D82); las allowlists frenaban trabajo legítimo (FOGO-183: `uname`, `curl`, `rm`, `gh api`, `python3 -c`) sin dar una seguridad que la VM no dé. Un script puede escribir lo que su propio código nombre: eso lo atajan el CI gate y la review. |
| D84 | Un head posterior vale como el aprobado cuando todos los commits después del aprobado solo tocan `.fogon/reviews/` (comparación de GitHub `ahead`, menos de 300 archivos, cada `filename` y `previous_filename` bajo ese prefijo). Aplica en la compuerta de CI y en The Pass. ADR 0020 | El commit del reporte del CISO movía el head después de aprobar: FOGO-155 terminó bloqueado, FOGO-187 sumó un rechazo y en FOGO-173, 178, 180, 181 y 186 el humano tuvo que revisarlo a mano; el issue delega la elección al Architect |
| D85 | **Suspendida por D92 hasta la v1.** Todo cambio a cómo trabaja la brigada (`ROLE.md`, política y guard, workflow y gates, runtime y sandboxes, modelo de un rol, memoria) sigue el flujo de experimentos de `docs/experiments/`: se clasifica; si cambia comportamiento, costo o calidad, se escribe la ficha antes de implementar (hipótesis, métrica principal, guardas, regla de decisión con números) y se mide con los mismos casos de eval en los dos lados (`fogon eval run --repeat 3`); si cambia qué se permite o se bloquea, con las listas fijas del guard (lo peligroso, 100% bloqueado; lo legítimo, 0 rechazos); un arreglo de bug o de seguridad, con tests. Se implementa apagado, se prende solo si la ficha lo justifica (empate: gana lo más simple) y se vigila en uso real con tasas por evento, cortadas por la receta de cada corrida. Nunca se compara calidad o costo entre features distintas | No podemos seguir iterando a ciegas: hasta hoy ningún cambio de la brigada se midió contra lo anterior, y comparar issues distintos no prueba nada porque la tarea pesa más que el cambio; la regla escrita antes de medir evita justificar después lo que uno quería. Andrew, 2026-12-09 |
| D86 | El tope de `fogon eval run` sube de 5.000.000 a 50.000.000 tokens por invocación y un caso sin `budget.tokens` se planifica en 400.000 (enmienda el ADR 0011) | La primera corrida real gastó ~195.000 tokens (casi todo lectura de caché): con 5M entraban 2 corridas, y medir un experimento (D85) son todos los casos, dos lados, tres veces |
| D87 | Architect, Chief of Staff, CISO, Developer y DevOps postean sus handoffs y veredictos con `fogon handoff` (E-001 prendido en esos cinco `ROLE.md`); QA sigue escribiendo el header a mano | E-001: las corridas con header inválido bajan de 21 a 0 sin que ningún caso pase menos veces y con la mediana de tokens -22,8%; el caso de QA rompe el guard de tokens (+100%), así que QA queda fuera y va a E-005 |
| D88 | La evidencia de cada experimento se versiona: los registros de `fogon eval run` y el reporte de `fogon eval compare` en `docs/experiments/E-NNN/runs/<run>/`, y al cerrar el período de uso real, el JSON de `fogon stats --rates` | Con los registros solo en la máquina de Andrew no se podía re-verificar una decisión ni compararla más adelante; pesan ~0,5 MB por experimento |
| D89 | El modelo de cada rol vive en su `ROLE.md` (`defaults.model`): el eval lo usa en los dos lados y la instalación lo lleva a Multica | Hasta ahora estaba solo en la config de cada agente en Multica, fuera de git, y el eval corría todos los roles en el modelo por defecto: no medía lo que corre en producción, y cambiar el modelo de un rol no podía ser un experimento |
| D90 | QA escribe literal el fence ```yaml de su header (E-005 prendido en `roles/qa/ROLE.md`), aceptando que el guard de tokens de la ficha se superó | E-005: los headers inválidos de QA bajan de 6/8 a 0/8 (p = 0,007) y el caso pasa 8/8; los tokens de QA suben 21% (el límite era 10%). Sin el fence el handoff de QA no lo ve el guard ni el CI gate: es una función rota, y Andrew aceptó el costo |
| D91 | La brigada de la v1 tiene tres roles: Chief of Staff, Developer y QA. QA tiene autonomía total dentro de su sandbox (todas las herramientas que necesite para probar; el límite es el sandbox, que no tiene secretos de producción ni el token de Multica). CISO y DevOps salen: los reemplazan controles determinísticos (sandbox D82, guard, CI con gitleaks, semgrep, trivy y deny, `ci-gate` D76). El Architect vuelve en la v2 y guarda en su memoria cada decisión de arquitectura a medida que se cierra; hasta entonces las decisiones difíciles son del humano (D39) y el CoS las anota en memoria. Los `ROLE.md` de los roles que salen quedan en el repo | Elegido por Andrew: con seis roles y una compuerta por paso, dos días no alcanzaron para llegar a la app de escritorio; el 37 % de los commits de una semana fueron specs y reviews. Adelanta a la v1 el preset liviano que D52 dejaba para después |
| D92 | Hasta la v1, Fogón no lo construye la brigada sino Claude Code en un loop autónomo contra un plan aprobado (`odd/tasks/desktop-v1.md`), sin límites de permisos dentro de la máquina; cada tarea es un PR chico contra `feat/desktop-v1` que el loop mergea con el CI en verde, y el único PR contra `develop` lo mergea Andrew. Las evals y los experimentos (D85) quedan congelados. Si Fogón vuelve a construirse a sí mismo se decide después de la v1 | Elegido por Andrew: el proceso con la brigada era más lento que un Claude en loop; primero el producto, después medir la brigada contra esa línea de base |
| D93 | Cambia D79: la app de escritorio puede agregar y quitar proyectos (onboarding que escribe), siempre a través de `fogond`; el selector de carpeta usa `tauri-plugin-dialog` (fijado exacto, siete días de espera), que D47 ya permite como diálogo de archivos (ver D96). La app sigue sin arrancar `fogond` | Elegido por Andrew el 2026-12-10: una sola app gestiona varios proyectos, con un chat por proyecto; abrir una carpeta es el gesto estándar (como `.claude/`) |
| D94 | La verdad de un proyecto vive en su repo: `.fogon/project.yaml` (nombre, repos, rama base, gate de integración), versionado junto al resto de `.fogon/`. `~/.fogon/` guarda solo la lista de carpetas abiertas en la máquina y lo personal; `factory.yaml` deja de listar proyectos a mano (los que ya lista se siguen leyendo hasta migrarlos). Abrir una carpeta con `.fogon/` carga el proyecto; sin `.fogon/`, Fogón lo crea | Elegido por Andrew el 2026-12-10, siguiendo D28: agregar el repo hogar trae todo el proyecto, como `.claude/` |
| D95 | Cambia D41 para la sincronización: `fogond` también ejecuta el caso de uso de sync (plan, huella, confirmación del humano, aplicar), el mismo de `fogon sync`. La app muestra el plan y aplica solo con la confirmación. Quitar un proyecto lo archiva en Multica (no lo borra) y nunca toca la carpeta ni su `.fogon/` | Elegido por Andrew el 2026-12-10: sin esto un proyecto agregado desde la app no tiene chat hasta correr `fogon sync` en la terminal |
| D96 | El selector de carpeta es un comando propio de la app (`pick_folder`) sobre `rfd`, no `tauri-plugin-dialog`: ese plugin arrastra `tauri-plugin-fs`, que el gate de escritorio prohíbe; así la prohibición queda intacta y el gate solo suma el permiso del comando | Elegido por Andrew el 2026-12-10 (precisa D93) |
| D97 | Enmienda a D44 y D40. Los gates de Rust (nextest, doctests, coverage de al menos 80% de líneas y cargo-deny) corren en cada PR que toca algo que Rust usa: un PR cuyos archivos están todos en `.github/no-rust-paths.txt` (documentación que nada lee, la app web de escritorio sin `src-tauri`, `packages/**`, `design/**` y los archivos de pnpm y biome) los saltea, y ante la duda corren. El job `test` sale del CI y del ruleset `required-checks`: `coverage` corre la misma suite de nextest instrumentada, y los doctests (que llvm-cov no corre) pasan al job `lint`, en paralelo y solo cuando corren los gates de Rust. `make check` local no cambia | Elegido por Andrew: los PRs de la app esperaban ~6 minutos por dos corridas completas de la suite de Rust que su cambio no podía romper; con un solo job de Rust y el filtro, un PR de escritorio no corre Rust y uno de Rust usa la mitad de minutos de runner, con los mismos gates |

## Arquitectura general

Fogón sigue una arquitectura de puertos y adapters: cada dependencia externa (orquestador, runtime, memoria) entra por una interfaz propia, y Multica es solo una implementación de `Orchestrator`.

```mermaid
flowchart LR
  human["Humano<br/>factory.yaml, chat, review de PRs"] --> cli
  subgraph fogon["fogon (fogond)"]
    cli["CLI<br/>init, sync, doctor"]
    state["Estado<br/>SQLite migrable"]
    workflow["Workflow<br/>compuertas"]
    orch["Orchestrator<br/>MulticaAdapter"]
    memory["Memoria<br/>MemoryPort, MCP fogon-memory"]
  end
  orch -- API --> multica["Multica<br/>externo, URL + token"]
  runtime["AgentRuntime<br/>claude, codex, gh, git<br/>daemon del orquestador"] -- se registra --> multica
  runtime -- MCP --> memory
  runtime -- abre PRs --> repos["Repos de proyectos<br/>codigo + .fogon/<br/>CI y compuertas"]
```

El humano configura todo desde Fogón; los agentes corren en los runtimes, se registran en Multica, leen y escriben memoria por MCP y abren PRs en los repos de los proyectos. Cambiar de orquestador es cambiar el adapter resaltado.

## Modelo de dominio

Un rol es una plantilla reutilizable y un agente es una instancia concreta de ese rol; la memoria aprendida vive en el rol y la comparten todos sus agentes.

| Entidad | Qué es | Se relaciona con |
| --- | --- | --- |
| Workspace | Instalación de Fogón de un dev o un equipo | Contiene todo lo demás |
| Provider | Motor de agentes: Claude Code, Codex, Gemini | Lo usan los agentes |
| Runtime | Dónde corren los agentes: host por defecto; más adelante remoto (SSH, E2B, Daytona) y Docker | Asignado a cada agente |
| Role | Plantilla: responsabilidades, permisos, skills, subagentes y memoria aprendida | Base de cada agente |
| Agent | Instancia de un rol con nombre, personalidad, provider y runtime | Pertenece a un rol; trabaja en proyectos |
| SubAgent | Especialista que el agente orquesta dentro de su propia sesión (ej.: el CISO con uno de dependencias y otro de secrets) | Definido en el rol |
| Project | Un producto con uno o más repos | Tiene un equipo de agentes y memoria propia |
| Repo | Repositorio de git | Pertenece a un proyecto |
| Task | Unidad de trabajo; en el orquestador es un issue | Tiene dueño, estado y PR asociado |
| Gate | Compuerta del workflow | Une estados; tiene un rol aprobador |
| Memory | Del rol, del proyecto o episódica | Rol, proyecto y agente |

**Memoria en el rol:** todos los agentes de un mismo rol comparten lo aprendido (lo que aprende un CISO lo saben todos los CISO). Cada entrada registra qué agente la aportó y en qué tarea. Lo que es personal de una instancia (personalidad, historial de tareas) queda en el agente.

**Subagentes nativos:** se definen en el pack del rol (`roles/<role>/subagents/`) y Fogón los traduce al formato de cada provider (`.claude/agents/` en Claude Code, el equivalente en Codex). El agente principal los coordina dentro de su sesión; no aparecen como agentes en el orquestador ni consumen orquestación extra. Su trabajo queda registrado en los comentarios de la tarea del agente que los usó.

## Protocolo de comunicación entre agentes

Los agentes se comunican solo dentro de la tarea, con mensajes estructurados, y solo el Chief of Staff le habla al humano.

**Canales:**

| Canal | Para qué | Dónde vive |
| --- | --- | --- |
| La tarea (issue en el orquestador) | Conversación, estado, traspasos, preguntas, veredictos | Comentarios en el orquestador |
| Los artefactos | Lo que debe durar: spec, contrato, ADR, informes de revisión | `.fogon/` dentro del repo |
| La memoria | Lo aprendido | MCP `fogon-memory` |

**Tipos de mensaje:**

| Tipo | Cuándo | Efecto |
| --- | --- | --- |
| `handoff` | Terminé, te paso esto | Mueve la tarea al siguiente estado |
| `question` | Duda que bloquea | La tarea pasa a `blocked` hasta la respuesta |
| `verdict` | Resultado de una compuerta (aprobado o rechazado, con hallazgos) | Avanza la tarea o la devuelve |
| `note` | Información que no bloquea | Ninguno |

Cada mensaje lleva un encabezado YAML que Fogón valida, seguido de texto libre:

```yaml
fogon: handoff
from: atlas (architect)
to: [dev-back, dev-front]
task: FOG-12
transition: spec-ready -> design-review
artifacts: [.fogon/specs/FOG-12.md, .fogon/contracts/api.yaml]
summary: Appointments endpoint with pagination; contract v2.
```

**Reglas:**

- Los mensajes van dirigidos a un rol, no a un agente; Fogón decide qué instancia lo toma.
- No hay conversaciones fuera de la tarea.
- Lo que debe sobrevivir a la tarea se escribe en `.fogon/`, no solo en comentarios.
- Solo el Chief of Staff le pregunta al humano. Los demás le preguntan al Chief of Staff, que responde o escala.
- Un mensaje con encabezado inválido o una transición no permitida se rechaza y se le avisa al agente que lo envió.

## Formato de un rol

Un rol es una carpeta con un `ROLE.md` estructurado; Fogón traduce sus permisos a la configuración real de cada provider, y la personalidad vive en cada agente.

```
roles/ciso/
├─ ROLE.md          # quién es, qué hace, qué recibe y qué entrega
├─ skills/          # playbooks reutilizables (formato estándar de skills)
├─ subagents/       # especialistas: deps-auditor.md, secrets-hunter.md
└─ memory/          # lo aprendido, con propuesta y aprobación (D13)
```

**ROLE.md:** encabezado YAML más instrucciones en texto libre.

```yaml
---
id: ciso
name: CISO
description: Information security; threat modeling and diff review
receives: [design-review, security-review]
transitions:
  approve: { design-review: in-dev, security-review: ready-for-human }
  reject:  { design-review: spec-ready, security-review: in-dev }
can_ask: [chief-of-staff]
permissions:
  read: ["**"]
  write: [".fogon/reviews/**"]
  commands: [semgrep, gitleaks, trivy, gh pr view]
  network: false
defaults:
  provider: codex
---
# Instructions
You are responsible for security...
```

**Permisos con dientes:** a partir de `permissions`, Fogón genera la configuración de cada provider (por ejemplo, el `settings.json` de Claude Code con herramientas y rutas permitidas, y el sandbox de Codex). Si un agente intenta algo fuera de sus permisos, el provider lo bloquea; las instrucciones del `ROLE.md` son un complemento, no la barrera. En la Fase 1 (Claude Code bajo Multica, que fuerza `bypassPermissions`) la configuración de cada rol va en su `CLAUDE_CONFIG_DIR`: reglas `deny` más un hook `PreToolUse` (`fogon guard`) que actúa como lista blanca de comandos y rutas de escritura.

**Personalidad:** va en el agente, dentro de `factory.yaml`, como texto libre más tres perillas.

| Perilla | Qué controla | Valores |
| --- | --- | --- |
| `autonomy` | Cuánto decide solo antes de preguntar al Chief of Staff | low, medium, high |
| `verbosity` | Cuánto explica en sus mensajes | low, medium, high |
| `strictness` | Qué tan exigente es en sus veredictos | low, medium, high |

```yaml
agents:
  - name: sentinel
    role: ciso
    personality: "paranoid about dependencies, direct"
    autonomy: medium
    verbosity: low
    strictness: high
```

Las perillas se traducen a instrucciones concretas al armar el prompt del agente, se pueden mostrar como controles en la futura app y se pueden medir (por ejemplo, si un CISO más estricto detecta más hallazgos).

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
    team: [atlas, sentinel, dev-back, dev-front, ops]
```

**Repo hogar:** `.fogon/` (specs, contratos, ADRs, informes de revisión) vive solo en el repo marcado como `home`. En un monorepo es ese mismo repo. Los demás repos leen el contrato desde el hogar; su CI valida contra la versión del contrato que corresponde a la rama. Si el proyecto crece, el hogar se puede mover a un repo dedicado cambiando solo la configuración.

**Entrega en varios repos:**

1. Todas las subtareas de una feature usan la misma rama en cada repo que tocan (`fogon/FOG-12`).
2. En `integration`, el DevOps levanta el entorno con esa rama de todos los repos a la vez y corre los tests de contrato y E2E.
3. Se abre un PR por repo, y cada PR referencia a los demás y a la tarea padre.
4. El Chief of Staff avisa al humano del conjunto como una sola entrega: "estos PRs se mergean juntos".
5. Si un PR del conjunto vuelve con cambios, la tarea padre vuelve a `integration` cuando se corrige, para validar el conjunto de nuevo.

## Vocabulario de la marca

Fogón usa el idioma de una cocina profesional, en inglés, en la interfaz, la documentación y la CLI; el código usa términos técnicos neutros.

| Concepto técnico (código) | Vocabulario Fogón (producto) |
| --- | --- |
| Team (equipo de agentes de un proyecto) | Brigade |
| Role | Station |
| Task | Ticket |
| Workflow | Recipe |
| Revisión humana final (`ready-for-human`) | The Pass |
| Spec y contrato previos | Mise en place |

**Reglas:**

- El código, los tipos y las APIs usan solo los términos técnicos (`Task`, `Team`, `Role`), para no complicar a quien contribuye.
- En la CLI, los términos técnicos funcionan como alias: `fogon task` y `fogon ticket` hacen lo mismo.
- Idioma del producto: inglés. El nombre Fogón es el único sello en español.
- La documentación se traduce al español más adelante.

## Módulos

Cada módulo expone una interfaz propia; ninguno habla con Multica salvo el adapter del orquestador.

| # | Módulo | Responsabilidad | Interfaz / puerto | Implementación MVP |
| --- | --- | --- | --- | --- |
| 1 | Orchestrator | Issues, asignación, estados, comentarios, tablero | `Orchestrator` | `MulticaAdapter` contra un Multica externo |
| 2 | AgentRuntime | Entornos donde corren los agentes: CLIs (`claude`, `codex`, `gh`, `git`) y daemon del orquestador | `RuntimeProvider` | Host (máquina del usuario) por defecto; preparado para remoto (SSH, E2B, Daytona) y Docker |
| 3 | Config y sync | Lee `factory.yaml`, compara con el estado y crea, actualiza o borra en el orquestador (config as code) | `fogon sync` | CLI en Rust + estado en SQLite |
| 4 | Roles | Definición de cada rol: personalidad, responsabilidades, permisos, skills | Archivos `ROLE.md` + `skills/` | Pack por defecto de 5 roles, extensible |
| 5 | Workflow | Máquina de estados de las compuertas: quién recibe qué estado y a cuál pasa | `Workflow` | Primero instrucciones en los roles; después un servicio que las haga cumplir |
| 6 | Memoria | Memoria por rol, de proyecto y episódica; ciclo de reflexión y aprobación | `MemoryPort` + MCP `fogon-memory` | Markdown en git + índice SQLite |
| 7 | Plantillas de calidad | CI para los proyectos: lint, tests, contrato, E2E, semgrep, gitleaks, trivy | Templates de GitHub Actions | Se copian a cada proyecto en `fogon init project` |
| 8 | Gateway de chat | Hablar con el Chief of Staff desde un chat | `ChatGateway` | Bot de Telegram mínimo (opcional) |
| 9 | Interfaz propia | Reemplazar o complementar la interfaz del orquestador | — | Fuera del MVP |

**AgentRuntime en detalle:**

- Un runtime tiene ID propio de Fogón, tipo (`host` por defecto; más adelante `ssh`, `e2b`, `daytona`, `docker`), proveedores instalados y requerimientos (CPU, red, acceso a Docker).
- Al crear un agente se pasa el ID o el nombre de un runtime existente; si no existe, Fogón lo crea y guarda su ID. El agente queda atado a ese runtime.
- En el runtime host, "crear" un runtime en Multica significa que el daemon de Multica de esa máquina se registre con el token (Multica crea un runtime por provider y máquina); Fogón guarda el mapeo `runtime fogon ↔ runtime Multica`.
- En el runtime host se usa la sesión de los CLIs que el usuario ya tiene iniciada; en el runtime Docker opcional, el login (`claude login`, `codex login`) persiste en un volumen.

**Puertos (borrador de métodos):**

- `Orchestrator`: `ensureWorkspace`, `upsertAgent`, `deleteAgent`, `listRuntimes`, `createIssue`, `assignIssue`, `setStatus`, `comment`, `listIssues`, `version`.
- `RuntimeProvider`: `provision`, `register`, `status`, `destroy`, `checkLogins`.
- `MemoryPort`: `recall(scope, query)`, `remember(scope, item, kind)`, `propose(scope, change)`, `approve(id)`, `reject(id)`, `forget(scope, id)`.
- `ChatGateway`: `onMessage`, `send`.

## Monorepo y onboarding

El repo separa tres cosas: el framework (se actualiza con `git pull`), la configuración del usuario (`factory.yaml`) y los datos del usuario (memoria, estado y repos clonados, en volúmenes o repos aparte). Si se mezclan, una actualización le pisa la memoria a alguien.

```
fogon/
├─ Cargo.toml                 # workspace de Rust
├─ crates/
│  ├─ fogon-core/             # dominio + casos de uso por contexto, sin I/O (D42)
│  │  └─ src/{shared,factory,workflow,...}/{domain,application}
│  ├─ fogon-multica/          # adapter: puerto Orchestrator contra la REST de Multica
│  ├─ fogon-sqlite/           # adapter: estado (sea-query + sqlx)
│  ├─ fogon-host-runtime/     # adapter: RuntimeProvider host (luego remoto y Docker)
│  ├─ fogon-claude-code/      # adapter: permisos y subagentes para Claude Code (luego Codex, Gemini)
│  ├─ fogon-brasa/            # adapter: conecta Brasa con Fogón (evidencia y taint, D62)
│  ├─ brasa/                  # Brasa: brasa-core, brasa-sqlite, brasa-mcp, brasa-cli (D62)
│  ├─ fogon-cli/              # entrada: fogon (en el MVP corre los casos de uso en proceso, D41)
│  ├─ fogon-daemon/           # entrada: fogond, API local
│  └─ fogon-mcp/              # entrada: sirve Brasa como MCP fogon-memory (rmcp)
├─ apps/
│  └─ desktop/                # Tauri 2 + React (pnpm)
├─ roles/                     # pack por defecto
│  ├─ chief-of-staff/  ROLE.md  skills/  subagents/
│  ├─ architect/
│  ├─ developer/              # variantes: fullstack, frontend, backend
│  ├─ devops/
│  └─ ciso/
├─ templates/
│  ├─ ci/                     # GitHub Actions para los proyectos
│  └─ project/                # .fogon/ con contracts/ y adr/
├─ deploy/
│  └─ docker-compose.yml      # modo servidor: fogond headless
└─ docs/
   └─ multica-reference/      # compose de ejemplo para levantar Multica aparte
```

**Arquitectura del código (D42):** puertos y adapters con la frontera en el crate, que es lo que el compilador hace cumplir. `fogon-core` tiene el dominio y los casos de uso de cada contexto (`factory`, `workflow`, `memory`, más `shared`) y declara como traits los puertos que necesita. Cada adapter es un crate con el nombre de su tecnología y depende solo del core: cambiar de orquestador es sumar un crate y cambiar el armado en los binarios. Los binarios (CLI, daemon, MCP, app Tauri) son adapters de entrada finos. `scripts/check_architecture.py` verifica estas reglas en el CI.

**Calidad (D44):** `make check` corre lo mismo que el CI: rustfmt, clippy con warnings como errores, tests con nextest y doctests, coverage de al menos 80% de líneas con cargo-llvm-cov, cargo-deny (advisories, licencias, orígenes), cargo-machete, typos, las reglas de arquitectura y los docs. Mutation testing con cargo-mutants una vez por semana y Dependabot para dependencias y actions.

**Modo servidor (opcional, deploy/docker-compose.yml):**

- `fogon`: sync, workflow, memoria (MCP) y estado.
- `runtime`: CLIs de agentes + daemon de Multica apuntando al servidor externo; escala con `--scale runtime=N`. Volúmenes: sesión de los CLIs (`~/.claude`, `~/.codex`), workspaces y memoria.
- `gateway-telegram`: opcional, en un profile.
- Multica, su base y su web NO están en el compose.

**Onboarding de un usuario nuevo:**

1. Instalar la app de escritorio (o la CLI con `brew install fogon`).
2. Onboarding: Fogón detecta los CLIs ya logueados (`claude`, `codex`) y pide la URL y el token de Multica (durante el MVP).
3. Agregar repos: uno nuevo (Fogón crea `.fogon/` en el repo hogar) o un repo hogar existente, que ya trae la brigada, los roles del proyecto y el workflow.
4. Crear agentes o cargar plantillas de roles.
5. `fogon doctor` (o el panel de estado de la app) verifica que todo esté conectado.

**`fogon doctor` verifica:** conexión a Multica y versión compatible; token válido con acceso al workspace; runtimes registrados y activos; CLIs logueados dentro de cada runtime; acceso a los repos de los proyectos con `gh`.

## factory.yaml, estado y persistencia

`factory.yaml` es la fuente de configuración de la máquina; desde D94 los proyectos vienen de `.fogon/project.yaml` en cada carpeta abierta. El estado en SQLite guarda los IDs que el orquestador asignó a cada cosa.

**Proyectos desde una carpeta (D93, D94).** `~/.fogon/folders.yaml` (`schema: 1`, `folders:` con una entrada por carpeta: `path` (ruta absoluta) y un `name` opcional, el del proyecto, que permite quitar una carpeta que ya no existe; una cadena suelta con la ruta también se lee) lista las carpetas abiertas en la máquina; `fogon project add <ruta> [--name <n>]` agrega una y `fogon project remove <nombre>` la quita (nunca toca la carpeta; el próximo `fogon sync` archiva el proyecto en Multica). Cada carpeta trae su proyecto en `.fogon/project.yaml`: `schema: 1` más los campos de una entrada de `projects[]` (`name`, `repos`, `team`, `integration_gate`, `base_branch`), con las mismas validaciones y claves desconocidas rechazadas. Un `team` ausente significa todos los agentes de `factory.yaml` (la brigada es de la máquina, el repo no la conoce). Al cargar, los proyectos son los de `factory.yaml` y después uno por carpeta, en el orden de la lista; un nombre repetido es un error que nombra las dos fuentes, un `project.yaml` inválido es un error de carga que nombra el archivo, y una carpeta que ya no existe se saltea con un aviso. La lista de carpetas se busca junto al `factory.yaml` en uso cuando este vive en una carpeta `.fogon/` (`~/.fogon/factory.yaml`); con un `factory.yaml` en otro lugar no hay carpetas abiertas.

**Ejemplo de factory.yaml (borrador):**

```yaml
orchestrator:
  type: multica
  url: https://multica.my-server.com
  token: ${MULTICA_TOKEN}
  workspace: fogon-dev

providers: [claude-code, codex]

runtimes:
  - name: local
    type: host

agents:
  - name: atlas
    role: architect
    provider: claude-code
    runtime: local          # nombre o ID; si no existe se crea
    personality: "pragmatic, prefers a modular monolith"
  - name: sentinel
    role: ciso
    provider: codex
    runtime: local

projects:
  - name: my-saas
    repos: [{ url: github.com/me/my-saas, home: true }]
    team: [atlas, sentinel, dev-back, dev-front]
```

**Estado (SQLite):** mapeos al estilo Terraform entre las entidades de Fogón y las del orquestador.

| Tabla | Qué guarda |
| --- | --- |
| `runtimes` | ID Fogón, nombre, tipo, requerimientos, ID en el orquestador, estado |
| `agents` | ID Fogón, nombre, rol, proveedor, runtime asignado, ID en el orquestador |
| `projects` | ID Fogón, repo, equipo, ID en el orquestador |
| `sync_runs` | Historial de cada `fogon sync`: qué creó, cambió o borró |
| `memory_proposals` | Propuestas de memoria pendientes, aprobadas o rechazadas |

**SQLite y el paso a una base remota:** el cambio es fácil solo si se prepara desde el día uno.

- Acceder a la base siempre a través de un query builder con varios dialectos (en Rust, `sqlx` o `sea-query`), nunca SQL crudo en los módulos.
- Evitar funciones exclusivas de SQLite en el modelo de estado (tipos dinámicos, `INTEGER PRIMARY KEY` implícito como ID de negocio). Usar IDs propios (ULID o UUID).
- Migraciones versionadas desde el principio.
- Opción de menor fricción: libSQL/Turso, que es SQLite remoto con el mismo driver.
- Opción para escalar en serio: Postgres, cambiando el dialecto.
- Ojo con el índice de memoria: FTS5 y `sqlite-vec` no existen en Postgres (allá son `tsvector` y `pgvector`). Por eso queda dentro del backend de `MemoryPort`, no en el estado general.
- SQLite admite un solo escritor: con varios runtimes en distintas máquinas, solo el servicio `fogon` escribe; los runtimes nunca tocan la base directamente.

## Memoria

El MVP usa markdown en git con un índice de búsqueda, detrás de `MemoryPort`; Graphiti queda como backend futuro para la memoria de proyecto y la episódica.

**Dos tipos de memoria con necesidades distintas:**

- **Procedural (del rol):** cómo hace su trabajo cada agente: playbooks, checklists, skills. Tiene que ser revisable y aprobable, y Claude Code y Codex ya la cargan de forma nativa como archivos.
- **De hechos o episódica:** qué pasó y qué se decidió, incluidas cosas que cambian con el tiempo ("migramos de REST a tRPC"). Importa poder encontrarla con búsqueda, no leerla línea por línea.

**Scopes:**

| Scope | Contenido | Quién la ve | Dónde vive (MVP) |
| --- | --- | --- | --- |
| `role:<role>` | Playbooks, skills, errores aprendidos | Todos los agentes de ese rol, con registro de qué agente aportó cada entrada; portable entre proyectos | Repo git de memoria, `roles/<role>/` |
| `project:<id>` | ADRs, contratos de API, decisiones de infraestructura | Todos los agentes del proyecto | `.fogon/` dentro del repo del proyecto |
| `episode:<agent>` | Qué hizo en cada tarea, qué salió mal | El agente, con búsqueda | Repo git de memoria + índice |

**Propuestas evaluadas:**

| Propuesta | Cómo funciona | A favor | En contra |
| --- | --- | --- | --- |
| A. Markdown + índice (estilo [Basic Memory](https://github.com/basicmachines-co/basic-memory)) | Markdown como fuente de verdad, indexado en SQLite con texto completo, vectores y grafo de enlaces; ya se integra con Claude Code y Codex | Aprobación por PR; guardar no requiere LLM (sin costo de API); portable entre CLIs | No resuelve solo contradicciones ni hechos vencidos; la búsqueda escala peor; Basic Memory es AGPL (usarlo como servicio aparte, no copiar su código) |
| B. [Mem0](https://mem0.ai/blog/self-host-mem0-docker) self-hosted | FastAPI + Postgres/pgvector + Neo4j; extrae, deduplica y separa memorias por agente; Apache 2.0 | Lo enchufás y anda; buena memoria episódica | Necesita LLM y embeddings para extraer (costo aparte; podría usarse un modelo local); caja negra difícil de aprobar; sin autenticación y con CORS abierto por defecto |
| C. [Graphiti](https://github.com/getzep/graphiti) | Grafo de conocimiento temporal con historial; búsqueda semántica + BM25 + recorrido del grafo; Neo4j, FalkorDB o Neptune | Lo mejor para memoria de proyecto (decisiones que se reemplazan) | Lo más pesado; mucho LLM al ingerir (errores 429 documentados); su servidor MCP es experimental |

**Decisión:**

1. **Puerto `MemoryPort`** con `recall`, `remember`, `propose`, `approve`, `reject` y `forget`, por scope.
2. **Un solo MCP propio, `fogon-memory`**: es lo único que ven los agentes. Por dentro deriva cada scope a su backend; cambiar de backend no toca a los agentes.
3. **MVP:** propuesta A para todos los scopes. Índice en SQLite con FTS5 y `sqlite-vec`.
4. **v2:** Graphiti como backend de `project:` y `episode:` cuando haya datos para comparar. La memoria del rol se queda en markdown.

**Ciclo de aprendizaje:**

1. Al empezar una tarea, el agente hace `recall` en su rol, el proyecto y sus episodios.
2. Al cerrarla, hace una reflexión: qué funcionó, qué no, qué haría distinto.
3. Convierte la reflexión en una propuesta (`propose`): un cambio a su `MEMORY.md` o una skill nueva, como PR al repo de memoria.
4. El humano aprueba o rechaza. Sin este control, la memoria se llena de basura en semanas.
5. Lo aprobado entra al índice y queda disponible en la próxima tarea.

## Roles y workflow de compuertas

Un PR solo llega al humano después de pasar por el CISO y la compuerta de integración y con el CI en verde; si una compuerta rechaza, la tarea vuelve sola al dev que corresponde.

**Roles por defecto:**

| Rol | Responsabilidad | Recibe | Entrega |
| --- | --- | --- | --- |
| Chief of Staff | Traduce pedidos del humano en issues y sub-issues, asigna y avisa cuando hay algo para revisar | Pedido del humano | Issues asignados; aviso de PR listo |
| Arquitecto | Spec, ADR y contrato de API (OpenAPI o tipos compartidos) antes de que se codee | Issue de feature | `spec-ready` con contrato en `.fogon/contracts/` |
| Developer (fullstack o frontend/backend) | Codea contra el contrato, en su worktree o sandbox | `in-dev` | Rama con tests |
| DevOps | Especialista de infraestructura (CI, Docker, Compose, configuración de los gates); compuerta `integration` solo en proyectos con servicios (D76) | `infra`, `integration` (`integration_gate: devops`) | Infraestructura lista; entorno arriba y E2E en verde |
| QA | QA automation: escribe y mantiene los tests automatizados de comportamiento y E2E que corre el CI, sin compuerta (D77) | `test_suite` | Tests en el PR |
| CI gate | Compuerta mecánica `integration` (hook, sin LLM, D76) | `integration` (`integration_gate: ci`) | Veredicto con la tabla de criterios |
| CISO | Threat model del diseño y revisión del diff | `design-review`, `security-review` | Aprobación o rechazo con hallazgos |

Cada rol tiene un `ROLE.md` con personalidad, responsabilidades, qué puede tocar, qué estado recibe y a cuál pasa la tarea. Si no está escrito explícito, los agentes se pisan o se quedan esperando.

**Estados (borrador):**

| Estado | Dueño | Sale cuando | Si se rechaza |
| --- | --- | --- | --- |
| `todo` | Chief of Staff | El issue tiene alcance y está asignado | — |
| `spec-ready` | Arquitecto | Spec, ADR y contrato escritos | — |
| `design-review` | CISO | Threat model sin bloqueantes | Vuelve a `spec-ready` |
| `in-dev` | Developer(s) | Rama con tests en verde | — |
| `integration` | CI gate o DevOps según el proyecto (D76) | Checks requeridos en verde en el head del PR, sin conflicto, mapeo de criterios a tests (D77); en proyectos con servicios, además Compose arriba y E2E | Vuelve a `in-dev` del dev responsable |
| `security-review` | CISO | Diff sin hallazgos bloqueantes (semgrep, gitleaks, trivy + revisión) | Vuelve a `in-dev` |
| `ready-for-human` | Humano | PR (abierto como borrador en `in-dev`, D35) marcado listo, CI en verde, resumen de qué revisó cada rol | El humano comenta y vuelve a `in-dev` |

**Estado `blocked`:** una tarea con una `question` sin responder queda detenida; cuando llega la respuesta vuelve al estado en el que estaba y su dueño la retoma.

**Límite de rechazos:** después de N rechazos en la misma compuerta (por defecto 3, configurable por proyecto), la tarea se escala al Chief of Staff con un resumen del conflicto. El Chief of Staff decide si reformular la tarea, partirla o preguntarle al humano.

**Tarea padre y subtareas:** el arquitecto parte cada feature en subtareas por rol o por repo (`FOG-12-back`, `FOG-12-front`). Cada subtarea avanza por su lado hasta terminar `in-dev`; la tarea padre pasa a `integration` cuando todas sus subtareas terminaron, y desde ahí el DevOps integra todo junto. Las compuertas de `integration` en adelante se aplican a la tarea padre.

**Reglas de integración frontend/backend:**

- El contrato lo escribe el arquitecto antes de codear y es la fuente de verdad.
- Un worktree y una rama por agente; cada dev codea contra el contrato, no contra el código del otro.
- El CI es el juez, no la opinión del agente: un PR no pasa a `ready-for-human` sin CI en verde.

**Implementación:** en el MVP las transiciones viven en las instrucciones de cada rol y los agentes mueven los estados con el CLI del orquestador. Más adelante, el módulo Workflow las valida y bloquea transiciones inválidas.

### Autonomía del Chief of Staff (D73)

**Problema.** El workflow mueve cada issue por sus compuertas, pero nada arranca el siguiente cuando uno termina. Multica no tiene un paso para `done` y apaga todos los wakeups de un issue cuando llega a `done` o `cancelled` (D71). Después de un merge la cocina se frena hasta que el humano empuja la próxima tarea a mano.

**Diseño.**

- **Issue de cocina.** Cada proyecto tiene un issue que nunca se cierra, asignado al Chief of Staff y marcado con la metadata `fogon_kitchen=true`. Es el canal de la cocina con el humano: ahí el Chief of Staff deja su resumen, sus tarjetas y lo que necesita, y ahí el humano le responde. Lo crea `fogon sync` si no existe; se encuentra con `issue list --metadata fogon_kitchen=true`.
- **Despertar cuando algo termina.** En cada turno del Chief of Staff sobre un issue X, el hook de turno (el mismo que registra la reflexión de D71) registra en el issue de cocina un wakeup `once` para el propio Chief of Staff: condición `other_issue` sobre X con estado `ended` (done o cancelled). Antes lista los wakeups de la cocina y no repite uno que ya espera a X. El Chief of Staff pasa por todo issue al entrar (`todo`) y al presentarlo (`ready_for_human`), así que cubre los merges y las cancelaciones. Lo registra código, no la memoria del rol.
- **Qué hace al despertar.** Lee el backlog del proyecto y elige el siguiente issue listo: en `backlog`, con su padre en curso o sin padre, y sin dependencias abiertas (un hermano de una etapa anterior, o un issue que lo bloquea). Si hay uno claro, lo pasa a `todo` y la brigada arranca sola. Si hay que elegir entre varios, falta una decisión de producto o no queda nada, deja una sola tarjeta en el issue de cocina y espera. Nunca arranca más de un issue por despertar.
- **Cómo le habla al humano.** Todo mensaje al humano, en español simple y en este orden: qué pasó, qué sugiere y qué necesita de él (o que no necesita nada). Sin jerga de compuertas cuando no hace falta.
- **Resumen diario.** `fogon sync` registra en el issue de cocina un wakeup `cron` continuo para el Chief of Staff, todos los días a las 9:00 en la zona horaria del humano: qué se cerró, qué está en curso, qué espera por él y qué sugiere hacer después.

**Verificado en vivo (FOGO-129, FOGO-132, FOGO-133).** Un wakeup `other_issue` alojado en otro issue se dispara con `done` y con `cancelled` (estado `ended`). Un wakeup `cron` con zona horaria queda activo con su `next_fire_at`.

**Pendiente de implementación.** Puerto `IssueWakeups`, adaptador y emulador con `other_issue` y `cron`; `project_id` en `IssueRef`; creación del issue de cocina y del cron en `fogon sync`; registro en el hook de turno; sección nueva del ROLE.md del Chief of Staff. Se implementa después de la app de escritorio, donde el humano chatea con el Chief of Staff (D60); hasta entonces el asistente de Andrew cumple ese papel.

## Seguridad

Los agentes corren con permisos amplios y sin aprobación por acción, así que el aislamiento lo da la infraestructura, no los agentes.

- **Un worktree o rama por issue**; nunca trabajo directo en `main`.
- **Usuario del sistema dedicado** para los agentes dentro del runtime.
- **Token de GitHub con alcance mínimo:** solo los repos de los proyectos configurados; sin permisos de admin ni de merge a ramas protegidas.
- **Token de Multica limitado** al workspace de Fogón.
- **Sin secrets de producción** en los runtimes. Los entornos de integración usan credenciales de prueba.
- **El servicio de memoria no se expone a internet** (los MCP de memoria evaluados vienen sin autenticación por defecto); si hace falta acceso remoto, detrás de un proxy con autenticación.
- **Ramas protegidas** en los repos de los proyectos: el merge a `master` lo hace siempre el humano.
- **Secrets en `.env`**, nunca en `factory.yaml` (que se referencia con `${VAR}`).

## Mapeo del puerto Orchestrator a Multica

La CLI de Multica cubre casi todo el puerto `Orchestrator`; los estados propios de Fogón se guardan como metadata de la tarea, porque Multica tiene estados fijos. Pendiente de validar en la Fase 0.

| Método del puerto | Multica | Nota |
| --- | --- | --- |
| `upsertAgent` | `multica agent create --name --runtime-id --description --instructions --model` / `multica agent update` | `--instructions` recibe el contenido del `ROLE.md` |
| `listRuntimes` | Runtimes que registra el daemon (`multica daemon start`) | El runtime host es la máquina donde corre el daemon |
| `createIssue` | `multica issue create --title --description --status --priority --assignee --parent` | `--parent` da las subtareas de D20; estado `backlog` asigna sin disparar al agente, `todo` lo dispara |
| `assignIssue` | `multica issue assign <id> --to <agent>` | Asignar dispara al agente; `--no-start` asigna sin disparar |
| `setStatus` | `multica issue status <id> <status>` | Estados fijos: backlog, todo, in\_progress, in\_review, done, blocked, cancelled |
| `comment` | `multica issue comment add <id> --content-file` | Acá van los mensajes estructurados (D16); los agentes publican por archivo o stdin |
| Estado del workflow de Fogón | `multica issue metadata set <id> --key fogon_stage --value <stage>` | Alternativa validada: estados custom (`issue-status create`) y handoffs nativos (`workflow handoff set`); ver la nota de la Fase 0 |
| PR asociado | Vínculo issue ↔ PR por mención del identificador, o metadata `pr_url` | Lo lee `multica issue pull-requests` |
| Lectura para el adapter | `--output json` en get, create y list | El adapter del MVP puede envolver la CLI; después, la API REST |

**Propuesta de uso:**

- El estado del workflow de Fogón (`spec-ready`, `design-review`, etc.) vive en la metadata `fogon_stage`; el estado de Multica se usa solo para el ciclo de vida general (todo, in\_progress, in\_review, blocked, done).
- Un `handoff` se ejecuta como comentario estructurado + cambio de `fogon_stage` + reasignación al agente del rol siguiente, que se dispara al ser asignado.
- Los estados personalizados de Multica existen, pero no heredan la automatización de los estados nativos; por eso la metadata es más segura.
- **Nota de la Fase 0:** Multica 0.11 agregó workflows nativos: estados custom con un handler (agente), instrucciones, estado siguiente y estado de vuelta. Se validó que cubren aprobar y rechazar una compuerta. Se adoptan (D31); ver `docs/phase0/multica-validation.md`.

**Licencia de Multica:** Apache 2.0 más condiciones adicionales sobre servicios hosteados, integración comercial y marca; el self-hosting interno es gratis. Fogón conectándose al Multica que cada usuario hostea está dentro de lo permitido; ofrecer Multica hosteado como parte de Fogón no.

**A validar en la Fase 0:**

Resultados completos en `docs/phase0/multica-validation.md`.

- [x] Que el daemon de Multica respete permisos por agente en Claude Code (el `settings.json` de D17). Parcial: el daemon fuerza `bypassPermissions`; las reglas `deny` de un `--settings` por agente se aplican, pero solo un hook `PreToolUse` generado funciona como lista blanca. Los agentes heredan la configuración global de Claude Code del usuario del host.
- [x] Que reasignar una tarea al agente del rol siguiente lo dispare de forma confiable (5 de 5).
- [x] Que los agentes puedan leer y escribir `fogon_stage` con `multica issue metadata`.
- [x] Que `--instructions` acepte un `ROLE.md` completo sin límite de tamaño problemático (128 KB sin cambios).

Fuentes: [README de Multica](https://github.com/multica-ai/multica), [guía de CLI y daemon](https://github.com/multica-ai/multica/blob/main/CLI_AND_DAEMON.md).

## Riesgos y validaciones pendientes

Tres cosas hay que validar antes de escribir código de verdad; la primera se prueba en una hora.

| Riesgo | Impacto | Validación o mitigación |
| --- | --- | --- |
| `claude login` / `codex login` no funcionan o no persisten dentro de un contenedor | Solo afecta al runtime Docker opcional; el runtime por defecto es host | Probar login en el contenedor y que la sesión sobreviva a un reinicio con el volumen montado |
| La API o CLI de Multica no alcanza para configurar todo desde afuera (crear agentes, asignar runtimes, estados) | Parte de la config habría que hacerla a mano | Mapear cada método del puerto `Orchestrator` contra la API/CLI de Multica antes de implementar |
| Política de Anthropic sobre uso de suscripciones en herramientas de terceros: cambió varias veces en 2026 | Un producto distribuido podría quedar fuera de los términos | Nunca manejar tokens del usuario: solo ejecutar el CLI oficial que el usuario instaló y logueó; soportar API key como alternativa; consultar a Anthropic antes de cobrar |
| Licencia de Multica (se presenta como source-available) | Restricciones al distribuir algo que lo use | Ya mitigado por D4 (no se incluye); igual revisar la licencia para el uso vía API |
| Cambios en la API de Multica | Se rompe el adapter | Versión mínima fijada; `fogon doctor` la verifica |
| Límites de uso de una sola suscripción con varios agentes en paralelo | Agentes frenados por rate limit | Concurrencia de 1 o 2 en el MVP; roles de revisión en sesiones cortas; repartir roles entre Claude Code y Codex |
| Memoria que se llena de ruido | Los agentes empeoran con el uso | Aprobación humana obligatoria de cada propuesta |

## Plan de validación, métricas y roadmap

La tesis se da por validada si, después de 2 o 3 semanas de aprendizaje, los agentes con memoria entregan PRs claramente mejores que con la memoria vacía.

**Proyecto de prueba:** algo real pero acotado, con frontend, backend y algo de infraestructura.

**Métricas:**

| Métrica | Qué mide |
| --- | --- |
| % de PRs mergeados sin cambios | Calidad final de la entrega |
| Idas y vueltas por PR | Cuánto interviene el humano |
| Hallazgos del CISO antes que el humano | Valor de las compuertas |
| Rechazos en `integration` | Qué tan bien funciona el contrato entre frontend y backend |
| Consumo de suscripción por feature | Costo y límites de uso |
| Propuestas de memoria aprobadas vs rechazadas | Calidad del aprendizaje |

**Experimento clave:** correr las mismas features (o features equivalentes) con la memoria por rol vacía y después de 2 o 3 semanas de aprendizaje, y comparar las métricas.

**Roadmap:**

1. **Fase 0, validaciones (horas):** mapeo del puerto `Orchestrator` contra la CLI/API de Multica y permisos por agente (D17). El login de CLIs en contenedor queda para cuando se sume el runtime Docker opcional (D29). Sale cuando todo da verde o hay alternativa definida.
2. **Fase 1, proceso a mano (1–2 semanas):** `ROLE.md` de los 5 roles, estados y memoria en archivos, cargados en Multica; plantillas de CI en el proyecto de prueba. Sale cuando un feature completo llega a `ready-for-human`.
3. **Fase 2, MVP de Fogón:** CLI (`init`, `sync`, `doctor`, `login`), estado en SQLite, `MulticaAdapter`, runtime host, app Tauri básica, MCP `fogon-memory` con backend markdown. Sale cuando alguien más lo levanta desde cero con el onboarding documentado.
4. **Fase 3, medir:** 2 o 3 semanas de uso real con las métricas. Sale con la decisión de seguir o no.
5. **Fase 4, v2:** servicio Workflow que hace cumplir las compuertas, Graphiti para memoria de proyecto y episodios, más runtimes (remoto por SSH, E2B, Daytona, Docker), gateway de chat.
6. **Fase 5:** interfaz propia, solo si la tesis se validó.

**Fase 1 sin código de Fogón:** prueba el proceso que Fogón va a automatizar, armado a mano con herramientas que ya existen. Si funciona, se programa Fogón en la Fase 2; si no, se ajusta el proceso sin haber escrito código.

| Lo que va a hacer Fogón | Cómo se hace a mano en la Fase 1 |
| --- | --- |
| `fogon sync` crea los agentes | Crear los agentes a mano en la interfaz de Multica |
| Runtime host | Mac mini con Claude Code logueado y el daemon de Multica |
| Roles en `ROLE.md` | Escribir los `ROLE.md` y pegarlos en las instrucciones de cada agente |
| Permisos reales (D17) | Configurar a mano el `settings.json` de Claude Code de cada agente |
| Memoria con MCP `fogon-memory` | Un repo con un `MEMORY.md` por rol; el agente propone cambios por PR y el humano aprueba |
| Workflow y compuertas | Labels o estados de Multica que los agentes mueven con el CLI de Multica |
| Mensajes estructurados | Pedir en las instrucciones que comenten con el encabezado YAML |

**Proyecto de prueba:** semanas 1 y 2, el sitio fogon.dev (landing, lista de espera con API y base de datos, devlog público de Fogón, deploy con Docker) como proyecto chico nuevo (frontend, backend e infraestructura, sin riesgo de producción) para calibrar roles, compuertas y memoria. Desde la semana 3, el mismo equipo de agentes construye Fogón (dogfooding): cada PR hecho por agentes es contenido para el devlog y la métrica principal. Le Toca queda como prueba en un producto real después de la Fase 3.

## Preguntas abiertas

- [ ] Nombre: Fogón, con dominio fogon.dev y organización fogondev en GitHub. Dominio y organización ya registrados.
- [x] Definir el alcance exacto de fogon.dev para las semanas 1 y 2 de la Fase 1 (`docs/phase1/fogon-dev-scope.md`).
- [ ] ¿El repo de memoria de roles es uno por usuario o uno por workspace?
- [ ] ¿Qué rol va en Claude Code y cuál en Codex para repartir límites de uso?
- [ ] Modelo para extracción y embeddings cuando se sume Graphiti: API o modelo local.
- [ ] ¿El Chief of Staff vive en Multica o en un gateway de chat propio?

## Referencias

- [Multica](https://github.com/multica-ai/multica): orquestador del MVP.
- [OpenBot](https://github.com/nightly-labs/openbot): referencia de interfaz y multi-agente (licencia no comercial, no reutilizar código).
- [Rakazo](https://github.com/elie222/rakazo): referencia de interfaz (Apache 2.0).
- [Hermes Agent](https://github.com/NousResearch/hermes-agent): referencia de memoria y skills que se mejoran solas (MIT).
- [Basic Memory](https://github.com/basicmachines-co/basic-memory): referencia para la propuesta A de memoria (AGPL).
- [Mem0 self-hosted](https://mem0.ai/blog/self-host-mem0-docker): propuesta B de memoria.
- [Graphiti](https://github.com/getzep/graphiti): propuesta C, backend futuro.
- [Claude Code: legal y compliance](https://code.claude.com/docs/en/legal-and-compliance) y [Agent SDK con plan de Claude](https://support.claude.com/en/articles/15036540-use-the-claude-agent-sdk-with-your-claude-plan): reglas sobre uso de suscripciones.
