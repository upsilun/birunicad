<div align="center">

# BiruniCAD

**Standalone Open-Source EDA Workstation in Rust — Native `.bircad` Projects & Full KiCad 9 / 10 Compatibility**

[![CI](https://github.com/upsilun/birunicad/actions/workflows/ci.yml/badge.svg)](https://github.com/upsilun/birunicad/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/upsilun/birunicad?include_prereleases&color=2ea44f)](https://github.com/upsilun/birunicad/releases/latest)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg)](LICENSE)
[![Rust 2024](https://img.shields.io/badge/Rust-Edition_2024-dea584?logo=rust)](Cargo.toml)
[![Native .bircad](https://img.shields.io/badge/Format-.bircad_%2B_KiCad_9%2F10-ce5c28)](crates/biruni-engine)
[![OpenGL 3.3](https://img.shields.io/badge/Renderer-OpenGL_3.3_MSAA-0ea5e9)](crates/birunicad-app)
[![MCP 2025-06-18](https://img.shields.io/badge/MCP-2025--06--18-6e56cf)](crates/biruni-ax)

[**Download Latest Release**](https://github.com/upsilun/birunicad/releases/latest) · [**Workstation Screenshots**](#-workstation-screenshots) · [**Technical Capabilities**](#-technical-capabilities) · [**CLI & Headless Rendering**](#-cli--headless-rendering) · [**AI Agent MCP Server**](#-ai-agent-integration-mcp-2025-06-18) · [**Architecture**](#-workspace-architecture)

</div>

---

![BiruniCAD PCB Layout Workstation](docs/screenshots/gui_board_workstation.png)

**BiruniCAD** is a standalone native desktop Electronic Design Automation (EDA) workstation written from scratch in Rust. It features its own single-file **`.bircad`** project bundle architecture alongside **100% bidirectional KiCad 9 & KiCad 10 compatibility** (`.kicad_pro`, `.kicad_sch`, `.kicad_pcb`, `.kicad_sym`, `.kicad_mod`) with byte-identical lossless S-expression preservation on untouched subtrees.

---

## 📸 Workstation Screenshots

### Startup Project Hub — Native `.bircad` Project Wizard, Recent Projects & Multi-CAD Import
![BiruniCAD Project Hub and .bircad Creation Screen](docs/screenshots/gui_home_welcome.png)

### Hardware OpenGL 3.3 Z-Buffered 3D Viewer (Native KiCad `.wrl` VRML 2.0 Meshes + Procedural Packages)
![BiruniCAD OpenGL 3.3 3D Viewer on pic_programmer.bircad](docs/screenshots/gui_3d_studio.png)

### Manufacturer-Compliant Ucamco Gerber X2 + Excellon2 Multi-Layer CAM Inspector
![BiruniCAD Gerber X2 and Excellon2 Composite CAM Stack](docs/screenshots/gui_gerber_x2.png)

| High-Zoom PCB Layout (Exact Trapezoidal Copper Pours, Clean Silkscreen & Pad Net Labels) | Precision Schematic Capture (Multi-Sheet Hierarchy & Wire Hop-Overs) |
| :---: | :---: |
| ![High-Zoom Pad and Net Overlays](docs/screenshots/gui_board_zoomed_pads.png) | ![Schematic Capture View](docs/screenshots/gui_schematic_light.png) |

| Split Cross-Probe (`Schematic + PCB`) & Integrated MNA SPICE Simulator | Command Search (`Ctrl+K`) & Agent Transaction Review (`Ctrl+J`) |
| :---: | :---: |
| ![Split Cross-Probe and SPICE Waveforms](docs/screenshots/gui_split_spice_cold.png) | ![Command Search and Agent Review](docs/screenshots/gui_command_palette_agent.png) |

---

## ⚙️ Technical Capabilities

| Subsystem | Implementation Details |
| --- | --- |
| **Native `.bircad` & Lossless KiCad 9/10 Engine** | Single-file `.bircad` project containers (2-layer, 4-layer JLC7628, compact MCU & 5V regulator templates) plus byte-identical round-trip KiCad 9/10 S-expression AST (`SExpr`), **Design Variants**, **wire hop-overs**, **local power symbols**, **CSV symbol pin tables**, automatic installed KiCad library discovery (`symbols`, `footprints`, `3dmodels`), and atomic `Engine::apply(Transaction)` Undo/Redo history. |
| **High-Speed 2D CAD Canvas** | Exact overlap-free trapezoidal scanline copper zone decomposition (zero alpha streaks, zero stair-steps), dynamic active-on-top copper Z-ordering, 1-click **Focus Active Layer (`H`)**, clutter-free warm-ivory Silkscreen presets (`Top` / `Both` / `Bot` / `Off`) + `Add Silkscreen Text (T)`, interactive point-to-point **Caliper Ruler (`M`)**, clickable **Track & Via Inspector**, and high-zoom **Pad Number + Net-Name Overlays** at 140+ FPS. |
| **Hardware OpenGL 3.3 3D Viewer** | 24-bit hardware depth buffer + 4× MSAA custom GLSL `#version 330 core` camera-anchored 3-point studio lighting with `dFdx`/`dFdy` crease bevel relief, natural turntable orbit, exact 1:1 camera-basis 3D panning, on-screen 1-click **3D Camera Navigation Bar** (`ISO`, `TOP`, `BOT`, `FRONT`, `LEFT`, `RIGHT`, `FLIP`, `+`, `-`, `FIT`), native **KiCad VRML 2.0 (`.wrl`)** loader, extruded 3D metallic pads, and detailed parametric packages. |
| **Interactive 45° Router & `ps` Tuner** | Unrestricted any-pad magnetic start snapping, same-net target pad rings + live dynamic guide line to nearest unconnected pin, real-time octilinear A* obstacle walk-around, right-click trace finish, mid-route `V` via drop + layer flip, live microstrip/stripline $Z_0$ ($\Omega$) & propagation delay ($\text{ps/mm}$) HUD, coupled differential pairs, batch multi-layer A* autorouter, and **Time-Domain (`ps`) serpentine delay tuner**. |
| **Ucamco Gerber X2 & Fabrication** | Full RS-274X2 output with `%TF`, `%TA.AperFunction`, and `%TO.C`/`%TO.N` attributes, `G36`/`G37` copper pours & custom polygon pads, exact rotated oblong/stadium strokes, `+50 µm` IPC solder-mask expansion, SMD-only stencil paste reduction, vector stroke silkscreen legends, `.gbrjob`, Excellon2 metric `.drl`, CPL Pick-and-Place CSV, HTML iBOM, **STEP AP214** 3D export, SVG/PDF 1.4 plotters, Specctra `.dsn`/`.ses`, and one-click **JLCPCB / PCBWay / OSH Park** ZIP bundles. |
| **Spatial DRC, 12×12 ERC & SPICE** | Exact polygon-to-segment copper & courtyard DRC reading project design rules (`min_clearance`, `min_track_width`, `min_via_annulus`, `min_through_hole_diameter`), `.kicad_dru` custom rules, Graphical Rule Editor, 12×12 electrical pin-matrix ERC, and pure-Rust Modified Nodal Analysis (MNA) SPICE solver (`.op`, `.tran`, `.ac` Bode). |
| **Multi-CAD Importers** | Direct import of **Altium Designer** (ASCII), **Autodesk Eagle** (XML `.sch`/`.brd`), **EasyEDA** (`.json`), **Cadence Allegro**, **Mentor PADS** (`.asc`), **gEDA / Lepton**, and **LTspice** (`.asc`). |

---

## 📦 Installation & Quick Start

### Option 1 — Prebuilt Standalone Release (Zero External Dependencies)

1. Download the latest archive for your OS from [**GitHub Releases**](https://github.com/upsilun/birunicad/releases/latest):
   - **Windows (`x86_64`)**: `birunicad-v0.10.0-windows-x86_64.zip` (standalone native executables — no external runtime DLLs required)
2. Extract and run **`birunicad.exe`** (or **`Start BiruniCAD.cmd`**):
   ```powershell
   # Opens the Project Hub to create a new .bircad project or open recent projects:
   .\birunicad.exe

   # Or open any .bircad or KiCad 9 / 10 project directly:
   .\birunicad.exe path\to\power_controller.bircad
   .\birunicad.exe path\to\project.kicad_pro
   ```
   > When KiCad is installed locally (`C:\Program Files\KiCad\10.0`, `9.0`, `/usr/share/kicad`, or `/Applications/KiCad`), BiruniCAD automatically links all installed `.kicad_sym` symbol libraries, `.pretty` footprint libraries, and `.3dshapes/*.wrl` 3D models.

### Option 2 — Build from Source

Requires **Rust 1.85+** (Edition 2024):

```bash
git clone https://github.com/upsilun/birunicad.git
cd birunicad

# Ubuntu / Debian system packages:
# sudo apt-get install -y pkg-config libx11-dev libxcb-render0-dev libxcb-shape0-dev \
#   libxcb-xfixes0-dev libxkbcommon-dev libwayland-dev libgtk-3-dev libgl1-mesa-dev

cargo build --release --workspace
cargo test --workspace
```

---

## 🖥️ CLI (`biruni`) & Headless Rendering

```bash
# Create a new native .bircad project or convert between .kicad_pro and .bircad
biruni new power_controller.bircad --template 4layer_jlc7628
biruni convert path/to/project.kicad_pro path/to/project.bircad
biruni convert path/to/project.bircad out/kicad_export_dir

# Structured JSON project digest & unified design search
biruni ax summary path/to/project.bircad
biruni ax search "L7805" --project path/to/project.bircad

# Spatial DRC & 12x12 ERC (works on both .bircad and .kicad_pcb / .kicad_sch)
biruni pcb drc --format json -o drc.json path/to/project.bircad
biruni sch erc --format json -o erc.json path/to/project.bircad

# Generate a ready-to-order JLCPCB / PCBWay / OSH Park manufacturing ZIP
biruni pcb fab --preset jlcpcb -o jlcpcb_fab_bundle.zip path/to/project.bircad

# Export Ucamco Gerber X2, Excellon Drill, STEP AP214, SVG, PDF, and Specctra DSN
biruni pcb export gerbers -o out/gerbers path/to/project.bircad
biruni pcb export drill -o out/drill.drl path/to/project.bircad
biruni pcb export step -o out/assembly.step path/to/project.bircad

# SPICE Transient / AC Bode / DC Operating Point simulation
biruni sch sim --cmd ".tran 20u 10m" path/to/project.bircad

# Headless CPU rasterizer (--snap) & Full OpenGL Window capture (--gui-snap)
birunicad --view home --size 1540x940 --gui-snap home.png
birunicad --view board --size 1540x940 --gui-snap board.png path/to/project.bircad
birunicad --view 3d --size 1540x940 --gui-snap view3d.png path/to/project.bircad
```

---

## 🤖 AI Agent Integration (`MCP 2025-06-18`)

Connect **Claude Code**, **Cursor**, **Google Antigravity**, **Windsurf**, or any MCP client over `stdio`:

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

Exposes 4 compact tools (`open`, `search`, `do`, `render`) backed directly by `Engine::apply(Transaction)`, plus `["mcp", "--full-tools"]` for granular domain tools.

---

## 🏗️ Workspace Architecture

```mermaid
flowchart TD
    UI["birunicad-app (Project Hub + Custom Vector CAD Icons + OpenGL 3.3 3D + --gui-snap)"] --> ENG["biruni-engine (.bircad Bundles + Lossless KiCad 9/10 S-Expr + Engine::apply)"]
    CLI["biruni-cli (CLI + .bircad Converter + MCP Server)"] --> AX["biruni-ax (MCP 2025-06-18 + Hardware Plugins)"]
    AX --> ENG
    UI --> REN["biruni-render (Themes + Headless 2D/3D Skia Rasterizer)"]
    AX --> REN
    UI --> CHK["biruni-checks (Polygon DRC + 12x12 ERC + Graphical Rule Editor)"]
    UI --> RTR["biruni-router (Zone Filler + 45° Walk-Around + A* Autorouter + ps Tuner)"]
    UI --> FAB["biruni-fab (Ucamco Gerber X2 + Excellon2 + BOM/iBOM + STEP + Importers)"]
    UI --> SIM["biruni-sim (SPICE Netlister + MNA Non-Linear DC/AC/Transient Solver)"]
    CHK --> ENG
    RTR --> ENG
    FAB --> ENG
    SIM --> ENG
    REN --> ENG
```

---

## ⌨️ Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `Ctrl+N` / `Ctrl+O` / `Ctrl+S` | Open Project Hub (New `.bircad`) / Open Project / Save Project |
| `Ctrl+Z` / `Ctrl+Y` | Undo / Redo |
| `Ctrl+K` / `Ctrl+J` | Command & Design Search / Agent Transaction & Proposal Review |
| `1` / `2` / `H` | Activate `F.Cu` (Top) / Activate `B.Cu` (Bottom) / Toggle **Focus Active Copper Layer** |
| `X` / `/` / `Right-Click` | Interactive 45° Walk-Around Router / Flip Posture / Finish Current Trace |
| `V` | Place Via (or Drop Via & Switch `F.Cu` ↔ `B.Cu` Mid-Route) |
| `M` / `T` | Interactive Caliper Ruler / Place Silkscreen Legend Text |
| `Space` / `U` | Zero Relative `dX`/`dY` Coordinate Origin / Toggle `mm` ↔ `mil` Units |
| `R` / `F` / `Delete` | Rotate 90° / Flip Top ↔ Bottom / Delete Selected Track, Via, or Footprint |
| `F5` / `F8` / `F9` | Run DRC + ERC / Sync Schematic → PCB / Run SPICE Simulation |

---

## 🤝 Contributing & License

See [CONTRIBUTING.md](CONTRIBUTING.md) for architectural guardrails and testing instructions.  
Licensed under **GNU General Public License v3.0 or later** (`GPL-3.0-or-later`) — see [LICENSE](LICENSE).
