# Contributing to BiruniCAD

Thank you for your interest in contributing to **BiruniCAD**!

## Architectural Guardrails

BiruniCAD is structured around strict separation between headless design logic and UI presentation:

1. **`biruni-engine` stays 100% UI-free**  
   Every mutation to a schematic, PCB, symbol library, or project setting must flow through `Engine::apply(Transaction)`. Both the human desktop GUI (`birunicad`) and AI agents (`biruni mcp`) speak the exact same typed `Command` protocol.
2. **Lossless S-Expression Round-Trip Gate**  
   Opening an unmodified KiCad 9 or KiCad 10 `.kicad_pro`, `.kicad_sch`, `.kicad_pcb`, `.kicad_sym`, or `.kicad_mod` file and saving it without touching a subtree must preserve formatting and unrecognized S-expression nodes byte-for-byte.
3. **DRC & Connectivity Parity**  
   Changes to geometry, custom pad polygons, copper zone thermal reliefs, or rule evaluation in `biruni-checks` must preserve zero-false-positive parity on real KiCad projects (verified by `crates/biruni-ax/tests/e2e_kicad10.rs`).
4. **Visual Verification (`--snap` & `--gui-snap`)**  
   For rendering or UI changes, capture before/after PNGs using:
   ```bash
   cargo run -p birunicad-app -- --view board --snap board.png path/to/project.kicad_pro
   cargo run -p birunicad-app -- --view board --gui-snap gui_board.png path/to/project.kicad_pro
   ```

## Building & Testing Locally

```bash
# Build the entire 9-crate workspace
cargo build --workspace

# Run all unit and end-to-end KiCad 10 verification tests
cargo test --workspace
```

### Linux System Dependencies (Ubuntu / Debian)
```bash
sudo apt-get update
sudo apt-get install -y pkg-config libx11-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev libgtk-3-dev libgl1-mesa-dev
```

## Submitting Pull Requests

- Keep commits focused and descriptive.
- Ensure `cargo test --workspace` passes with zero compiler warnings before opening a PR.
- Include `--snap` or `--gui-snap` screenshots in the PR description for any visual or UI change.
