// SPDX-FileCopyrightText: 2026 Tauminus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

// oxlint-disable no-await-in-loop -- CDP stream reads and bounded readiness polling are ordered.
import { createWriteStream } from "node:fs";
import { readFile, stat, writeFile } from "node:fs/promises";
import path from "node:path";
import { Readable } from "node:stream";
import { pipeline } from "node:stream/promises";
import { setTimeout as pause } from "node:timers/promises";
import { pathToFileURL } from "node:url";
import { chromium } from "playwright";

const budget = 160 * 1024 * 1024;
const timeout = (ms, message) =>
  new Promise((_, reject) => {
    const timer = setTimeout(() => reject(new Error(message)), ms);
    timer.unref();
  });
const categories = [
  "blink.user_timing",
  "devtools.timeline",
  "disabled-by-default-devtools.timeline",
  "disabled-by-default-devtools.timeline.frame",
  "toplevel",
  "benchmark",
  "cc",
  "gpu",
  "viz",
];
async function release(page, phase) {
  await page.evaluate((stage) => {
    if (document.documentElement.dataset.nativeEditorTrace !== stage)
      throw new Error("Incorrect trace phase " + stage);
    window.dispatchEvent(new Event("tm-trace-" + stage));
  }, phase);
}

export async function capture(browser, page, out) {
  const cdp = await browser.newBrowserCDPSession();
  const state = { browser: browser.version(), url: page.url(), categories };
  let tracing = false;
  try {
    const done = page
      .waitForEvent("console", {
        predicate: (msg) => msg.text() === "native224 capture complete",
        timeout: 35_000,
      })
      .then(
        () => true,
        () => false,
      );
    await cdp.send("Tracing.start", {
      transferMode: "ReturnAsStream",
      streamFormat: "json",
      streamCompression: "gzip",
      traceConfig: {
        recordMode: "recordUntilFull",
        excludedCategories: ["*"],
        includedCategories: categories,
      },
    });
    tracing = true;
    await release(page, "ready");
    state.appComplete = await done;
  } finally {
    try {
      if (tracing) {
        const finished = new Promise((resolve) => cdp.once("Tracing.tracingComplete", resolve));
        await cdp.send("Tracing.end");
        const { stream, dataLossOccurred } = await Promise.race([
          finished,
          timeout(20_000, "Trace flush timed out"),
        ]);
        state.dataLossOccurred = dataLossOccurred;
        async function* read() {
          let bytes = 0;
          try {
            for (;;) {
              const { data, base64Encoded, eof } = await cdp.send("IO.read", {
                handle: stream,
                size: 1024 * 1024,
              });
              const chunk = Buffer.from(data, base64Encoded ? "base64" : "utf8");
              bytes += chunk.length;
              if (bytes > budget) throw new Error("Compressed trace exceeds capture budget");
              yield chunk;
              if (eof) break;
            }
          } finally {
            await cdp.send("IO.close", { handle: stream });
          }
        }
        const dest = path.join(out, "native-editor-trace.json.gz");
        await pipeline(Readable.from(read()), createWriteStream(dest));
        state.bytes = (await stat(dest)).size;
        if (state.appComplete) await release(page, "complete");
      }
    } finally {
      await writeFile(path.join(out, "native-editor-capture.json"), JSON.stringify(state, null, 2));
      await cdp.detach();
    }
  }
  if (!state.appComplete || state.dataLossOccurred || !state.bytes)
    throw new Error("Incomplete native editor trace");
}

async function main(out, port) {
  const until = Date.now() + 45 * 60_000;
  while (Date.now() < until) {
    const log = await readFile(path.join(out, "report.json.log"), "utf8").catch(() => "");
    if (log.includes("native224 capture ready")) break;
    if (
      await stat(path.join(out, "report.json")).then(
        () => true,
        () => false,
      )
    )
      throw new Error("Benchmark ended before trace readiness");
    await pause(1000);
  }
  if (Date.now() >= until) throw new Error("Benchmark did not reach trace readiness");
  if (!/^\d+$/.test(port) || Number(port) < 1024 || Number(port) > 65535)
    throw new Error("Invalid local debug port");
  const browser = await chromium.connectOverCDP("http://127.0.0.1:" + port, { timeout: 15_000 });
  const targets = [];
  for (const context of browser.contexts()) {
    for (const page of context.pages()) {
      if (new URL(page.url()).hostname !== "tauri.localhost") continue;
      if ((await page.locator('html[data-native-editor-trace="ready"]').count()) === 1)
        targets.push(page);
    }
  }
  if (targets.length !== 1)
    throw new Error("Expected one armed Tauminus WebView2 page, found " + targets.length);
  await capture(browser, targets[0], out);
  // The external bench sampler owns the native process and still needs its final report.
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main(process.argv[2], process.argv[3]).then(
    () => process.exit(0),
    (error) => {
      console.error(error);
      process.exit(1);
    },
  );
}
