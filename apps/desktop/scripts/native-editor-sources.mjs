// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import { SourceMap } from "node:module";
import { readFile, writeFile } from "node:fs/promises";
import path from "node:path";

const [out, assets] = process.argv.slice(2);
const file = path.join(out, "native-editor-frames.json");
const frames = JSON.parse(await readFile(file, "utf8"));
const maps = new Map();
for (const edit of frames.edits) {
  for (const location of edit.postRafFunctions) {
    if (!location.url || !location.line || !location.column) continue;
    const asset = path.basename(URL.parse(location.url)?.pathname ?? "");
    if (!/^[\w.-]+\.js$/.test(asset)) continue;
    if (!maps.has(asset)) {
      // oxlint-disable-next-line no-await-in-loop -- load each source map once, on first reference
      const source = await readFile(path.join(assets, asset + ".map"), "utf8").catch(() => null);
      maps.set(asset, source ? new SourceMap(JSON.parse(source)) : null);
    }
    const entry = maps.get(asset)?.findEntry(location.line - 1, location.column - 1);
    if (entry?.originalSource) {
      location.source = entry.originalSource;
      location.sourceLine = entry.originalLine + 1;
      location.symbol = entry.name;
    }
  }
}
frames.rank95 = frames.edits.find((edit) => edit.index === frames.rank95.index);
await writeFile(file, JSON.stringify(frames, null, 2));
