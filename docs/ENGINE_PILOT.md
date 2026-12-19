# Unreal Editor pilot for three workstations

This is a feasibility test. Godot remains the approved baseline until the team tests a real scene. The machines in the screenshots were assessed from their specifications only. No remote system was accessed.

| Machine | Suggested responsibility |
|---|---|
| Windows, Core 7 240H, RTX 5060 Laptop 8 GB, 16 GB RAM, about 147 GB free | Unreal Editor, lighting and playtests, heavier Blender rendering |
| Local Linux, i5-1235U, Iris Xe, 31 GiB visible RAM, about 9 GiB free after build | Makria service, PostgreSQL, Rust development and reviews. Recover disk space before large builds |
| Ubuntu, i5-7300U, HD 620, 22.8 GiB RAM | Design, code review, test plans and lightweight assets |

[Recommended Unreal specifications](https://dev.epicgames.com/documentation/unreal-engine/hardware-and-software-specifications-for-unreal-engine) include 32 GB RAM and 8 GB graphics memory. Try the Windows machine as-is with a small template, medium scalability, no high-resolution asset packs and Blender closed. Check the installer size and leave room for cache and build files. Measure peak memory, frame time and remaining disk before considering an upgrade. [Game licensing](https://www.unrealengine.com/license) generally permits starting free, with royalties above the applicable revenue threshold.

## Local editor connection

1. On Windows use a disposable project with a version exposing [Unreal MCP](https://dev.epicgames.com/documentation/unreal-engine/unreal-mcp-in-unreal-editor). The 5.9 documentation marks it experimental. Check Edit → Plugins → Unreal MCP. Enable only the toolsets needed and restart if prompted. Check Editor Preferences → Agentic Workflows → Model Context Protocol. Keep the endpoint on loopback.
2. Run the probe on the same machine as the editor. From this checkout with Rust installed, run `cargo run -p mcp --example unreal_probe`. A port override may be passed after `--`. It initializes a local session, sends the initialized notification and lists the first page of tools. No model, workspace token or editor tool call is involved. Check server identity, tool names and whether the response indicates more pages.
3. Future integration should send authorized tasks to a worker on the Windows PC. The Windows owner controls its signed-in harness. Keep the MCP endpoint private. Start with inspection only, serialize editor calls and allow just one writer per map. Require a human review of a screenshot and change list before accepting any saved asset. Never distribute the existing shared development worker secret to teammates.
4. Test one small map, one asset import and one packaged playtest before choosing an engine. Keep Blender for asset creation. Its [MCP lab integration](https://www.blender.org/lab/mcp-server/) executes generated Python without safeguards. Use manual exports initially and a disposable environment for future automation.

## Repeatable offline checks

Run `cargo test -p mcp --example unreal_probe`, `cargo build -p mcp --example unreal_probe` and `python3 scripts/check-unreal-probe.py` on Linux. These validate protocol handling and method order using a synthetic server. They do not validate Unreal compatibility or performance on the Windows laptop.
