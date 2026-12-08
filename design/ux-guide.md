# Fogón — Guía de UX

Principios de interfaz y flujos para la app de escritorio, la CLI y la web.
Se basan en lo que Rakazo resolvió bien (Apache-2.0, `github.com/elie222/rakazo`), adaptado a Fogón.
Los diseños de referencia están en el lienzo "Fogón — Propuestas de identidad".

Regla general: **no reinventar patrones que ya funcionan**. Fogón se diferencia en la cocina (brigada, estaciones, compuertas, el pase, memoria por rol), no en cómo se hace un chat o una pantalla de configuración.

---

## 1. Principios

1. **Conversación primero, configuración después.** El usuario le dice al Chief of Staff lo que quiere en palabras. El Chief of Staff pide solo lo que le falta (un repo, un permiso, una decisión) en el mismo chat. Las pantallas de configuración existen, pero no son el camino principal.
2. **Una conversación continua.** El Chief of Staff tiene un solo hilo visible con el usuario. Las ejecuciones internas, reintentos y subagentes son detalle de implementación y se muestran como tarjetas, no como chats nuevos.
3. **Las tarjetas nunca bloquean.** Una pregunta, una aprobación o un plan propuesto es una tarjeta dentro del chat. El usuario puede seguir escribiendo; la tarjeta queda respondible hasta que alguien la conteste.
4. **Un solo interlocutor, todo visible.** Solo el Chief of Staff habla con el humano (D15). Todo lo demás se puede mirar en modo solo lectura: The line, el historial de cada ticket y los mensajes entre agentes.
5. **Revelación progresiva.** Cada pantalla muestra lo mínimo para la tarea común. Lo avanzado va detrás de una única sección "Advanced", sin subsecciones anidadas.
6. **Los permisos crecen desde el uso.** Se arranca estricto. Las listas de permitidos y bloqueados se completan desde tarjetas de aprobación reales, no desde categorías adivinadas en un formulario.
7. **La identidad es el único color.** La interfaz es neutra. El color se reserva para la identidad de cada rol y para el fuego (estado de la cocina). Ver la sección 8.

---

## 2. Primer arranque y onboarding

Rakazo crea el primer bot ("Chief") al registrarse y abre su chat directamente. Fogón hace lo mismo con el Chief of Staff.

Flujo (máximo 3 pantallas antes del chat):

1. **Bienvenida.** "Continue with GitHub" o "Use my GitHub CLI session". Chequeo automático de la estufa: `fogond`, CLIs detectados (`claude`, `codex`, `gemini`), `gh`.
2. **Dónde corre la cocina.** "This computer" (daemon local) o "Connect to an existing fogond" (por ejemplo, la Mac mini). Es el mismo patrón que la primera ejecución del escritorio de Rakazo ("This computer" / "Existing instance").
3. **Traer un proyecto.** Elegir una carpeta. Si tiene `.fogon/`, se importa la brigada del equipo (D28). Si no, se ofrece la brigada por defecto.
4. **Se abre el chat del Chief of Staff**, con un mensaje de bienvenida que resume la brigada y propone un primer ticket.

Lo que **no** va en el onboarding: elegir provider por rol, permisos, personalidad, memoria. Todo eso tiene valores por defecto razonables y se ajusta después, o se pide en el chat ("hacé al CISO más estricto").

Durante el MVP, la URL y el token de Multica se piden en el paso 2 si el usuario elige un orquestador externo.

---

## 3. Chat con el Chief of Staff

- **Composer:** Enter envía. Se puede seguir escribiendo mientras la brigada trabaja. **Stop** detiene la ejecución actual del Chief of Staff, no la de toda la brigada.
- **`@` en el composer** menciona un ticket, un rol, un repo o un archivo como contexto. No cambia a quién se le habla: el mensaje siempre va al Chief of Staff (D15).
- **`/` al inicio** ejecuta una acción o skill: `/plan`, `/status`, `/summary`, `/fire`.
- **Tarjetas en el chat:**
  - *Pregunta* con opciones de un toque (y siempre texto libre).
  - *Plan propuesto:* ticket, subtareas, rol y estación de cada una; acciones **Start cooking** / **Change plan**.
  - *Pregunta reenviada:* "El CISO pregunta, a través mío: …". Muestra el rol de origen con su color.
  - *Aprobación* (sección 5).
  - *Subagente:* estado **Running**, **Completed** o **Failed**, sin chat propio.
  - *Order up:* un ticket llegó al pase, con enlace a la vista del pase.
- **Cambios por chat con Undo.** Si el usuario pide cambiar algo de la brigada ("que el dev-front use Codex"), el Chief of Staff lo hace y muestra **Undo** en el chat, como Rakazo con las instrucciones de los bots.
- **Mensajes entre agentes:** se muestran como "Messaged" / "Message from" con el nombre del rol; al hacer clic se abre el intercambio en solo lectura.

---

## 4. La cocina (Service), The line y el pase

- **Service** es la vista de tablero: el riel de tickets en espera, las estaciones con su hornalla y el pase bajo la lámpara. El trabajo de los tickets vive acá, no en el chat. Si un agente necesita al usuario, lo pide el Chief of Staff con una tarjeta en el chat (mismo criterio que el ticket board de Rakazo).
- **The line** es la vista en vivo de cada agente: ticket, estado, últimas acciones, archivos tocados y rama. Es solo lectura, con un botón para preguntarle al Chief of Staff sobre lo que se está viendo.
- **Activity** (sidebar): lista de todas las ejecuciones con búsqueda por rol y filtros por estado y fecha, para encontrar una que falló o que espera al usuario. Es la misma idea que Activity en Rakazo, que reemplaza la lista habitual mientras está abierta.
- **El pase**: PRs vinculados con su CI, qué verificó cada estación, **Merge** / **Send back** con comentario, y las propuestas de memoria del ticket para aprobar o rechazar ahí mismo.

---

## 5. Permisos y aprobaciones

Rakazo resuelve esto con un modo global y tarjetas que van construyendo listas. Fogón adopta el mismo modelo, aplicado a cada estación:

- **Modo de aprobación** (por cuenta, con excepción por proyecto):
  - **Ask:** pregunta antes de todo lo que esté fuera de los permisos de la estación.
  - **Auto:** un modelo de aprobación deja pasar lo que encaja con el ticket y pregunta el resto.
  - **Never ask:** solo frenan las reglas de bloqueo.
- **Tarjeta de aprobación:** muestra exactamente qué quiere hacer el agente (`dev-back wants to run: pnpm add zod`). Acciones: **Allow once**, **Always allow for this station**, **Deny**.
- **Las listas crecen desde las tarjetas.** Cada "Always allow" se guarda en los permisos de la estación (`.fogon/roles/<role>/`) y se aplica como configuración real del provider (D17). En la pantalla de la brigada se pueden pasar entradas de Allow a Block o quitarlas.
- **Siempre preguntan, en cualquier modo salvo Never ask:** cambiar el `ROLE.md` de una estación, agregar una dependencia nueva, tocar secretos o variables de entorno, push a una rama protegida.
- **Ejecuciones sin nadie mirando** (tickets que corren de noche): la tarjeta se publica igual y notifica. Si nadie responde en 30 minutos, la acción no se hace y el ticket pasa a `blocked`.

---

## 6. Configuración de la brigada

Se abre haciendo clic en el nombre de un rol (en el chat, en The line o en Brigade).

Visible por defecto:
- Nombre, avatar (variante de Ember del rol) y estación.
- **How the brigade sees it:** una línea que describe para qué sirve la estación. El Chief of Staff la usa para decidir a quién asignar trabajo (equivale a "How other bots see it" en Rakazo).
- **Personality:** texto libre y las tres perillas (D18).
- **Memory:** lo aprendido, con autor y ticket (D13).

Bajo **Advanced** (una sola sección):
- **Recipe** (`ROLE.md`) con **historial de versiones** y restaurar.
- **Permissions:** las listas Allow/Block y la vista previa de la configuración generada para el provider.
- **Provider, model y runtime.**
- **Skills y subagentes.**
- **Export / Import** del rol como paquete.

Guardar abre un PR a `.fogon/` en el repo hogar (D28).

Plantillas de roles: cada plantilla muestra **un ejemplo de lo que entrega** y **todo lo que agrega** (instrucciones, skills, permisos) antes de **Add station**. Agregar la misma plantilla dos veces abre la estación existente.

---

## 7. Notificaciones y otros dispositivos

- Se notifica solo cuando algo necesita al usuario: una tarjeta en el chat o un ticket en el pase. Por defecto: "When it finishes or needs input".
- Ícono de barra de menú con el estado de Ember (brasas, cocinando, order up).
- La app móvil (futuro) se conecta al `fogond` del usuario: chat con el Chief of Staff, el pase y aprobaciones. No edita la brigada.
- Gateway de chat (futuro): mencionar al Chief of Staff desde Slack o Telegram, igual que Rakazo con sus canales.

---

## 8. Sistema visual

Adoptado de la disciplina de Rakazo, con la identidad de Fogón:

- **Tema oscuro por defecto**; claro como alternativa.
- **Superficies opacas** en orden: `background` = `sidebar` → `dialog` → `card`. Texto, bordes, hover y selección son tinta con opacidad, para que se lean igual sobre cualquier superficie.
- **El color es identidad y estado, nada más:**
  - Colores de rol: Chief of Staff `#5CE1E6`, Architect `#7FA6FF`, Developer `#FF9A3D`, DevOps `#A9B4CC`, CISO `#6EE7B7`.
  - Fuego (estado de la cocina): Ember `#FF6B2C`, Flame `#FF9A3D`, Core `#FFD166`.
  - Estados: success, warning, destructive.
- **Una sola acción primaria por vista.** En Fogón la acción primaria usa Flame (`#FF9A3D`) sobre texto Char (`#14110F`).
- **Destructivo neutral hasta que se usa:** el rojo aparece solo en el paso de confirmación.
- **Escala tipográfica fija:** 11, 12, 13, 14 (texto base), 15, 17, 22, 26, 32. Inter para interfaz, JetBrains Mono para IDs, rutas, comandos y la CLI.
- **Radios derivados de una sola variable** (`--radius: 12px`): controles `radius`, tarjetas `radius + 4`, diálogos grandes `radius + 8`, avatares y chips `full`.
- **Alturas de control:** 24, 28, 32 (por defecto), 36, 48. Botones uno al lado del otro tienen la misma altura.
- **Un borde de página:** títulos, encabezados de sección y etiquetas arrancan alineados con el título de la página.
- **Movimiento:** funcional y corto en la interfaz (100–200 ms). La personalidad animada vive solo en Ember, las hornallas y los momentos del pase. Todo respeta `prefers-reduced-motion`.
- **Íconos:** Lucide, 16 px, trazo 1.75. Los botones de solo ícono llevan nombre accesible y tooltip.
- **Accesibilidad:** contraste 4.5:1 en texto, foco visible, áreas de clic de al menos 32 px en escritorio y 44 px en táctil.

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
