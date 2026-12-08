// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // `p6 --mcp`: stdio MCP server for Claude Code / Claude Desktop, no window.
    if std::env::args().any(|a| a == "--mcp") {
        return p6_lib::mcp_main();
    }
    p6_lib::run()
}
