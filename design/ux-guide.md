# Fogón — Guía de UX

Principios de interfaz y flujos para la app de escritorio, la CLI y la web.
Se basan en lo que Rakazo resolvió bien (Apache-2.0, `github.com/elie222/rakazo`), adaptado a Fogón.
Los diseños de referencia están en el lienzo "Fogón — Propuestas de identidad".

Regla general: **no reinventar patrones que ya funcionan**. Fogón se diferencia en la cocina (proyectos, un agente por proyecto, skills, el chequeo final, el pase, memoria por proyecto), no en cómo se hace un chat o una pantalla de configuración.

---

## 1. Principios

1. **Conversación primero, configuración después.** El usuario le dice al agente lo que quiere en palabras. El agente pide solo lo que le falta (un repo, un permiso, una decisión) en el mismo chat. Las pantallas de configuración existen, pero no son el camino principal.
2. **Una conversación continua.** El agente tiene un solo hilo visible con el usuario. Las ejecuciones internas, reintentos y subagentes son detalle de implementación y se muestran como tarjetas, no como chats nuevos.
3. **Las tarjetas nunca bloquean.** Una pregunta, una aprobación o un plan propuesto es una tarjeta dentro del chat. El usuario puede seguir escribiendo; la tarjeta queda respondible hasta que alguien la conteste.
4. **Un solo interlocutor, todo visible.** Solo el agente habla con el humano (D15). Todo lo demás se puede mirar en modo solo lectura: Activity, el historial de cada ticket y lo que el agente hizo en cada corrida.
5. **Revelación progresiva.** Cada pantalla muestra lo mínimo para la tarea común. Lo avanzado va detrás de una única sección "Advanced", sin subsecciones anidadas.
6. **Los permisos crecen desde el uso.** Se arranca estricto. Las listas de permitidos y bloqueados se completan desde tarjetas de aprobación reales, no desde categorías adivinadas en un formulario.
7. **La identidad es el único color.** La interfaz es neutra. El color se reserva para la identidad de cada perspectiva y para el fuego (estado de la cocina). Ver la sección 8.

---

## 2. Primer arranque y onboarding

Rakazo crea el primer bot ("Chief") al registrarse y abre su chat directamente. Fogón hace lo mismo con el agente.

Flujo (máximo 3 pantallas antes del chat):

1. **Bienvenida.** "Continue with GitHub" o "Use my GitHub CLI session". Chequeo automático de la estufa: `fogond`, CLIs detectados (`claude`, `codex`, `gemini`), `gh`.
2. **Dónde corre la cocina.** "This computer" (daemon local) o "Connect to an existing fogond" (por ejemplo, la Mac mini). Es el mismo patrón que la primera ejecución del escritorio de Rakazo ("This computer" / "Existing instance").
3. **Traer un proyecto.** Elegir una carpeta. Si tiene `.fogon/`, se importa la configuración del proyecto (`.fogon/project.yaml`). Si no, se ofrece una por defecto.
4. **Se abre el chat del agente**, con un mensaje de bienvenida que resume el proyecto y propone un primer ticket.

Lo que **no** va en el onboarding: elegir provider por proyecto, permisos, personalidad, memoria. Todo eso tiene valores por defecto razonables y se ajusta después, o se pide en el chat ("cargá siempre la skill de seguridad").

Durante el MVP, la URL y el token del orquestador remoto se piden en el paso 2 si el usuario elige un orquestador externo.

---

## 3. Chat con el agente

Cada proyecto tiene varios chats; cada chat es una sesión del agente con la memoria de ese proyecto. Las **perspectivas** (seguridad, arquitectura, infra, frontend, backend, QA) son skills que el agente carga: una fila de personajes atenuados que se iluminan mientras su skill está cargada.

- **Composer:** Enter envía. Se puede seguir escribiendo mientras el agente trabaja. **Stop** detiene la ejecución actual del agente.
- **`@` en el composer** menciona un ticket, un repo o un archivo como contexto. No cambia a quién se le habla: el mensaje siempre va al agente (D15).
- **`/` al inicio** ejecuta una acción o skill: `/plan`, `/status`, `/summary`, `/fire`.
- **Tarjetas en el chat:**
  - *Pregunta* con opciones de un toque (y siempre texto libre).
  - *Plan propuesto:* ticket, subtareas y estación de cada una; acciones **Start cooking** / **Change plan**.
  - *Pregunta reenviada:* "Seguridad pregunta, a través mío: …". Muestra la perspectiva de origen con su color.
  - *Aprobación* (sección 5).
  - *Subagente:* estado **Running**, **Completed** o **Failed**, sin chat propio.
  - *Order up:* un ticket llegó al pase, con enlace a la vista del pase.
- **Cambios por chat con Undo.** Si el usuario pide cambiar algo del proyecto ("que este proyecto use Codex"), el agente lo hace y muestra **Undo** en el chat, como Rakazo con las instrucciones de los bots.
- **Mensajes entre agentes:** se muestran como "Messaged" / "Message from" con el nombre del agente; al hacer clic se abre el intercambio en solo lectura.

---

## 4. La cocina (Service), Activity y el pase

- **Service** es la vista de tablero: el riel de tickets en espera, las estaciones con su hornalla y el pase bajo la lámpara. El trabajo de los tickets vive acá, no en el chat. Si un agente necesita al usuario, lo pide el agente con una tarjeta en el chat (mismo criterio que el ticket board de Rakazo).
- **Activity** (sidebar): lista de todas las ejecuciones con búsqueda por proyecto y filtros por estado y fecha, para encontrar una que falló o que espera al usuario. Es la misma idea que Activity en Rakazo, que reemplaza la lista habitual mientras está abierta.
- **El pase**: PRs vinculados con su CI, qué verificó cada estación, **Merge** / **Send back** con comentario, y las propuestas de memoria del ticket para aprobar o rechazar ahí mismo.

---

## 5. Permisos y aprobaciones

Rakazo resuelve esto con un modo global y tarjetas que van construyendo listas. Fogón adopta el mismo modelo, aplicado a cada estación:

- **Modo de aprobación** (por cuenta, con excepción por proyecto):
  - **Ask:** pregunta antes de todo lo que esté fuera de los permisos de la estación.
  - **Auto:** un modelo de aprobación deja pasar lo que encaja con el ticket y pregunta el resto.
  - **Never ask:** solo frenan las reglas de bloqueo.
- **Tarjeta de aprobación:** muestra exactamente qué quiere hacer el agente (`dev-back wants to run: pnpm add zod`). Acciones: **Allow once**, **Always allow for this station**, **Deny**.
- **Las listas crecen desde las tarjetas.** Cada "Always allow" se guarda en los permisos del proyecto y se aplica como configuración real del provider (D17). 
- **Siempre preguntan, en cualquier modo salvo Never ask:** cambiar las skills o el perfil del agente, agregar una dependencia nueva, tocar secretos o variables de entorno, push a una rama protegida.
- **Ejecuciones sin nadie mirando** (tickets que corren de noche): la tarjeta se publica igual y notifica. Si nadie responde en 30 minutos, la acción no se hace y el ticket pasa a `blocked`.

---

## 6. Configuración del proyecto

Se abre desde el proyecto (D98, D105): cada proyecto tiene un solo agente.

Visible por defecto:
- Nombre, repos y rama base.
- **Done criteria:** qué significa "terminado" para este proyecto; el agente los lee y `fogon check` los verifica.
- **Memory:** lo aprendido por el proyecto, con autor y ticket (D13).

Bajo **Advanced** (una sola sección):
- **Perfil de agente:** provider, modelo, runtime, esfuerzo y perfil de harness (`lean` o `guided`).
- **Skills** que el agente puede cargar (seguridad, arquitectura, infra, frontend, backend, QA).
- **Permissions:** las listas Allow/Block y la vista previa de la configuración generada para el provider.

Guardar abre un PR a `.fogon/` en el repo hogar (D28).

---

## 7. Notificaciones y otros dispositivos

- Se notifica solo cuando algo necesita al usuario: una tarjeta en el chat o un ticket en el pase. Por defecto: "When it finishes or needs input".
- Ícono de barra de menú con el estado de Ember (brasas, cocinando, order up).
- La app móvil (futuro) se conecta al `fogond` del usuario: chat con el agente, el pase y aprobaciones. No edita la configuración del proyecto.
- Gateway de chat (futuro): mencionar al agente desde Slack o Telegram, igual que Rakazo con sus canales.

---

## 8. Sistema visual

El sistema visual (temas, superficies, color, tipografía, espaciado, alturas, radios, movimiento, íconos y
accesibilidad), el catálogo de componentes y la receta para construir una pantalla nueva viven en
[`ui-design.md`](ui-design.md); los valores, en `tokens.json`. Esta guía cubre los flujos; aquella, cómo se dibujan.
Donde las dos difieran, mandan `ui-design.md` y `tokens.json`.

---

## 9. Reutilizar código de Rakazo

Rakazo es Apache-2.0 y usa React, Tailwind y shadcn/ui sobre Base UI, el mismo ecosistema que la interfaz de Fogón (Tauri 2 + React, D30). Antes de construir componentes desde cero, evaluar:

- `packages/ui-tokens` y `packages/ui-web` (tokens, componentes y alturas de control).
- `packages/chat-ui` (composer, mensajes, tarjetas).
- La skill `ui-design` en `.agents/skills/ui-design/` como modelo para la skill de diseño de Fogón.

Si se reutiliza código: conservar el aviso de licencia y el `NOTICE`, indicar los cambios hechos y no usar la marca ni el nombre de Rakazo. Revisar las dependencias que arrastre cada paquete antes de copiarlo.

---

## Fuentes

- Rakazo: `README.md`, `PRODUCT.md`, `DESIGN.md`, `docs/getting-started.md`, `docs/bots-and-chats.md`, `docs/groups.md`, `docs/approvals.md`, `docs/board.md`, `.agents/skills/ui-design/references/visual-system.md` y `components.md` — https://github.com/elie222/rakazo
- Sitio de Rakazo — https://rakazo.com
