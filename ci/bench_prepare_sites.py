# SPDX-FileCopyrightText: 2026 Tauminus contributors
# SPDX-License-Identifier: GPL-3.0-or-later
"""Wire probes into the pinned temporary application checkout used by this diagnostic."""
from pathlib import Path
import shutil
import sys

probe = Path(sys.argv[1])
dest = Path("apps/desktop/src/bench/bridge-sites.ts")
shutil.copyfile(probe, dest)

def replace(path, original, new):
    p = Path(path)
    src = p.read_text(encoding="utf8")
    if src.count(original) != 1:
        raise ValueError(f"{p}: expected one occurrence of {original!r}")
    p.write_bytes(src.replace(original, new).encode())

sessions = "apps/desktop/src/ipc/sessions.ts"
controller = "apps/desktop/src/features/terminal/controller.ts"
mixed = "apps/desktop/src/bench/mixed.ts"
replace(sessions, 'import { Channel, invoke }', 'import { receive } from "@/bench/bridge-sites.ts";\nimport { Channel, invoke }')
replace(sessions, 'output.onmessage = (buffer) => events.onOutput(new Uint8Array(buffer), index++);',
        '''output.onmessage = (buffer) => {
          receive(output.id, buffer);
          events.onOutput(new Uint8Array(buffer), index++);
        };''')
replace(controller, '// SPDX-License-Identifier: GPL-3.0-or-later',
        '// SPDX-License-Identifier: GPL-3.0-or-later\nimport { submit } from "@/bench/bridge-sites.ts";')
replace(controller, '        if (import.meta.env.VITE_TAUMINUS_BENCH === "1" && this.benchmarkOutput) {',
        '        const onComplete = submit(this.benchmarkChannel, chunk);\n        if (import.meta.env.VITE_TAUMINUS_BENCH === "1" && this.benchmarkOutput) {')
replace(controller, '            if (this.benchmarkOutput === trace) trace.parsed(chunk);',
        '            onComplete?.();\n            if (this.benchmarkOutput === trace) trace.parsed(chunk);')
replace(controller, '        } else this.terminal.write(chunk, parsed);',
        '        } else if (onComplete) this.terminal.write(chunk, () => { onComplete(); parsed(); });\n        else this.terminal.write(chunk, parsed);')
replace(mixed, 'import type { Workbench }', 'import { beginBridge, finishBridge, sampleBridge } from "./bridge-sites.ts";\nimport type { Workbench }')
replace(mixed, '  const baselineStart = now();', '  const channelIds = panes.map(p => p.benchmarkChannel);\n  beginBridge(channelIds);\n  const baselineStart = now();')
replace(mixed, '      overlap.push([now(),', '      sampleBridge();\n      overlap.push([now(),')
replace(mixed, 'scenario, overlap, receivers };','scenario, overlap, receivers, channelIds, bridge: finishBridge() };')
ipc = "apps/desktop/src-tauri/src/ipc.rs"
replace(ipc, '        self.output.send(OutputChunk(batch)).map_err(|_| SinkClosed)',
        '''        let size = batch.len();
        let result = self.output.send(OutputChunk(batch)).map_err(|_| SinkClosed);
        if result.is_ok() {
            let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            eprintln!("TAUMINUS_BRIDGE_SEND {} {} {}", at.as_micros(), self.output.id(), size);
        }
        result''')
bench = "ci/bench_mixed.py"
replace(bench, '    for name in ("SSH_AUTH_SOCK",',
        '''    if library := os.environ.get("TAUMINUS_DIAG_LIBRARY"):
        env["LD_PRELOAD"] = library
    for name in ("SSH_AUTH_SOCK",''')
replace(bench, 'not in ("samples", "overlap")','not in ("samples", "overlap", "bridge")')
