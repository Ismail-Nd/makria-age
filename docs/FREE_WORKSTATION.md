# Free Rust Workstation — Makria Game Studio

Date: 2026-12-19 · Owner direction: **zero cost, built in Rust, playable 3D game.**
Every tool below is free and open source, or has a free tier. Current decisions: ADR-012/013 (Rust, zero cost), ADR-015 (Godot), ADR-016 (agents on subscription harnesses, no API keys), ADR-017 (UI).

## 1. The stack

| Layer | Tool (cost) | Why |
|---|---|---|
| **Game engine** | **Godot 4.7.x** + GDScript (free, MIT) | Visual editor, text-based files agents can edit, web builds playable in the Studio |
| **Studio backend** | **Axum + Tokio + SQLx** (Rust) | Type-safe, fast, WebSockets/SSE built in |
| **Studio UI** | Askama templates + htmx, server-rendered by Axum | All Rust, no WASM toolchain needed |
| Database | **PostgreSQL** in a rootless **Podman** container | Free; no system service needed |
| **Agents** | **Makria Runner** (Rust) driving each member's own **Claude Code** or **Codex CLI** login headlessly | No API keys: personal agent = personal subscription |
| Agent ↔ Studio | **Makria MCP server** (Rust) | Harnesses read knowledge and submit work through permission-checked tools |
| Code hosting & CI | **GitHub Free** | Repos, PRs, Actions |
| Team access | This PC + **Cloudflare Tunnel** (free) | HTTPS access for teammates with no server bill |

## 2. This machine (verified 2026-12-19)

| Item | Status |
|---|---|
| CPU / RAM | 12 threads, 31 GB RAM ✅ |
| GPU | Intel Iris Xe, Vulkan driver installed ✅ (Bevy renders natively) |
| Rust | 1.100.1 ✅ (Bevy 0.20 needs ≥ 1.97.1) |
| Native libs for Bevy | ALSA, libudev, Wayland, xkbcommon, Vulkan ✅ |
| Docker / Podman | 29.10 / 6.2 ✅ |
| PostgreSQL | 18.7 ✅ |
| Ollama | 0.40 with `qwen3.5:4b` ✅ |
| GitHub CLI | ✅ |
| Free disk on /home | ~13 GB ⚠️ watch it: Rust build folders grow. Use `cargo clean` on old projects, or one shared `CARGO_TARGET_DIR`. |
| WASM target | ⏳ one command to add (below) |

## 3. Setup steps still to run (one-time, all free)

```bash
# Web builds (needs your sudo password once):
sudo pacman -S rust-wasm                 # wasm32 standard library for Arch's Rust
cargo install wasm-bindgen-cli --version 0.2.130   # or: cargo install trunk

# Faster linking (optional):
sudo pacman -S mold

# Assets & sharing (optional, when needed):
sudo pacman -S blender cloudflared

# A capable local coding model for offline agents (~5–9 GB disk — free space first):
ollama pull qwen2.5-coder:7b
```

Free API keys (when the agent worker is built): create a Google AI Studio key, a Groq key and an OpenRouter key. They go in `.env`, which is never committed.

## 4. Agent capacity without API keys

- Each member's agent runs on **their own** signed-in harness (Claude Code or Codex). Logins are never shared.
- The runner reads each harness's rate-limit events and switches to another installed harness when one is near its limit.
- Lean context (only linked specs and relevant files) keeps every run cheap on subscription quota.

