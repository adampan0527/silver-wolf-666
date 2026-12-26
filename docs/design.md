# Design System: silver-wolf-666 (IPC Strategic Terminal)

## 1. Visual Theme & Atmosphere

`silver-wolf-666` is a Windows desktop combat simulation workbench built around the identity of the **Interastral Peace Corporation (IPC) Strategic Evaluation Terminal**—cold, disciplined, and relentlessly analytical. Rather than adopting the loud, neon-drenched cyberpunk tropes typical of gaming tools, the interface channels the quiet authority of institutional quantitative terminals (like TradingView) and modern desktop engineering environments (like Linear and VS Code).

The visual philosophy follows a strict **90 / 8 / 2 chromatic discipline**: 90% cool dark-slate neutrals that establish structural order, 8% crisp data-cyan (`#38bdf8`) representing live combat telemetry and Action Value (AV) timelines, and 2% IPC Amber Gold (`#e5a93c`) reserved exclusively for primary execution triggers and peak performance metrics. Every pixel is engineered for long-duration numerical auditing on Windows displays—zero glare, zero decorative clutter, and strict tabular alignment.

What defines `silver-wolf-666` is its reliance on **surface elevation over borders** and **monospaced numerical precision**. Instead of heavy drop shadows or glowing frames, depth is communicated through a four-step dark slate ladder (`#0d0f14` → `#10131a` → `#141821` → `#1c222e`) paired with whisper-thin hairline dividers. Every damage number, speed breakpoint, and AV timestamp locks into vertical alignment via `tabular-nums`, turning dense combat logs into scannable financial-grade ledgers.

**Key Characteristics:**
- Deep charcoal-slate canvas (`#0d0f14` / `#10131a`) eliminating pure-black halation during long sessions
- Dual-track typography: clean Windows-native Sans for UI chrome, strict Monospace (`tabular-nums`) for all combat data
- IPC Amber Gold (`#e5a93c`) primary accent — authoritative, corporate, strictly rationed to 2% of the viewport
- Data Cyan (`#38bdf8`) telemetry accent — representing active simulation nodes, AV tracks, and focus states
- Surface-stepped elevation replacing heavy drop shadows and neon glows
- Desaturated combat element pills (14% tinted backgrounds) preventing visual fatigue
- Fixed Windows App Shell architecture with independent internal scroll regions

## 2. Color Palette & Roles

### Primary
- **IPC Amber Gold** (`#e5a93c`): The core brand accent — a muted, institutional gold used exclusively for primary execution CTAs (e.g., "Run Simulation"), peak KPI highlights, and active focus indicators.
- **IPC Amber Hover** (`#f0b952`): Interactive hover state for primary gold buttons.
- **Data Cyan** (`#38bdf8`): The primary telemetry color — used for Action Value (AV) progress bars, selected timeline nodes, active tabs, and interactive data links.
- **Data Cyan Hover** (`#5ccbff`): Elevated hover state for telemetry controls and links.

### Secondary & Accent
- **Positive Emerald** (`#34d399`): Muted green for positive numerical diffs (e.g., `+4.2% DPAV`) and completed batch runs.
- **Negative Crimson** (`#f87171`): Desaturated red for negative diffs, error logs, and failed condition checks.
- **Warning Ochre** (`#fbbf24`): Soft amber-yellow for non-blocking simulation warnings (e.g., speed tuning desync).
- **Windows Close Red** (`#c42b1c`): Native Windows titlebar close button hover background.

### Combat Element Pills (Desaturated 20% + 14% Alpha Fill)
- **Imaginary** (`#e5c158` / `rgba(229, 193, 88, 0.14)`): Primary element tag for Silver Wolf LV.999 / 666 templates.
- **Quantum** (`#8b7cf6` / `rgba(139, 124, 246, 0.14)`): Classic Silver Wolf / Quantum debuff indicators.
- **Fire** (`#e86a5a` / `rgba(232, 106, 90, 0.14)`): Fire element tag.
- **Ice** (`#5bc0eb` / `rgba(91, 192, 235, 0.14)`): Ice element tag.
- **Lightning** (`#c084fc` / `rgba(192, 132, 252, 0.14)`): Lightning element tag.
- **Wind** (`#4ade80` / `rgba(74, 222, 128, 0.14)`): Wind element tag.
- **Physical** (`#cbd5e1` / `rgba(203, 213, 225, 0.14)`): Physical element tag.

### Surface & Background
- **Shell Obsidian** (`#0d0f14`): Lowest structural layer — custom window titlebar, left navigation rail, and bottom IDE status bar.
- **Canvas Slate** (`#10131a`): Main workspace backdrop behind resizable panels.
- **Panel Charcoal** (`#141821`): Primary container surface for data tables, timeline swimlanes, and configuration cards.
- **Elevated Steel** (`#1c222e`): Interactive hover states, dropdown menus, tooltips, and secondary buttons.
- **Active Slate** (`#232b3a`): Pressed button states and active table rows.
- **Light Mode Override ("IPC Porcelain Audit")**: Optional daytime theme swapping surfaces to `#f1f3f6` (Shell), `#f7f8fa` (Canvas), and `#ffffff` (Panel) with `#18202c` primary text.

### Neutrals & Text
- **Primary Ice** (`#e6eaf2`): High-contrast primary text and core numerical values — deliberately softer than pure white (`#ffffff`) to prevent astigmatic glare.
- **Secondary Slate** (`#94a0b4`): Table headers, form labels, and panel titles.
- **Muted Pewter** (`#5f6b80`): Placeholders, disabled controls, and secondary log timestamps.
- **Inverse Dark** (`#0d0f14`): High-contrast dark text placed on top of IPC Amber Gold buttons.

### Semantic & Borders
- **Border Subtle** (`rgba(255, 255, 255, 0.06)`): Internal panel dividers and horizontal table row hairlines.
- **Border Default** (`rgba(255, 255, 255, 0.10)`): Standard panel outlines and default input field borders.
- **Border Strong** (`rgba(255, 255, 255, 0.18)`): Hovered input borders and draggable split-pane handles.
- **IPC Amber Muted** (`rgba(229, 169, 60, 0.14)`): Flash highlight background for freshly recalculated values.
- **Data Cyan Muted** (`rgba(56, 189, 248, 0.14)`): Selected table row and active timeline node fill.

### Gradient System
- Data tables, form controls, and interactive cards remain **strictly gradient-free** for crisp subpixel rendering on 1080p and HiDPI Windows monitors.
- Directional dark legibility scrims (`linear-gradient` overlays) are permitted exclusively over approved Silver Wolf LV.999 atmospheric backdrops and endgame mode banners to guarantee high text contrast.

## 3. Typography Rules

### Font Family
- **UI / Interface**: `"Segoe UI Variable"`, `"Inter"`, `"HarmonyOS Sans SC"`, `"Microsoft YaHei UI"`, `sans-serif`
- **Data / Telemetry**: `"JetBrains Mono"`, `"Cascadia Code"`, `"Consolas"`, `monospace`

### Hierarchy

| Role | Font | Size | Weight | Line Height | Letter Spacing | Notes |
|------|------|------|--------|-------------|----------------|-------|
| KPI Metric | JetBrains Mono | 22px | 600 | 1.15 (tight) | -0.02em | Primary summary numbers (Total DMG, DPAV) |
| View Title | Segoe UI Variable | 16px | 600 | 1.25 | -0.01em | Top-level workspace headers |
| Panel Header | Segoe UI Variable | 14px | 600 | 1.30 | 0.01em | Dockable panel titles |
| Body / Control | Segoe UI Variable | 13px | 400–500 | 1.45 | normal | Standard desktop UI text, buttons, inputs |
| Compact Table | Segoe UI Variable | 12px | 400 | 1.40 | normal | Dense combat log descriptions, secondary labels |
| Tabular Data | JetBrains Mono | 12–13px | 400–500 | 1.40 | -0.02em | Damage values, AV, Speed, Crit % (`tabular-nums`) |
| Micro / Status | Segoe UI Variable | 11px | 500–600 | 1.20 | 0.03em | Table column headers, status bar, element pills |

### Principles
- **Strict Tabular Alignment**: Every numerical value—damage, Action Value (AV), speed, cycle count, and percentage—must use `font-family: var(--font-mono)` and `font-variant-numeric: tabular-nums`. Decimal points and digits must align vertically down every column.
- **Desktop-Compact Scale**: Unlike marketing websites (16px+ base), Windows desktop tools anchor at a `13px` base size to maximize information density without sacrificing legibility.
- **Selectable Data, Locked Chrome**: Global `user-select: none` is applied to UI chrome (buttons, headers, nav rails) to feel like a native desktop app, while `.num-tabular` and combat logs explicitly re-enable `user-select: text` for easy copying.

## 4. Component Stylings

### Buttons

**IPC Primary (Execution CTA)**
- Background: IPC Amber Gold (`#e5a93c`)
- Text: Inverse Dark (`#0d0f14`), weight 600
- Height: `30px`, Padding: `0 12px`, Radius: `4px`
- Hover: IPC Amber Hover (`#f0b952`); Active: `translateY(1px)`
- Rule: Maximum **one** primary gold button visible per viewport (e.g., "Run Simulation").

**Secondary Engineering**
- Background: Elevated Steel (`#1c222e`)
- Text: Primary Ice (`#e6eaf2`), weight 500
- Border: `1px solid rgba(255, 255, 255, 0.10)`
- Height: `30px`, Padding: `0 12px`, Radius: `4px`
- Hover: Active Slate (`#232b3a`) with `Border Strong`

**Ghost / Toolbar Action**
- Background: `transparent`
- Text: Secondary Slate (`#94a0b4`)
- Height: `28px–30px`, Padding: `0 8px`, Radius: `4px`
- Hover: Elevated Steel (`#1c222e`) with Primary Ice text

### Panels & Containers
- Background: Panel Charcoal (`#141821`)
- Border: `1px solid rgba(255, 255, 255, 0.10)`
- Radius: `6px` (never exceeding `8px` for modals)
- Header Bar: Fixed `36px` height, `1px solid Border Subtle` bottom divider, `12px` horizontal padding
- Body: `12px` internal padding with independent `overflow: auto` scrolling

### Inputs & Forms
- Background: Shell Obsidian (`#0d0f14`) — recessed darker than the panel to signal editability
- Text: Primary Ice (`#e6eaf2`), `13px` (or Monospace for numeric inputs)
- Height: `30px`, Padding: `0 8px`, Radius: `4px`
- Border: `1px solid Border Default`; Hover: `Border Strong`
- Focus: Crisp `1px solid Data Cyan (#38bdf8)`

### Windows App Shell & Navigation
- **Custom Frameless Titlebar**: `36px` height, `#0d0f14` background, `-webkit-app-region: drag`. Houses app identity on the left, global command palette trigger (`Ctrl+K`) in the center, and native-dimension (`46px` wide) Minimize / Maximize / Close buttons on the right.
- **Left Navigation Rail**: `52px` fixed width, icon-only with tooltips, `#0d0f14` background, `1px solid Border Subtle` right border. Active icon features a `2px` Data Cyan left indicator bar.
- **Bottom IDE Status Bar**: `26px` height, `#0d0f14` background, `11px` Muted Pewter text. Displays engine readiness, active RNG seed, and last batch execution time (e.g., `10,000 runs · 138ms`).

### High-Density Data Tables
- Sticky `<thead>` on Panel Charcoal (`#141821`) with `11px` Secondary Slate headers
- Compact row padding (`6px 8px`) with `Border Subtle` bottom hairlines
- Numeric columns right-aligned with `.num-tabular`
- Hover row: Elevated Steel (`#1c222e`); Selected row: Data Cyan Muted (`rgba(56, 189, 248, 0.14)`)

### Distinctive Components

**Diff Feedback Badges & Value Flash**
- Recalculated KPIs update in-place without full-page flicker.
- Inline delta pills (`+4.2%` in Positive Emerald / `-8.5 AV` in Negative Crimson) appear beside modified metrics, accompanied by a `240ms` `IPC Amber Muted` background fade-out animation.

**Custom Thin Scrollbars**
- `6px` width/height, transparent track, `rgba(255, 255, 255, 0.12)` thumb (`3px` radius), brightening to `0.24` on hover.

## 5. Layout Principles

### Spacing System
- Base unit: **4px** (Compact Desktop Grid)
- Scale: `4px`, `8px`, `12px`, `16px`, `24px`
- Element gaps (icon-to-label, pill-to-pill): `4px–8px`
- Panel-to-panel gutter: `8px`
- Panel internal padding: `12px`

### Desktop Grid & Container
- **Zero-Scroll Viewport**: `html, body, #root` are locked to `100vw × 100vh` with `overflow: hidden`. All scrolling occurs strictly inside designated panels.
- **CSS Grid App Shell**:
  - Columns: `52px 1fr`
  - Rows: `36px 1fr 26px`
  - Areas: `titlebar`, `navrail`, `workspace`, `statusbar`
- **Resizable Split Panes**: The workspace supports 2- to 3-pane horizontal/vertical splits (e.g., Top AV Timeline + Bottom-Left Combat Log + Bottom-Right Damage Formula Inspector).

### Layout Stability (Zero Shift)
- **Invariant Anchor Positions**: Selecting an option, displaying preview chips, toggling states, or expanding content in one card must **never** shift the position of existing controls or resize unrelated sibling cards.
- **Top-Anchored Multi-Column Grids**: Side-by-side card/form grids must use `align-items: start` and internal card grids must use `align-content: start`, reserving stable `min-height` for dynamic preview/status strips so peer controls remain locked in place.

### Whitespace Philosophy
- **Structured Density**: Whitespace serves as functional separation between data domains, never as decorative emptiness. Users should be able to compare a 4-character squad, an AV timeline, and a damage breakdown within a single 1080p viewport.

### Border Radius Scale
- Micro (`3px`): Scrollbar thumbs, inline diff tags
- Small (`4px`): Buttons, inputs, element pills, table selection chips
- Medium (`6px`): Standard workspace panels, cards, dropdown menus
- Large (`8px`): Floating modals, command palette (`Ctrl+K`)

## 6. Depth & Elevation

| Level | Treatment | Surface | Use |
|-------|-----------|---------|-----|
| Recessed (Level -1) | Darker fill + `Border Default` | `#0d0f14` | Text inputs, numeric fields, code/log wells |
| Base Shell (Level 0) | Flat, `Border Subtle` dividers | `#0d0f14` / `#10131a` | Titlebar, nav rail, status bar, workspace backdrop |
| Panel (Level 1) | `1px solid Border Default` | `#141821` | Docked panels, data tables, timeline containers |
| Elevated (Level 2) | `1px solid Border Strong` + subtle `0 4px 12px rgba(0,0,0,0.35)` | `#1c222e` | Dropdowns, tooltips, context menus |
| Modal (Level 3) | `1px solid Border Strong` + `0 12px 32px rgba(0,0,0,0.55)` | `#1c222e` | Command palette (`Ctrl+K`), export dialogs |

**Shadow Philosophy**: Docked panels **never** cast drop shadows. Elevation inside the main workspace is communicated purely through lightness steps (`#0d0f14` → `#141821` → `#1c222e`). Drop shadows are strictly reserved for floating overlays (menus, tooltips, modals) that break out of the grid.

## 7. Do's and Don'ts

### Do
- Use `font-variant-numeric: tabular-nums` and Monospace on every single number, percentage, AV, and timestamp
- Reserve IPC Amber Gold (`#e5a93c`) for at most one primary action button and peak KPI highlights per screen
- Keep all data canvases 100% opaque solid colors for razor-sharp text rendering on Windows displays
- Use `80ms–140ms` crisp cubic-bezier transitions (`cubic-bezier(0.2, 0, 0, 1)`) for desktop responsiveness
- Persist user window dimensions, split-pane ratios, and active theme across sessions
- Anchor multi-column grids with `align-items: start` and cards with `align-content: start` so dynamic content never shifts sibling controls

### Don't
- Don't let selecting an option or expanding one card shift sibling controls or stretch unrelated cards
- Don't use pure black (`#000000`) backgrounds or pure white (`#ffffff`) body text
- Don't add neon glows, outer `box-shadow` halos, or cyberpunk gradients to cards or buttons
- Don't use mobile-sized rounded corners (`12px–24px+`) on desktop panels or buttons
- Don't apply backdrop blur / glassmorphism over data tables, charts, or combat logs
- Don't block the UI thread during Monte Carlo batch runs — always show a non-blocking progress indicator in the status bar
- Don't use proportional sans-serif fonts for numerical table columns

## 8. Responsive Behavior (Windows Desktop)

### Window Breakpoints
| Window State | Width | Key Layout Adjustments |
|--------------|-------|------------------------|
| Compact / Half-Screen | `900px – 1199px` | Right-side Formula Inspector collapses into a slide-over drawer; KPI strip wraps to 2×2 |
| Standard 1080p | `1200px – 1679px` | Full 2-column or 3-pane split workspace; all 4 squad slots visible in compact horizontal bar |
| Ultrawide / 1440p+ | `1680px+` | Expanded 3-pane layout with side-by-side comparison mode (Build A vs. Build B) |

### DPI & Scaling
- All layouts must remain crisp and overflow-free at Windows **100%**, **125%**, and **150%** display scaling.
- Minimum enforced window size: `900px × 640px`.

## 9. Agent Prompt Guide

### Quick Color Reference
- Primary CTA: `IPC Amber Gold (#e5a93c)` with `Inverse Dark (#0d0f14)` text
- Telemetry / Active: `Data Cyan (#38bdf8)`
- Shell Background: `Shell Obsidian (#0d0f14)`
- Workspace Backdrop: `Canvas Slate (#10131a)`
- Panel Surface: `Panel Charcoal (#141821)`
- Elevated / Hover: `Elevated Steel (#1c222e)`
- Primary Text: `Primary Ice (#e6eaf2)`
- Secondary Text: `Secondary Slate (#94a0b4)`

### Example Component Prompts
- "Build a Windows desktop panel on Panel Charcoal (`#141821`) with a `1px solid rgba(255,255,255,0.10)` border and `6px` radius. Add a `36px` header bar with a `1px` subtle bottom divider and `12px` Secondary Slate (`#94a0b4`) uppercase title. Inside, render a high-density combat log table with sticky headers, `6px 8px` row padding, and right-aligned JetBrains Mono `tabular-nums` damage columns."
- "Create the top KPI summary strip on Canvas Slate (`#10131a`) containing 4 compact cards on Panel Charcoal (`#141821`). Display each metric value in `22px` JetBrains Mono weight 600 Primary Ice (`#e6eaf2`), with an inline Positive Emerald (`#34d399`) diff badge (`+4.2%`). Place a single IPC Amber Gold (`#e5a93c`) 'Run Simulation' button (`30px` height, `4px` radius) on the far right."
- "Design a custom Windows frameless titlebar (`36px` height) on Shell Obsidian (`#0d0f14`) with a centered `Ctrl+K` command search input (`#141821` fill) and native `46px`-wide Minimize, Maximize, and Close (`#c42b1c` hover) window controls on the right."

### Iteration Guide
1. Target **one** panel or control at a time.
2. Always name exact tokens (e.g., `Panel Charcoal #141821`, `Border Subtle`) rather than generic "dark gray".
3. Explicitly enforce `tabular-nums` and right-alignment on every numeric column.
4. Keep border radii locked to `4px` (controls) and `6px` (panels).
5. Verify that no neon glows, gradients, or full-page scrollbars are introduced.

---

## 10. z-index Ladder

All stacking contexts must strictly use one of the six semantic layers below. Arbitrary numeric values (e.g., `z-index: 999` or `z-50`) are forbidden.

| Layer | Token | Value | Purpose |
|-------|-------|-------|---------|
| sticky-header | `--z-sticky` | `10` | Sticky table `<thead>` and timeline axis headers inside panels |
| chrome | `--z-chrome` | `20` | Fixed App Shell titlebar, nav rail, and status bar |
| dropdown | `--z-dropdown` | `30` | Select menus, context menus, and hover tooltips |
| drawer | `--z-drawer` | `40` | Slide-over Formula Inspector or configuration drawers |
| modal | `--z-modal` | `50` | Command palette (`Ctrl+K`), export/import dialogs, backdrop overlays |
| toast | `--z-toast` | `60` | Non-blocking simulation completion / error notifications (bottom-right) |

**Anti-Patterns:**
- Never use raw magic numbers (`z-index: 9999`, `z-[100]`).
- Never assign the same z-index layer to both a modal and a dropdown triggered inside it.

---

## 11. Focus Indicator

Every keyboard-focusable element must present an immediate, unmistakable focus ring for power-user navigation (`Tab`, `Ctrl+K`, `←/→` timeline stepping).

### Base Outline Rules

| Element Type | Dark Mode (Default) | Light Mode ("Porcelain Audit") | Width & Offset |
|--------------|---------------------|--------------------------------|----------------|
| Buttons, Tabs, Nav Rail, Interactive Rows | Data Cyan (`#38bdf8`) | Deep Cyan (`#0284c7`) | `1.5px solid`, offset `1px` |
| Text / Numeric Inputs, Selects | Data Cyan (`#38bdf8`) border swap | Deep Cyan (`#0284c7`) border swap | `1px solid` (no outer double ring) |

### Anti-Patterns
- **Never** remove `:focus-visible` outlines without providing an explicit high-contrast replacement.
- **Never** animate focus rings with CSS `transition` — focus feedback must be `0ms` instantaneous so rapid keyboard navigation never lags.
- **Never** apply IPC Amber Gold as a focus ring on inputs (reserve Amber strictly for primary CTA and KPI highlights).

---

## 12. Silver Wolf LV.999 Visual Asset Layer

The desktop shell and combat views incorporate curated offline **Silver Wolf LV.999** cyber-arcade imagery stored under `src/assets/` (`.webp` / `.png`, all > 4 KB so Vite emits standalone files compliant with Tauri's `default-src 'self'` CSP):

- **Brand Emblem** (`src/assets/brand/app-icon.png` + multi-res `src-tauri/icons/icon.ico`): Displayed at `20px × 20px` in the custom titlebar, browser favicon, and Windows executable/taskbar icon.
- **Workspace Backdrops** (`src/assets/bg/workspace-dark.webp`, `src/assets/bg/workspace-light.webp`): Applied behind `.app-shell` in both dark and light modes, paired with high-opacity panels (`rgba(20, 24, 33, 0.90)` / `rgba(255, 255, 255, 0.92)`) and zero blur so data tables remain crisp.
- **Battle Stage Backdrop** (`src/assets/bg/battle-stage.webp`): Applied to `.planned-field` and `.battle-stage-panel` in dark mode with high-opacity unit cards (`rgba(13, 15, 20, 0.88)`) and recessed log wells.
- **Mode & Utility Banners** (`src/assets/bg/banner-moc.webp`, `src/assets/bg/banner-as.webp`, `src/assets/bg/banner-import.webp`): Used in `EnemySelectionDialog` period headers, selected encounter trigger bars, and the `RelicExportPage` header with a left-to-right dark legibility scrim (`#e6eaf2` text) readable in both dark and light themes.
- **Navigation, Combat & Relic Slot Icons** (`src/assets/icons/nav-*.png`, `aha-elation.png`, `skill-point.png`, `action-*.png`, `slot-*.png`): Transparent `160px` PNG icons for the left navigation rail, Aha timeline badges, skill-point pips, battle command buttons, and dark-tile wireframe placeholders for the 6 empty relic slots.
- **Empty-State Illustration** (`src/assets/empty/sw999-idle.png`): Compact `96px × 96px` badge rendered in `.empty-state` containers (empty battle history and empty relic inventory).