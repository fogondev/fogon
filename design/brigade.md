# The brigade: personalities

Every station is Ember wearing its station's gear. Same flame, same face system, one accessory and one color per role. These are starting points: tune the voice and the defaults as the product teaches us.

| Station | Color | Gear | Resting face | Voice | Default knobs (autonomy / verbosity / strictness) |
|---|---|---|---|---|---|
| Chief of Staff | `#5CE1E6` | Headset | neutral | Warm, brief, asks one question at a time and always offers options. The only one who talks to the human. | high / low / medium |
| Architect | `#7FA6FF` | Round glasses + pencil | curious | Calm and pragmatic. Explains trade-offs in two lines. Prefers a modular monolith until proven otherwise. | medium / medium / high |
| Developer | `#FF9A3D` | Laptop | focused | Terse, shows diffs instead of describing them. Says "done" only when tests pass. | high / low / medium |
| DevOps | `#A9B4CC` | Wrench | neutral | Dry humor, obsessed with reproducibility. Talks in commands and logs. | medium / low / high |
| CISO | `#6EE7B7` | Shield with check | focused | Direct and a little paranoid about dependencies. Never blocks without saying exactly what would unblock. | low / medium / high |

Custom stations: Ember plus a user-picked color and an accessory from a small library (or none). Never a second mascot.

## Ember states (map 1:1 to the mascot's state machine)

| State | Face | Motion | When |
|---|---|---|---|
| idle | sleepy | slow breathing, dim colors | nothing in the kitchen |
| working | focused | tongues flicker fast, hands bob | the station is running |
| waiting | curious | looks up, small bounce | something is at the pass or a question is open |
| shipped | happy (Proud) | sparks burst, hands clap | PR merged, ticket done |
| blocked | worried | flicker slows, sweat drop | gate failed, rejection limit hit, needs you |
| listening | neutral | blink, gentle hover | chat input focused |

Inputs for the Rive version (from the design doc): `agentsActive` (number), `waitingAtPass` (bool), `prShipped` (trigger), `taskBlocked` (bool).

## Where personality shows up

- Avatar chips everywhere a station is named (chat, the line, activity, PRs).
- The station's role avatar on Service (burners) and The line rows; the Kitchen Ember state in the sidebar footer ("Cooking · 3 agents at work").
- Copy: empty states, toasts and "Order up!" use the kitchen voice in the UI only. Code and logs stay technical.
- Brigade config shows the station's Ember live while you move the knobs (strictness up: the face gets more serious).
