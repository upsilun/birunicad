<div align="center">

# BiruniCAD

**PCB design, reimagined.**  
An open-source, agent-native Electronic Design Automation (EDA) suite for **KiCad 9 & KiCad 10** projects — six unified views in one native GPU window, built from scratch in Rust.

[![CI](https://github.com/upsilun/birunicad/actions/workflows/ci.yml/badge.svg)](https://github.com/upsilun/birunicad/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/upsilun/birunicad?include_prereleases&color=2ea44f)](https://github.com/upsilun/birunicad/releases/latest)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg)](LICENSE)
[![Rust 2024](https://img.shields.io/badge/Rust-Edition_2024-dea584?logo=rust)](Cargo.toml)
[![KiCad 9 & 10](https://img.shields.io/badge/KiCad-9_%26_10_Compatible-314cb0)](crates/biruni-engine)
[![MCP 2025-06-18](https://img.shields.io/badge/MCP-2025--06--18-6e56cf)](crates/biruni-ax)

[**Download Latest Release**](https://github.com/upsilun/birunicad/releases/latest) · [**Visual Tour**](#-visual-tour) · [**KiCad 10 Features**](#-feature-highlights--kicad-10-parity) · [**CLI & Snapshots**](#-cli--headless-rendering) · [**AI Agent MCP**](#-ai-agent-integration-mcp-2025-06-18) · [**Architecture**](#-workspace-architecture)

</div>

---

![BiruniCAD Board View — Architectural Porcelain Theme](docs/screenshots/gui_board_porcelain.png)

> **Real KiCad Project Compatibility:** Opening KiCad's unmodified `pic_programmer` project (`63` footprints, `370` copper tracks, `6` vias, `112` nets, thermal-relief copper pours, and back-side custom-polygon solder jumpers) produces **100% byte-identical lossless re-saves**, **`0` DRC violations**, and **`0` unconnected items**.

---

## ✨ Why BiruniCAD?

- **Six Unified Views in One GPU Window** — Switch instantaneously between **Schematic**, **Board**, **3D Studio**, **Libraries**, **Gerber X2**, and **Workbench Assembly**, or work side-by-side in **Split Cross-Probe** (`Schematic + Board` or `Board + 3D Studio`) without juggling separate executables.
- **Byte-Identical Lossless KiCad 9 & 10 I/O** — Reads and writes `.kicad_pro`, `.kicad_sch`, `.kicad_pcb`, `.kicad_sym`, and `.kicad_mod` directly while preserving untouched S-expression subtrees byte-for-byte for clean Git diffs.
- **Full KiCad 10 Generation Capabilities** — Supports **Design Variants** (per-variant DNP, value & footprint overrides), **Wire Hop-Overs**, **Local Power Symbols**, **Jumpered Pins**, **CSV Symbol Pin Tables**, **Graphical DRC Rules**, and **Time-Domain (`ps`) Propagation-Delay Track Tuning**.
- **Agent-Native Transactional Core (`Engine::apply`)** — Every human action and AI agent edit flows through one typed, atomic, undoable `Transaction` pipeline with **`Ctrl+J` Proposal Review (`Accept` / `Reject`)**, Design Diff, and **`biruni mcp`** (`MCP 2025-06-18`).
- **Integrated SPICE Simulator & Signal Integrity HUD** — Built-in non-linear Newton-Raphson & complex Modified Nodal Analysis (MNA) SPICE solver (`.op`, `.tran`, `.ac` Bode) with live `egui_plot` waveforms, plus live microstrip/stripline $Z_0$ ($\Omega$) and propagation delay ($\text{ps/mm}$) readout while routing.
- **One-Click Manufacturing & Multi-CAD Migration** — Exports **JLCPCB / PCBWay / OSH Park** ready-to-order ZIP bundles (Gerber X2, `.gbrjob`, Excellon `.drl`, CPL Pick-and-Place CSV, variant-aware BOM, standalone Interactive HTML iBOM, `PREFLIGHT.md`), **STEP AP214** 3D assemblies, vector **SVG / PDF 1.4**, **Specctra `.dsn`/`.ses`**, and imports **Altium ASCII, Eagle XML, EasyEDA, Cadence Allegro, Mentor PADS, gEDA/Lepton, and LTspice**.

---

## 📸 Visual Tour

### Command Palette (`Ctrl+K`) & Agent Proposal Review (`Ctrl+J`) — Cold Dark OKLCH Theme
![Command Palette and Agent Proposal Review in Cold Dark Theme](docs/screenshots/gui_command_palette_agent.png)

### Split Cross-Probe (`Schematic + Board`) & Integrated SPICE Waveform Simulator
![Split Schematic + PCB Cross-Probing and Live SPICE Waveforms](docs/screenshots/gui_split_spice_cold.png)

| 3D Studio View (Isometric FR4, Masks & 3D Packages) | Libraries & KiCad 10 CSV Symbol Pin Table Editor |
| :---: | :---: |
| ![3D Studio View](docs/screenshots/gui_3d_studio.png) | ![Libraries and CSV Pin Table](docs/screenshots/gui_libraries_csv_pins.png) |

| Interactive Workbench Assembly & HTML iBOM | Live Gerber X2 Manufacturing Inspector |
| :---: | :---: |
| ![Workbench Assembly View](docs/screenshots/gui_assembly_workbench.png) | ![Gerber X2 Viewer](docs/screenshots/gui_gerber_x2.png) |

---

## 🚀 Feature Highlights & KiCad 10 Parity

| Domain | Capabilities in BiruniCAD |
| --- | --- |
| **Schematic Capture** | Multi-sheet hierarchy navigation, automatic stock KiCad `.kicad_sym` discovery, orthogonal wire & bus routing, KiCad 10 **arc/triangle wire hop-overs**, **local power symbols**, **jumpered pins**, alternate De Morgan body styles, net/global/hierarchical labels, groups, auto-annotation, and CSV/HTML BOM. |
| **PCB Layout & Routing** | Multi-layer copper stackups (2-Layer FR4, 4-Layer JLCPCB 7628 impedance-controlled, custom stackups), interactive 45° posture & walk-around track router with live $Z_0$ ($\Omega$) & delay ($\text{ps}$) HUD, coupled differential-pair router, thermal-relief copper zone filler with isolated island removal, multi-layer octilinear A* batch autorouter, and KiCad 10 **Time-Domain (`ps`) serpentine delay & bus-skew tuner**. |
| **DRC, ERC & Custom Rules** | Spatial copper-to-copper & courtyard DRC reading `.kicad_pro` design rules (`min_clearance`, `min_track_width`, `min_via_annulus`, `min_through_hole_diameter`), `.kicad_dru` rule compiler, KiCad 10 **Graphical Rule Editor**, 12×12 electrical pin-matrix ERC, and one-click suggested fix transactions. |
| **3D Studio & MCAD** | Real-time isometric & orthographic 3D PCB rendering with selectable solder mask finishes (`Green`, `Matte Black`, `Blue`, `Red`, `Purple`, `White`), `.step` 3D model resolution (`${KICAD10_3DMODEL_DIR}` / `${KICAD9_3DMODEL_DIR}`), **STEP AP214** assembly export, and one-click **Blender Studio Bridge**. |
| **SPICE Simulation** | SPICE netlist extraction + deterministic pure-Rust MNA solver supporting DC operating point (`.op`), non-linear transient (`.tran`), and AC small-signal Bode frequency sweeps (`.ac`), compatible with `ngspice` workflows. |
| **Design Variants (KiCad 10)** | Native variant switching (`Default`, `Prototype_Minimal`, custom variants) applying per-component DNP, value, and footprint overrides across 3D view, Pick-and-Place CPL, and BOM/iBOM exports. |
| **Built-in Plugins** | **Via Stitching** (clearance-checked ground/power via grid), **Board Panelizer** ($N \times M$ array with tooling rails & fiducials), **LCSC Part Importer**, **Fab Bundle Generator**, and **Open in Blender**. |
| **Multi-CAD Importers** | Direct import of **EasyEDA** (`.json`), **Autodesk Eagle** (`.sch`/`.brd` XML), **Altium Designer** (ASCII `.PcbDoc`/`.SchDoc`), **Cadence Allegro**, **Mentor PADS** (`.asc`), **gEDA / Lepton** (`.sch`/`.pcb`), and **LTspice** (`.asc`). |

---

## 📦 Installation & Quick Start

### Option 1 — Download Prebuilt Release (Zero Dependencies)

1. Download the latest standalone archive for your platform from [**GitHub Releases**](https://github.com/upsilun/birunicad/releases/latest):
   - **Windows (`x86_64`)**: `birunicad-v0.10.0-windows-x86_64.zip` (100% standalone executables — no external runtime DLLs required)
2. Extract the archive and launch **`birunicad.exe`** (or **`Start BiruniCAD.cmd`**):
   ```powershell
   .\birunicad.exe
   # Or open any KiCad 9 / KiCad 10 project directly:
   .\birunicad.exe path\to\project.kicad_pro
   ```
   > If KiCad is installed on your machine (`C:\Program Files\KiCad\10.0`, `9.0`, `K:\KiCAD`, `/usr/share/kicad`, or `/Applications/KiCad`), BiruniCAD automatically discovers all stock symbol libraries, `.pretty` footprint libraries, 3D STEP models, and demo projects (`Demo Projects` menu in the top bar).

### Option 2 — Build from Source

Requires **Rust 1.85+** (Rust Edition 2024):

```bash
git clone https://github.com/upsilun/birunicad.git
cd birunicad

# Linux (Ubuntu/Debian) GUI system packages:
# sudo apt-get install -y pkg-config libx11-dev libxcb-render0-dev libxcb-shape0-dev \
#   libxcb-xfixes0-dev libxkbcommon-dev libwayland-dev libgtk-3-dev libgl1-mesa-dev

# Build optimized release binaries (birunicad + biruni CLI)
cargo build --release --workspace

# Run full verification suite
cargo test --workspace
```

---

## 🖥️ CLI (`biruni`) & Headless Rendering

BiruniCAD ships with **`biruni`**, a fast command-line companion mirroring `kicad-cli` 10 workflows plus agentic inspection and manufacturing bundles:

```bash
# Inspect environment & discovered stock KiCad libraries/demos
biruni version
biruni ax env

# Structured JSON project digest & unified design search
biruni ax summary path/to/pic_programmer.kicad_pro
biruni ax search "L7805" --project path/to/pic_programmer.kicad_pro

# Run Spatial DRC & 12x12 ERC
biruni pcb drc --format json -o drc.json path/to/pic_programmer.kicad_pcb
biruni sch erc --format json -o erc.json path/to/pic_programmer.kicad_sch

# Generate a ready-to-order JLCPCB / PCBWay / OSH Park ZIP bundle
biruni pcb fab --preset jlcpcb -o jlcpcb_fab_bundle.zip path/to/pic_programmer.kicad_pro

# Export Gerbers, Excellon Drill, STEP AP214 3D model, SVG, PDF, and Specctra DSN
biruni pcb export gerbers -o out/gerbers path/to/board.kicad_pcb
biruni pcb export drill -o out/drill.drl path/to/board.kicad_pcb
biruni pcb export step -o out/assembly.step path/to/board.kicad_pcb
biruni pcb export pdf -o out/board.pdf path/to/board.kicad_pcb
biruni pcb export dsn -o out/board.dsn path/to/board.kicad_pcb

# Run SPICE Transient / AC Bode / DC Operating Point simulation from CLI
biruni sch sim --cmd ".tran 20u 10m" path/to/circuit.kicad_sch

# KiCad 10 CSV Symbol Pin Table export & import
biruni sym export-pins-csv --symbol "Regulator_Linear:L7805" -o pins.csv

# Import third-party CAD files (EasyEDA, Eagle, Altium, Allegro, PADS, gEDA, LTspice)
biruni import design.json -o imported_project/
```

### Headless Offscreen & Live Window Snapshots (`--snap` / `--gui-snap`)

Ideal for CI visual regression checks, pull-request previews, and AI agent visual feedback loops:

```bash
# Pure headless CPU rasterizer (no display server or GPU required)
birunicad --view board --theme porcelain --size 1480x920 --snap board.png path/to/project.kicad_pro
birunicad --view schematic --snap schematic.png path/to/project.kicad_pro
birunicad --view 3d --highlight U3 --snap studio3d.png path/to/project.kicad_pro

# Full OpenGL desktop window capture (renders all panels, plots, and overlays)
birunicad --view board --split sch-board --theme cold --run-spice --gui-snap full_ui.png path/to/project.kicad_pro
```

---

## 🤖 AI Agent Integration (`MCP 2025-06-18`)

Connect **Claude Code**, **Cursor**, **Google Antigravity**, **Windsurf**, or any MCP-compatible coding agent directly to BiruniCAD over `stdio`:

```json
{
  "mcpServers": {
    "birunicad": {
      "command": "biruni",
      "args": ["mcp"]
    }
  }
}
```

By default, `biruni mcp` exposes **4 token-efficient tools** modeled for fast hardware iteration (pass `["mcp", "--full-tools"]` to also expose granular per-domain tools):

1. **`open`** — Opens a `.kicad_pro` / `.kicad_pcb` / `.kicad_sch` (or creates a starter project) and returns a compact structured `DesignDigest`.
2. **`search`** — Unified search across placed schematic symbols, PCB footprints, nets, stock KiCad libraries, DRC/ERC violations, and registered commands.
3. **`do`** — Executes or queues (`propose: true` for human `Accept`/`Reject` review) atomic transactions: placing symbols/footprints, routing 45° tracks, autorouting, filling copper zones, tuning picosecond delays, configuring KiCad 10 variants, running SPICE, or exporting fab bundles.
4. **`render`** — Renders a high-DPI PNG (`board`, `schematic`, `3d`, or `gerber`) with optional component highlighting for multimodal agent visual inspection.

---

## 🏗️ Workspace Architecture

```mermaid
flowchart TD
    UI["birunicad-app (6-View Native GPU Desktop UI + --snap / --gui-snap)"] --> ENG["biruni-engine (Lossless S-Expr + KiCad 9/10 Models + Engine::apply)"]
    CLI["biruni-cli (KiCad 10 CLI + MCP Server)"] --> AX["biruni-ax (MCP 2025-06-18 + Built-in Plugins)"]
    AX --> ENG
    UI --> REN["biruni-render (OKLCH Porcelain/Cold + 2D/3D Skia Rasterizer)"]
    AX --> REN
    UI --> CHK["biruni-checks (Spatial DRC + 12x12 ERC + Graphical Rule Editor)"]
    UI --> RTR["biruni-router (Zone Filler + 45°/Diff-Pair + A* Autorouter + Time-Domain ps Tuner)"]
    UI --> FAB["biruni-fab (Gerber X2 + Drill + BOM/iBOM + STEP + SVG/PDF + Multi-CAD Importers)"]
    UI --> SIM["biruni-sim (SPICE Netlister + MNA Non-Linear DC/AC/Transient Solver)"]
    CHK --> ENG
    RTR --> ENG
    FAB --> ENG
    SIM --> ENG
    REN --> ENG
```

| Crate | Path | Responsibility |
| --- | --- | --- |
| **`biruni-engine`** | [`crates/biruni-engine`](crates/biruni-engine) | Byte-identical lossless S-expression AST, KiCad 9/10 `.kicad_pro` / `.kicad_sch` / `.kicad_pcb` / `.kicad_sym` / `.kicad_mod` models, Design Variants, wire hop-overs, local power symbols, jumpered pins, CSV pin tables, stock KiCad library manager, Union-Find + MST ratsnest, and transactional `Engine::apply` core |
| **`biruni-checks`** | [`crates/biruni-checks`](crates/biruni-checks) | Spatial DRC, 12×12 electrical pin-matrix ERC, `.kicad_dru` custom rule parser/exporter, KiCad 10 Graphical Rule Editor, and suggested fix transactions |
| **`biruni-router`** | [`crates/biruni-router`](crates/biruni-router) | Copper zone pour filler, interactive 45° posture router with live $Z_0$ & $\text{ps}$ HUD, differential-pair router, multi-layer octilinear A* autorouter, and KiCad 10 Time-Domain ($\text{ps}$) serpentine tuner |
| **`biruni-fab`** | [`crates/biruni-fab`](crates/biruni-fab) | Gerber X2 exporter & viewer parser, `.gbrjob`, Excellon `.drl`, CPL CSV, variant-aware BOM & HTML iBOM, JLCPCB/PCBWay/OSH Park ZIP bundles, SVG/PDF 1.4 plotters, STEP AP214 3D exporter, Specctra `.dsn`/`.ses`, and 7 third-party CAD importers |
| **`biruni-sim`** | [`crates/biruni-sim`](crates/biruni-sim) | SPICE netlister + pure-Rust Modified Nodal Analysis (MNA) Newton-Raphson & AC frequency solver (`.op`, `.tran`, `.ac`) |
| **`biruni-render`** | [`crates/biruni-render`](crates/biruni-render) | OKLCH Architectural Porcelain & Cold Dark themes, CAD vector stroke font, and offscreen 2D/3D `tiny-skia` PNG renderer |
| **`biruni-ax`** | [`crates/biruni-ax`](crates/biruni-ax) | MCP `2025-06-18` JSON-RPC 2.0 server and 5 built-in hardware engineering plugins |
| **`biruni-cli`** | [`crates/biruni-cli`](crates/biruni-cli) | `biruni` command-line interface (`pcb`, `sch`, `sym`, `fp`, `import`, `ax`, `mcp`, `version`) |
| **`birunicad-app`** | [`crates/birunicad-app`](crates/birunicad-app) | `birunicad` 6-view GPU desktop application (`eframe` / `egui` / OpenGL `glow`) |

---

## ⌨️ Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+K` | Unified Command & Design Search Palette (parts, nets, libraries, plugins & actions) |
| `Ctrl+J` | Agent Prompt Bar & Proposal Review Mode (`Accept` / `Reject` queued agent transactions) |
| `Ctrl+Z` / `Ctrl+Y` | Atomic Undo / Redo across Schematic, Board, and Project settings |
| `Ctrl+S` | Lossless Save (`.kicad_pro`, `.kicad_sch`, `.kicad_pcb`) |
| `X` | Interactive 45° Copper Track Router (with live length, width, $Z_0$, and $\text{ps}$ delay HUD) |
| `W` | Interactive Schematic Orthogonal Wire Tool |
| `V` | Place Through-Hole Via |
| `/` | Toggle 45° Routing Posture (Straight-first vs Diagonal-first) |
| `R` / `F` | Rotate Selection 90° / Flip Footprint Top ↔ Bottom (`F.Cu` ↔ `B.Cu`) |
| `F5` / `F8` / `F9` | Run DRC + ERC Checks / Sync Schematic → PCB / Run SPICE Simulation |
| `Delete` / `Esc` | Delete Selected Items / Cancel Tool & Return to Select |

---

## 🤝 Contributing & License

Contributions, bug reports, and KiCad torture-corpus test cases are welcome! Please read [CONTRIBUTING.md](CONTRIBUTING.md) before submitting a pull request.

- **Acknowledgments**: Built from scratch in Rust with architectural inspiration from [Kelvin](https://github.com/hridaya423/kelvin) and full file-format interoperability with the [KiCad](https://www.kicad.org/) open-source hardware ecosystem.
- **License**: Distributed under the **GNU General Public License v3.0 or later** (`GPL-3.0-or-later`). See [LICENSE](LICENSE) for full details.
