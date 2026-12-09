// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

import assert from "node:assert/strict";
import { mkdtemp, readFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { execFileSync } from "node:child_process";
import { chromium } from "playwright";
import { capture } from "./native-editor-trace.mjs";

const out = await mkdtemp(path.join(tmpdir(), "native224-capture-"));
const browser = await chromium.launch({ executablePath: process.env.EDGE_BINARY, headless: true });
try {
  const page = await browser.newPage();
  await page.setContent('<main id="glyph" contenteditable>line 1</main>');
  // oxlint-disable no-await-in-loop -- replay each edit and paint observation in the native order.
  await page.evaluate(() => {
    const scheduler = window;
    const glyph = document.getElementById("glyph");
    const frame = () => new Promise((resolve) => scheduler.requestAnimationFrame(resolve));
    const pause = (ms) => new Promise((resolve) => scheduler.setTimeout(resolve, ms));
    document.documentElement.dataset.nativeEditorTrace = "ready";
    const trial = async () => {
      for (let i = 0; i < 100; i++) {
        await pause(37 + (i % 13));
        const expected = "x".repeat(i + 1) + "line 1";
        const mark = (name) => performance.mark("native224/" + i + "/" + name);
        mark("input");
        glyph.textContent = expected;
        mark("return-match");
        await frame();
        if (glyph.textContent !== expected) throw new Error("Incorrect fixture value");
        mark("raf-match");
        mark("expected");
        await pause(0);
        mark("after");
      }
      await pause(250);
      document.documentElement.dataset.nativeEditorTrace = "complete";
      console.warn("native224 capture complete");
    };
    window.addEventListener("tm-trace-ready", () => {
      void trial();
    });
  });
  await capture(browser, page, out);
  execFileSync("python", ["-B", "ci/native_editor_trace.py", out], { stdio: "inherit" });
  const data = JSON.parse(await readFile(path.join(out, "native-editor-frames.json")));
  assert.equal(data.edits.length, 100);
  assert.equal(data.coverage.rendererFrame, 100);
  assert.ok(data.coverage.presentation > 0);
  assert.equal(data.edits.filter((e) => e.returnMatched && e.rafMatched).length, 100);
  process.stdout.write("Disposable Edge fixture " + out + "\n");
} finally {
  await browser.close();
}
