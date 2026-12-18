# Kon v2 — Unslop Design Chart

Adapted from `https://github.com/erkamyaman/unslop-anything` design principles.

## Non-Negotiable Rules
1. **Function first**: Every control maps to real persistent state or interactive behavior. No fake stats, no placeholder avatars, no dead buttons.
2. **Zero AI-slop tropes**:
   - No arbitrary purple-indigo marketing gradients or decorative sparkle icons.
   - No thick left-border stripes on generic cards (status borders are reserved exclusively for semantic claim verdicts: Verified / Disputed / Unverified).
   - No excessive cards-in-cards nesting.
   - No narrated UI ("Click the button below...") or artificial three-word buzzphrases.
3. **Typography**:
   - Primary UI: `Plus Jakarta Sans` (Midnight & Light), `Space Grotesk` (Cyberpunk headings & controls).
   - Editorial Display: `Instrument Serif`.
   - Telemetry, citations, timestamps, and code: `JetBrains Mono` with `tabular-nums`.
4. **Themes (100% CSS-variable adaptive)**:
   - `midnight`: Deep slate navy (`#070b14`), cool blue primary accents (`#5b93ff`), warm ember secondary (`#d95a36`).
   - `light`: Crisp editorial paper (`#f3f6fb`), slate ink (`#0b1220`), cobalt accent (`#2563eb`).
   - `cyberpunk`: Carbon obsidian (`#07080a`), acid neon yellow (`#fcee0a`) primary, ice cyan (`#00e5ff`) telemetry, crimson (`#ff2a5f`) disputed, crisp architectural radii.
5. **Accessibility & Motion**:
   - Every interactive element pairs `:hover` with `:focus-visible`.
   - Never animate layout properties (`width`, `height`, `top`, `left`); only animate `opacity`, `transform`, `color`, `border-color`, `background-color`.
   - Respect `prefers-reduced-motion` and the user's explicit Reduced Motion toggle.
