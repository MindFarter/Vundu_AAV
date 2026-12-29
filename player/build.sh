#!/bin/sh
# Builds the browser players from the Rust decoder. Needs: rustup target add wasm32-unknown-unknown
set -e
cd "$(dirname "$0")/.."
cargo build --release -p vav --no-default-features --target wasm32-unknown-unknown $CARGO_EXTRA
python3 - <<'PY'
import base64, pathlib
p = pathlib.Path("player")
wasm = base64.b64encode(pathlib.Path("target/wasm32-unknown-unknown/release/vav.wasm").read_bytes()).decode()
js = (p / "aav-player.src.js").read_text().replace("@WASM@", wasm)
(p / "aav-player.js").write_text(js)
inside = js.replace("</script", "<\\/script")
page = (p / "AAV_Player.src.html").read_text().replace("/*@PLAYER@*/", inside)
(p / "AAV_Player.html").write_text(page.replace("/*@CONFIG@*/{}", "{}"))
# The player builder in the app fills in the settings itself.
(p / "template.html").write_text(page)
print("Made player/aav-player.js and player/AAV_Player.html,", len(js) // 1024, "KB each")
PY
