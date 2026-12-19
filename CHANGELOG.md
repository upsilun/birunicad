# Changelog

All notable changes to **BiruniCAD** are documented in this file.

## [v0.10.0] - 2026-12-19

### Highlights
Initial open-source release of **BiruniCAD** — an agent-native, Rust-powered Electronic Design Automation (EDA) suite compatible with **KiCad 9 & KiCad 10** projects.

### Added
- **`biruni-engine` — Lossless KiCad 9/10 Core & Transactional Engine**
  - Byte-identical lossless S-expression parser & serializer (`SExpr`) for `.kicad_pro`, `.kicad_sch`, `.kicad_pcb`, `.kicad_sym`, and `.kicad_mod`.
  - KiCad 10 features: Design Variants (DNP/value/footprint overrides), wire hop-overs, local power symbols, jumpered symbol pins, alternate De Morgan body styles, schematic/PCB groups, and CSV symbol pin table import/export.
  - Automatic stock KiCad library & demo discovery (`symbols`, `footprints`, `3dmodels`, `demos`) across Windows, Linux, and macOS.
  - Transactional `Engine::apply` command architecture with atomic Undo/Redo, History Scrubber, Design Diff, and Agent Proposal queue.
- **`biruni-checks` — Spatial DRC, 12×12 ERC & Graphical Rule Editor**
  - Spatial DRC engine reading `.kicad_pro` design settings (`min_clearance`, `min_track_width`, `min_via_annulus`, `min_through_hole_diameter`), `.kicad_dru` custom rules, and KiCad 10 Graphical Rules.
  - 12×12 electrical pin-matrix ERC engine and one-click suggested fix commands.
- **`biruni-router` — Interactive 45° Router, Autorouter & Time-Domain (`ps`) Tuner**
  - Copper zone polygon pour filler with obstacle clearance and isolated island removal.
  - Interactive 45° posture & walk-around track router with live microstrip/stripline $Z_0$ ($\Omega$) and propagation delay ($\text{ps}$) telemetry.
  - Coupled differential-pair router, multi-layer octilinear A* batch autorouter, and KiCad 10 Time-Domain ($\text{ps}$) serpentine meander length/delay tuner.
- **`biruni-fab` — Manufacturing, 3D STEP & Multi-CAD Importers**
  - Gerber X2 exporter & RS-274X/X2 parser, `.gbrjob`, Excellon metric drill (`.drl`), CPL Pick-and-Place CSV, variant-aware BOM (CSV & standalone Interactive HTML iBOM).
  - One-click JLCPCB, PCBWay, and OSH Park manufacturing ZIP bundles with preflight reports.
  - Vector SVG & PDF 1.4 plotters, STEP AP214 3D assembly exporter & STEP mesh bounds inspector, Specctra `.dsn`/`.ses`.
  - Third-party CAD importers: EasyEDA, Eagle XML, Altium ASCII, Cadence Allegro, Mentor PADS, gEDA/Lepton, and LTspice.
- **`biruni-sim` — Integrated SPICE Simulator**
  - SPICE netlist generator + native Rust Modified Nodal Analysis (MNA) non-linear Newton-Raphson & complex frequency solver (`.op`, `.tran`, `.ac` Bode) supporting R, C, L, Diode/LED, Voltage sources, and L7805 linear regulators.
- **`biruni-render` & `birunicad-app` — Unified 6-View GPU Desktop Application**
  - Six integrated views in one native GPU window: `Schematic`, `Board`, `3D Studio`, `Libraries`, `Gerber`, and `Assembly`, plus Split Cross-Probe modes (`Schematic + Board`, `Board + 3D Studio`).
  - OKLCH **Architectural Porcelain** (light) and **Cold Dark** visual themes, `Ctrl+K` Command Palette, `Ctrl+J` Agent Proposal Review Bar, and live `egui_plot` SPICE waveform viewer.
  - Headless `--snap` canvas rendering and `--gui-snap` full-window screenshot capture.
- **`biruni-ax` & `biruni-cli` — CLI & MCP `2025-06-18` Agent Server**
  - Full `biruni` CLI (`pcb`, `sch`, `sym`, `fp`, `import`, `ax`, `mcp`, `version`).
  - Model Context Protocol (`2025-06-18`) stdio server (`open`, `search`, `do`, `render` + `--full-tools`) and 5 built-in hardware plugins (Via Stitching, Panelizer, LCSC Importer, Fab Bundle, Open in Blender).
